//! What a player does with sea life: feed it, catch it in a net or on a
//! line, let it go somewhere else or eat it, and hold on to the large ones
//! that let one. The server decides about all of it (its `angling.rs`).

use brickstead_common::fauna::band::sea::Kind;
use brickstead_common::fauna::{Bond, Deed, Touch, Who};
use brickstead_common::water::Fluid;
use glam::{DQuat, DVec3};

use super::App;
use crate::camera::Camera;
use crate::input::bindings::Act;
use crate::physics::{self, Aabb};
use crate::renderer::Placed;
use crate::sealife::Aimed;
use crate::sound::Sound;
use crate::terrain::Terrain;
use crate::tools::Tool;
use crate::tools::show::NEARER;

/// How far a line can be cast (units).
const CAST: f64 = 1400.0;
/// How near one that carries people has to be to hold on to it, and how far
/// from its middle they hang.
const HOLD: f64 = 170.0;
const LOST: f64 = 260.0;
/// How far they can hang over that (in fours).
const ARMS: usize = 14;

/// Where there's water, looking from `eye` along `dir`, up to `far` off: the
/// first of it, or, from in it, some way on.
fn water_ahead(t: &Terrain, eye: DVec3, dir: DVec3, far: f64) -> Option<DVec3> {
    const STEP: f64 = 9.0;
    let far = t.raycast(eye, dir, far).map_or(far, |h| h.2) - 4.0;
    let wet = |s: f64| crate::water::under(t, eye + dir * s) == Some(Fluid::Water);
    let steps = (far / STEP).max(0.0) as usize;
    let first = (0..=steps).map(|k| k as f64 * STEP).find(|&s| wet(s))?;
    // A little way into it, as far as it goes.
    let deeper = (1..=4).map(|k| first + k as f64 * STEP);
    let last = deeper.take_while(|&s| s < far && wet(s)).last();
    Some(eye + dir * last.unwrap_or(first))
}

/// `to`, or right over it, if whoever holds on there could just get their
/// head out of the water: their arms are long enough.
fn head_out(t: &Terrain, to: DVec3) -> DVec3 {
    let wet = |up: f64| crate::water::under(t, to + DVec3::Y * up).is_some();
    let over = (0..=ARMS).map(|k| 4.0 * k as f64).find(|&up| !wet(up));
    over.filter(|&up| up > 0.0)
        .map_or(to, |up| to + DVec3::Y * (up + 4.0))
}

/// What Use does to one of the sea, or its first button with a net in hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Offer {
    Catch,
    LetGo,
    HoldOn,
    PickUp,
    StayOrCome,
    Feed,
}

/// What there is to do with one of `kind`: `mine` if it's theirs, and `near`
/// if it's within arm's reach.
fn offered(kind: Kind, near: bool, mine: bool) -> Offer {
    if near && kind.carries() {
        Offer::HoldOn
    } else if kind.swims().is_none() && kind.piece().is_some() && (near || !kind.eats()) {
        // (From further off, those that eat are offered food, and come.)
        Offer::PickUp
    } else if mine && kind.trusts_after().is_some() {
        Offer::StayOrCome
    } else {
        Offer::Feed
    }
}

impl App {
    /// The one of the sea under the crosshair there's something to do with.
    pub(super) fn look_at_sea(&self) -> Option<Aimed> {
        if !self.session.is_playing() {
            return None;
        }
        let terrain = self.session.terrain()?;
        let (eye, dir) = self.aim();
        let far = brickstead_common::fauna::REACH;
        let within = terrain.raycast(eye, dir, far).map_or(far, |h| h.2);
        let any = |k: Kind| k.eats() || k.piece().is_some();
        // (Small as they are, and a net's wide.)
        let room = match self.fly.gear.held() {
            Some(Tool::Net) => 18.0,
            _ => 6.0,
        };
        self.sealife.aimed((eye, dir), (within, room), any)
    }

    /// What Use does to `a`.
    fn offer(&self, a: &Aimed) -> Offer {
        let (member, mine) = match a.who {
            Who::Member { .. } => (true, false),
            Who::One(id) => {
                let info = self.animals.info(id);
                (false, info.is_some_and(|i| i.bond == Bond::Yours))
            }
        };
        let near = member && a.at.distance(self.camera.pos) < HOLD;
        offered(a.kind, near, mine)
    }

