//! Places a server says: none but those there are in the world get any
//! further, so nothing that looks them up, counts sections from one to another
//! or draws what's there has to wonder. What's somewhere else is let be, or
//! kept at the end of the world if there's no doing without.

use brickstead_common::cable::{Cable, MAX_LEN};
use brickstead_common::lattice::{FURTHEST, SectionPos, exists};
use brickstead_common::layer::Layer;
use brickstead_common::protocol::{EditOp, ServerMsg, Shining};
use glam::{DVec3, I64Vec3, Quat, Vec3};

/// Nothing sends anybody off faster than this (units a second).
const SHOVED: f32 = 10_000.0;

/// Whether `p` is a place there is.
pub(super) fn there(p: DVec3) -> bool {
    p.is_finite() && exists(p.floor().as_i64vec3())
}

fn of(p: [f64; 3]) -> bool {
    there(DVec3::from_array(p))
}

fn lies(p: &[i64; 3]) -> bool {
    exists(I64Vec3::from_array(*p))
}

/// `p`, or as near to it as there's anything.
fn kept(p: DVec3) -> DVec3 {
    let most = FURTHEST as f64;
    let one = |v: f64| {
        if v.is_nan() {
            0.0
        } else {
            v.clamp(-most, most)
        }
    };
    DVec3::from_array(p.to_array().map(one))
}

/// (Some are longer than can be strung: what's tied to them has been moved.)
fn strung(c: &Cable) -> bool {
    c.exists() && (c.b() - c.a()).abs().max_element() <= 4 * MAX_LEN
}

fn column(x: i32, z: i32, layer: Layer) -> bool {
    SectionPos(glam::IVec3::new(x, 0, z)).exists() && layer.exists()
}

/// `msg` without what's nowhere; none if that's all of it.
pub(super) fn within(mut msg: ServerMsg) -> Option<ServerMsg> {
    let fine = match &mut msg {
        ServerMsg::Welcome { spawn, yaw, .. } => {
            *spawn = kept(*spawn);
            *yaw = yaw.filter(|y| y.is_finite());
            true
        }
        ServerMsg::Place(at) => there(*at),
        ServerMsg::Players(news) => {
            news.here.retain(|p| there(p.state().pos));
            true
        }
        ServerMsg::Column {
            x, z, top, layer, ..
        } => {
            // (One with nothing in it ends right under its first.)
            let (first, last) = layer.span();
            *top = (*top).clamp(first - 1, last);
            column(*x, *z, *layer)
        }
        ServerMsg::Section { pos: section, .. }
        | ServerMsg::Water { section, .. }
        | ServerMsg::Far { section, .. } => section.exists(),
        // (One that can't be done has its column sent again.)
        ServerMsg::Edit { section, op, .. } => section.exists() && can_be(op),
        ServerMsg::Edits { section, ops, .. } => section.exists() && ops.iter().all(can_be),
        ServerMsg::ConstructSpawn {
            bricks,
            centre,
            cables,
            ..
        } => {
            bricks.retain(|b| lies(&b.pos));
            cables.retain(strung);
            lies(centre)
        }
        ServerMsg::Moored { ropes, .. } => {
            ropes.retain(|r| r.rope.exists() && r.length.is_finite());
            true
        }
        ServerMsg::ConstructsMove(all) => {
            all.retain(|m| there(m.offset()));
            true
        }
        ServerMsg::ConstructGone { landed, .. } => {
            let turned = |r: [f32; 4]| Quat::from_array(r).length_recip().is_finite();
            *landed = landed.filter(|&(at, r)| there(at) && turned(r));
            true
        }
        ServerMsg::Riding(ride) => {
            *ride = ride.filter(|r| of(r.seat) && of(r.forward));
            true
        }
        ServerMsg::ConstructLit {
            lamps,
            pipes,
            batteries,
            looks,
            ..
        } => {
            lamps.retain(lies);
            pipes.retain(|p| lies(&p.0));
            batteries.retain(|p| lies(&p.0));
            looks.retain(|p| lies(&p.0));
            true
        }
        ServerMsg::Lit {
            lamps_on,
            lamps_off,
            pipes,
            spins,
            batteries,
            looks,
            ..
        } => {
            lamps_on.retain(lies);
            lamps_off.retain(lies);
            pipes.retain(|p| lies(&p.0));
            spins.retain(|p| lies(&p.0) && p.1.is_finite());
            batteries.retain(|p| lies(&p.0));
            looks.retain(|p| lies(&p.0));
            true
        }
        ServerMsg::Bands(news) => {
            news.come.retain(|(_, b)| b.exists());
            true
        }
        ServerMsg::Line(line) => {
            *line = line.filter(|l| of(l.at));
            true
        }
        ServerMsg::Shove(v) => {
            let by = Vec3::from_array(*v);
            *v = by.clamp_length_max(SHOVED).to_array();
            by.is_finite()
        }
        ServerMsg::Crash(c) => of(c.at) && c.lost.is_finite(),
        ServerMsg::Dropped(all) => {
            all.retain(|p| there(*p));
            true
        }
        ServerMsg::Bolt(b) => b.sane() && there(b.at(0.0)),
        ServerMsg::Blows(b) => {
            b.fell.retain(|b| there(b.at()) && b.strength.is_finite());
            b.gave.retain(|b| there(b.at()));
            true
        }
        ServerMsg::Shot { from, to, .. } => there(*from) && there(*to),
        ServerMsg::Fired { from, .. } => there(*from),
        ServerMsg::Sound { at, .. } => there(*at),
        ServerMsg::Beams(all) => {
            all.retain(|(_, s)| !matches!(s, Shining::Beam(b) if !b.sane() || !of(b.at)));
            true
        }
        ServerMsg::Circuits { dead, back, blown } => {
            for all in [dead, back] {
                all.retain(|c| c.sections().all(SectionPos::exists));
            }
            blown.retain(lies);
            true
        }
        // (There are no places in the others, or `sane` sees to them.)
        _ => true,
    };
    if !fine {
        log::error!("the server told of something that's nowhere");
    }
    fine.then_some(msg)
}

