//! The water of closed slides (`brickstead_common::slide`) takes along what's
//! loose and small enough to be in one. Players go down by themselves, on
//! their own computers.

use brickstead_common::slide::{self, BORE, BOWL, FUNNEL_MID, Placed, Slide, bowl};
use glam::DVec3;

use crate::{Server, TICK_HZ};

/// How fast (units a second) it takes them, and how soon back to where the
/// water is (times a second).
const FAST: f64 = 150.0;
const BACK: f64 = 6.0;
/// How far under the middle of a pipe they're carried, and how far over a
/// bowl (units).
const LOW: f64 = 10.0;
const OVER: f64 = 10.0;
/// What reaches further than this from its middle isn't taken: it wouldn't
/// fit.
const SMALL: f64 = 30.0;
/// What's stopped, by something in the way, gets pushed for so many ticks in
/// each so many, for it to come to rest in the others.
const TRIES: u64 = 2 * TICK_HZ as u64;
const TURN: u64 = 5 * TRIES;
/// That's slower than this (units a second).
const STOPPED: f64 = 12.0;

/// How fast, and where to, the water of `p` takes what's at `at`, if that's
/// in it.
fn takes(p: &Placed, at: DVec3) -> Option<DVec3> {
    let own = p.to_own(at);
    if p.slide == Slide::Funnel {
        let from = (own - DVec3::splat(FUNNEL_MID)).with_y(0.0);
        let r = from.length();
        let (high, _) = bowl(r);
        let rim = BOWL[BOWL.len() - 1].0 as f64;
        if r < rim && (-5.0..30.0).contains(&(own.y - high)) {
            if r < BOWL[0].0 as f64 {
                return Some(p.turned(-from * BACK) - DVec3::Y * FAST);
            }
            let to = from / r;
            let round = DVec3::new(to.z, 0.0, -to.x);
            let way = round * FAST - to * (0.4 * FAST);
            return Some(p.turned(way + DVec3::Y * (high + OVER - own.y) * BACK));
        }
    }
    let s = p.slide.beside(own);
    let w = p.slide.way(s);
    let off = own - w.at;
    let inside = (0.0..=p.slide.long()).contains(&s) && off.length() < BORE;
    inside.then(|| p.turned(w.along * FAST - (off + DVec3::Y * LOW) * BACK))
}

impl Server {
    /// Take along what's in slides, for a tick.
    pub(crate) fn sluice(&mut self) {
        for c in &self.constructs {
            let b = c.body;
            if c.rotor.is_some()
                || self.physics.is_held(b)
                || self.physics.asleep(b)
                || self.physics.reach(b) > SMALL
            {
                continue;
            }
            let at = self.physics.pose(b).0;
            let near = slide::near(&self.reg, &self.world, at, BORE);
            let Some(v) = near.iter().find_map(|p| takes(p, at)) else {
                continue;
            };
            let slow = self.physics.speed(b) < STOPPED;
            if slow && (self.ticks + u64::from(c.id)) % TURN >= TRIES {
                continue;
            }
            self.physics.send_off(b, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use brickstead_common::colour as c;
    use brickstead_common::orientation::Orientation;
    use brickstead_common::shape::ShapeRegistry;
    use brickstead_common::world::Brick;
    use glam::I64Vec3;

    use super::*;
    use crate::tests::{join, piece};
    use brickstead_common::protocol::ClientEnd;

    /// `way`, each on the end of the one before, high up; and a brick in the
    /// first.
    fn with_a_brick_in(way: &[Slide]) -> (Server, ClientEnd, Vec<Placed>) {
        let reg = ShapeRegistry::builtin();
        let mut server = Server::new(1, None);
        let mut at = (DVec3::new(30.0, 6000.0, 0.0), DVec3::Z);
        let client = join(&mut server, at.0 + DVec3::new(200.0, 0.0, 0.0));
        let mut all = Vec::new();
        for s in way {
            let of = |q: u8, pos: I64Vec3| -> Brick {
                piece(&reg, s.name(), c::RED, Orientation::yaw(q), pos)
            };
            let put = |b: Brick| Placed::of(&reg, &b).unwrap();
            let q = (0..4)
                .find(|&q| put(of(q, I64Vec3::ZERO)).way(0.0).along.dot(at.1) > 0.99)
                .unwrap();
            let off = at.0 - put(of(q, I64Vec3::ZERO)).way(0.0).at;
            let p = put(of(q, off.round().as_i64vec3()));
            server.world.place(&reg, p.brick).unwrap();
            let end = p.way(s.long());
            at = (end.at, end.along.round());
            all.push(p);
        }
        let from = all[0].way(20.0).at.round().as_i64vec3() - I64Vec3::new(10, 10, 10);
        let brick = piece(&reg, "brick_2x2", c::BLUE, Orientation::IDENTITY, from);
        server.lift_out(vec![brick], None);
        (server, client, all)
    }

    #[test]
    fn a_loose_brick_goes_down_a_slide_and_out_at_its_end() {
        use Slide::*;
        for way in [
            &[Chute, Tube, Chute][..],
            &[Chute, Slope, Left, Right, Chute],
            &[Chute, Left, Left, Left, Left, Tube],
        ] {
            let (mut server, _client, all) = with_a_brick_in(way);
            let body = server.constructs[0].body;
            let last = all.last().unwrap();
            let end = last.way(last.slide.long());
            let mut out = false;
            for _ in 0..TICK_HZ * 12 {
                server.tick();
                let at = server.physics.pose(body).0;
                out |= (at - end.at).dot(end.along) > 0.0 && at.distance(end.at) < 60.0;
            }
            let at = server.physics.pose(body).0;
            assert!(out, "{way:?}: it's {} from the end", at - end.at);
        }
    }

    #[test]
    fn a_loose_brick_goes_through_a_funnel() {
        let (mut server, _client, all) =
            with_a_brick_in(&[Slide::Chute, Slide::Slope, Slide::Funnel]);
        let body = server.constructs[0].body;
        let foot = all[2].brick.pos.y as f64;
        for _ in 0..TICK_HZ * 15 {
            server.tick();
            if server.physics.pose(body).0.y < foot - 20.0 {
                return;
            }
        }
        panic!("it's at {}", server.physics.pose(body).0 - foot);
    }

    /// What asking costs for each loose thing that moves, each tick.
    #[test]
    #[ignore = "a measurement"]
    fn what_looking_for_slides_costs() {
        let (server, _, all) = with_a_brick_in(&[Slide::Chute, Slide::Left, Slide::Left]);
        let p = all[1].way(40.0).at;
        for (at, what) in [(p, "in one"), (p + DVec3::Y * 300.0, "by none")] {
            let from = std::time::Instant::now();
            for _ in 0..100_000 {
                std::hint::black_box(slide::near(&server.reg, &server.world, at, BORE));
            }
            println!("{what}: {:?}", from.elapsed() / 100_000);
        }
    }
}