    /// Over the one aimed at: what it is, and what can be done with it.
    pub(super) fn sea_label(&self) -> Option<(DVec3, String)> {
        let a = self.aimed_sea.as_ref()?;
        let over = a.at + DVec3::Y * (0.5 * a.kind.half() + 14.0);
        let info = match a.who {
            Who::One(id) => self.animals.info(id),
            Who::Member { .. } => None,
        };
        let name = info
            .and_then(|i| i.name.as_deref())
            .unwrap_or(a.kind.name());
        let keys = self.keys();
        let (key, click) = match self.touch.on {
            true => ("Use".into(), "Place".into()),
            false => (keys.name(Act::Use), keys.click(Act::Place)),
        };
        if info.is_some_and(|i| i.bond == Bond::Theirs) {
            return Some((over, name.into()));
        }
        let offer = match self.fly.gear.held() {
            Some(Tool::Net) if a.kind.piece().is_some() => Offer::Catch,
            _ if self.holds_on.is_some() => Offer::LetGo,
            _ => self.offer(a),
        };
        let hint = match offer {
            Offer::Catch => format!("{click}: catch"),
            Offer::LetGo => format!("{key}: let go"),
            Offer::HoldOn => format!("{key}: hold on"),
            Offer::PickUp => format!("{key}: pick up"),
            Offer::StayOrCome => format!("{key}: stay or come"),
            Offer::Feed => format!("{key}: feed"),
        };
        Some((over, format!("{name} ({hint})")))
    }

    /// Use on the one of the sea aimed at. False if there's none.
    pub(super) fn greet_sea(&mut self) -> bool {
        if self.holds_on.is_some() {
            self.let_go_of_it();
            return true;
        }
        let Some(a) = self.aimed_sea else {
            return false;
        };
        let how = match self.offer(&a) {
            Offer::HoldOn => {
                self.holds_on = Some(a);
                Deed::Hold
            }
            Offer::PickUp => Deed::Net,
            _ => Deed::Feed,
        };
        self.session.touch(Touch::Do(how, a.who));
        self.tick();
        true
    }

    /// Hit the one of the sea in front, in survival. True if there's one.
    pub(super) fn hit_sea(&mut self) -> bool {
        let Some(a) = self.aimed_sea.filter(|a| a.kind.swims().is_some()) else {
            return false;
        };
        if a.at.distance(self.camera.pos) > 260.0 {
            return false;
        }
        self.session.touch(Touch::Do(Deed::Hit, a.who));
        self.fly.gear.strikes();
        self.audio.play(Sound::Swing, 1.0);
        true
    }

    /// The first or second button, with something in hand to catch with, or
    /// what's been caught.
    pub(super) fn angle(&mut self, second: bool) {
        let Some(tool) = self.fly.gear.held().filter(|_| !self.is_dead()) else {
            return;
        };
        match tool {
            Tool::Net => {
                self.fly.gear.swing();
                self.audio.play(Sound::Swing, 1.0);
                if let Some(a) = self.aimed_sea.filter(|a| a.kind.piece().is_some()) {
                    self.session.touch(Touch::Do(Deed::Net, a.who));
                }
            }
            Tool::Rod if self.session.line().is_some() => {
                self.fly.gear.swing();
                self.audio.play(Sound::Reel, 1.0);
                self.session.touch(Touch::Cast(None));
            }
            Tool::Rod => match self.water_there(CAST) {
                Some(at) => {
                    self.fly.gear.swing();
                    self.audio.play(Sound::Throw, 1.0);
                    self.audio.play_at(Sound::Splash, at);
                    self.session.touch(Touch::Cast(Some(at.to_array())));
                }
                None => self.chat.push("aim at water to cast the line".into()),
            },
            Tool::Fish if second => self.eat_it(),
            Tool::Fish => match self.water_there(300.0) {
                Some(at) => {
                    let piece = self.builder.shape().0;
                    self.audio.play_at(Sound::Splash, at);
                    let at = at.to_array();
                    self.session.touch(Touch::Free { piece, at });
                }
                None => {
                    let line = "aim at water to let it go: the sea, a pond, or a tank";
                    self.chat.push(line.into());
                }
            },
            _ => {}
        }
    }

    /// Where the float of their line is; and it's heard going under, for
    /// who's looking elsewhere.
    pub(super) fn show_line(&mut self) {
        let line = (self.session.line()).map(|l| (DVec3::from_array(l.at), l.bite));
        let bit = self.fly.gear.float.is_some_and(|f| f.1);
        if let Some((at, true)) = line.filter(|_| !bit) {
            self.audio.play_at(Sound::GullDive, at);
        }
        self.fly.gear.float = line;
    }

    fn eat_it(&mut self) {
        if self.session.survival() {
            let piece = self.builder.shape().0;
            self.session.touch(Touch::Eat(piece));
            self.tick();
        } else {
            self.chat.push("nobody's hungry in creative".into());
        }
    }

    fn water_there(&self, far: f64) -> Option<DVec3> {
        let (eye, dir) = self.aim();
        water_ahead(self.session.terrain()?, eye, dir, far)
    }

    /// Which kind they have in hand, if it's one that's been caught.
    pub(super) fn fish_in_hand(&self) -> Option<Kind> {
        self.fly.gear.held().filter(|t| *t == Tool::Fish)?;
        let reg = self.session.terrain()?.registry();
        Kind::of_piece(&reg.get(self.builder.shape())?.name)
    }