fn can_be(op: &EditOp) -> bool {
    match op {
        EditOp::Cable(c) | EditOp::Uncable(c) => strung(c),
        EditOp::Place(w) | EditOp::Remove(w) | EditOp::Configure { brick: w, .. } => lies(&w.pos),
    }
}

#[cfg(test)]
mod tests {
    use brickstead_common::beam::Beam;
    use brickstead_common::protocol::{BeamOf, WireBrick};
    use glam::IVec3;

    use super::*;

    const NOWHERE: [f64; 5] = [f64::NAN, f64::INFINITY, 1e19, -1e300, 9.3e18];

    #[test]
    fn whats_nowhere_is_let_be_and_the_rest_of_it_heard() {
        for far in NOWHERE {
            let far = DVec3::splat(far);
            assert_eq!(within(ServerMsg::Place(far)), None);
            let here = DVec3::new(1e9, 400.0, -1e9);
            let some = ServerMsg::Dropped(vec![far, here]);
            assert_eq!(within(some), Some(ServerMsg::Dropped(vec![here])));
            let beam = Beam {
                at: far.to_array(),
                along: [1.0, 0.0, 0.0],
                reach: 100,
                mirror: false,
                turn: None,
            };
            let beams = vec![(BeamOf::Away(1, 1), Shining::Beam(beam))];
            let none = ServerMsg::Beams(Vec::new());
            assert_eq!(within(ServerMsg::Beams(beams)), Some(none));
        }
        let at = |x| [x, 0, 0];
        let lit = |lamps_on| ServerMsg::Lit {
            reset: false,
            lamps_on,
            lamps_off: Vec::new(),
            pipes: Vec::new(),
            spins: Vec::new(),
            batteries: Vec::new(),
            looks: Vec::new(),
        };
        let all = lit(vec![at(i64::MAX), at(7), at(i64::MIN)]);
        assert_eq!(within(all), Some(lit(vec![at(7)])));
    }

    #[test]
    fn one_starts_in_the_world_whatever_is_said() {
        for far in NOWHERE {
            let welcome = ServerMsg::Welcome {
                seed: 1,
                gen_version: 1,
                spawn: DVec3::splat(far),
                yaw: Some(f32::NAN),
                kept: None,
                day: 0.0,
            };
            let Some(ServerMsg::Welcome { spawn, yaw, .. }) = within(welcome) else {
                panic!("it's needed");
            };
            assert!(there(spawn) && yaw.is_none(), "{spawn}");
        }
    }

    /// What goes from one section to another by what's said needn't go far.
    #[test]
    fn columns_end_in_their_own_layer() {
        let column = |top, layer| ServerMsg::Column {
            x: 1,
            z: 2,
            top,
            layer,
            buried: 0,
        };
        for (layer, top) in [(Layer::Ground, i32::MAX), (Layer::Air, i32::MIN)] {
            let Some(ServerMsg::Column { top, .. }) = within(column(top, layer)) else {
                panic!("there's such a layer");
            };
            let (first, last) = layer.span();
            assert!((first - 1..=last).contains(&top), "{top}");
        }
        for none in [Layer::Deep(255), Layer::Space(i32::MAX), Layer::Rooms(3)] {
            assert_eq!(within(column(0, none)), None, "{none:?}");
        }
        for y in [-3_000_000, -40, -20, 0, 50, 90, 119, 120, 3_000_000] {
            let layer = Layer::of(y);
            assert_eq!(within(column(y, layer)), Some(column(y, layer)));
        }
    }

    #[test]
    fn sections_and_bricks_past_the_end_are_let_be() {
        let brick = |x| WireBrick {
            shape: 0,
            colour: 0,
            pos: [x, 0, 0],
            orient: 0,
            state: 0,
        };
        for x in [i32::MAX, i32::MIN] {
            let forget = ServerMsg::Far {
                section: SectionPos(IVec3::new(x, 0, 0)),
                shown: None,
            };
            assert_eq!(within(forget), None);
        }
        let spawn = |bricks| ServerMsg::ConstructSpawn {
            id: 1,
            bricks,
            centre: [0; 3],
            cables: Vec::new(),
        };
        let some = spawn(vec![brick(i64::MAX), brick(5)]);
        assert_eq!(within(some), Some(spawn(vec![brick(5)])));
    }
}