    /// That, as it's seen from `view`.
    pub(super) fn shown_fish(&self, view: &Camera) -> Vec<Placed> {
        let (Some(kind), Some((hand, turned))) = (self.fish_in_hand(), self.fly.gear.hand()) else {
            return Vec::new();
        };
        // Across the hand, and no larger than fits there.
        let size = (9.0 / kind.half()).min(1.0) * 0.9;
        let at = hand + turned * DVec3::new(-1.0, 4.0, -1.5);
        let across = turned * DQuat::from_rotation_y(1.2);
        let near = view.pos + (at - view.pos) * NEARER;
        self.sealife.in_hand(kind, near, across, size * NEARER)
    }

    pub(super) fn let_go_of_it(&mut self) {
        if self.holds_on.take().is_some() {
            self.session.touch(Touch::LetGo);
        }
    }

    /// Go along with what they hold on to.
    pub(super) fn drawn_along(&mut self, dt: f64) {
        let Some(on) = self.holds_on else { return };
        let there = self.sealife.where_is(on.who);
        let held = there.filter(|(at, _)| at.distance(self.camera.pos) < LOST);
        let (Some((at, vel)), Some(t)) = (held, self.session.terrain()) else {
            self.let_go_of_it();
            return;
        };
        // Over its back and behind it, so that they see it go.
        let back = vel.with_y(0.0).normalize_or_zero() * (0.7 * on.kind.half() + 14.0);
        let to = head_out(t, at + DVec3::Y * 26.0 - back);
        let off = (to - self.camera.pos) * (6.0 * dt).min(1.0) + vel * dt;
        let head = Aabb {
            min: self.camera.pos - DVec3::new(9.0, 12.0, 9.0),
            max: self.camera.pos + DVec3::splat(6.0),
        };
        self.camera.pos += physics::sweep(t, head, off).0;
        self.fly.settle();
    }
}

#[cfg(test)]
mod tests {
    use brickstead_common::lattice::WorldBox;
    use glam::I64Vec3;

    use super::*;

    #[test]
    fn what_use_does_goes_by_what_it_is_and_how_near() {
        for kind in [Kind::Crab, Kind::Starfish, Kind::Seahorse] {
            assert_eq!(offered(kind, true, false), Offer::PickUp);
        }
        assert_eq!(offered(Kind::Crab, false, false), Offer::Feed);
        for kind in [Kind::Manta, Kind::Turtle] {
            assert_eq!(offered(kind, true, false), Offer::HoldOn);
            assert_eq!(offered(kind, false, false), Offer::Feed);
        }
        assert_eq!(offered(Kind::Turtle, false, true), Offer::StayOrCome);
        assert_eq!(offered(Kind::Octopus, true, false), Offer::Feed);
        assert_eq!(offered(Kind::Herring, true, false), Offer::Feed);
        // One that's kept in a tank is fed.
        assert_eq!(offered(Kind::Clown, true, true), Offer::Feed);
    }

    #[test]
    fn whoever_holds_on_near_the_surface_has_their_head_out() {
        let mut t = Terrain::new(1);
        t.have_water(WorldBox {
            min: I64Vec3::new(0, 3000, 0),
            max: I64Vec3::new(200, 3200, 200),
        });
        let at = |y: f64| head_out(&t, DVec3::new(100.0, y, 100.0)).y;
        for under in [2.0, 20.0, 50.0] {
            let y = at(3200.0 - under);
            assert!((3202.0..3210.0).contains(&y), "{under}: {y}");
        }
        // Deep down they stay by its back, and over the water, too.
        assert_eq!((at(3100.0), at(3205.0)), (3100.0, 3205.0));
    }

    #[test]
    fn a_line_or_a_fish_goes_into_the_first_water_ahead() {
        // A pool 20 studs each way, 80 deep.
        let mut t = Terrain::new(1);
        t.have_water(WorldBox {
            min: I64Vec3::new(0, 3000, 0),
            max: I64Vec3::new(200, 3080, 200),
        });
        let eye = DVec3::new(100.0, 3140.0, 150.0);
        let down = DVec3::new(0.0, -1.0, -1.0).normalize();
        let at = water_ahead(&t, eye, down, 400.0).unwrap();
        assert!(at.y < 3060.0 && at.y > 3010.0, "a way into it: {at}");
        assert!((at - eye).normalize().dot(down) > 0.999);
        // Out of reach, or up into the air, there's none.
        assert_eq!(water_ahead(&t, eye, down, 60.0), None);
        assert_eq!(water_ahead(&t, eye, DVec3::Y, 400.0), None);
        // With their head in it, it's right there.
        let under = DVec3::new(100.0, 3040.0, 150.0);
        let near = water_ahead(&t, under, DVec3::NEG_Z, 400.0).unwrap();
        assert!(near.distance(under) < 40.0, "{near}");
        // No further than where it ends.
        let out = DVec3::new(100.0, 3040.0, 12.0);
        let last = water_ahead(&t, out, DVec3::NEG_Z, 400.0).unwrap();
        assert!(last.z > 0.0, "{last}");
    }
}
