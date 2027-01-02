//! What foes' blows throw up (`app/fights.rs` says when): teeth and claws
//! flashing, chips, dust, and what each thing they throw leaves with and
//! bursts into. They're kept apart from the rest, only so many of them, the
//! nearest; and those further off than the rest is drawn are drawn coarser.

use std::f64::consts::TAU;

use brickstead_common::colour as c;
use brickstead_common::fauna::{Blow, BoltKind, How, On};
use brickstead_common::pack::Shows;
use brickstead_common::shape::Colour;
use glam::DVec3;

use super::{DRAWN, Kind, Particle, Particles};

/// At most this many at once. (30 wreckers at a wall: 500 to 700.)
pub(super) const MOST: usize = 700;
/// Units per mesh unit for those far off, and how far off that is drawn.
pub(super) const COARSE: f32 = 4.0;
pub(super) const FAR: f64 = 4.0 * DRAWN;

pub(super) const DUST_LIFE: f64 = 0.9;
pub(super) const SLASH_LIFE: f64 = 0.24;

/// Seconds arms take to come down (`Animals::lands` starts them).
const DOWN: f64 = 0.1;

/// What they're made of: a brick's bits are its colour, its dust paler.
fn dust_of(colour: u16) -> u16 {
    use brickstead_common::colour::Finish;
    match c::finish(Colour(colour)) {
        Finish::Snow => c::SNOW.0,
        Finish::Bark | Finish::Birch | Finish::Wood => c::TAN.0,
        Finish::Turf | Finish::Grainy => c::DARK_TAN.0,
        _ => c::LIGHT_GREY.0,
    }
}

impl Particles {
    fn fly(&mut self, kind: Kind, at: DVec3, vel: DVec3, age: f64, colour: u16) {
        self.fights.push(Particle {
            pos: at,
            vel,
            age,
            colour,
            kind,
        });
    }

    /// Somewhere within a unit, any way.
    fn any(&mut self) -> DVec3 {
        2.0 * DVec3::new(self.next(), self.next(), self.next()) - DVec3::ONE
    }

    /// `many` bits of `colour` from `at`, going `way` and all over by `wide`
    /// (units a second).
    pub(super) fn bits(&mut self, many: usize, at: DVec3, (way, wide): (DVec3, f64), colour: u16) {
        for _ in 0..many {
            let (off, late) = (self.any(), 0.3 * self.next());
            let up = DVec3::Y * (40.0 + 90.0 * self.next());
            let vel = way + wide * off + up;
            self.fly(Kind::Bit, at + 4.0 * off, vel, late, colour);
        }
    }

    pub(super) fn dust(&mut self, many: usize, at: DVec3, (way, wide): (DVec3, f64), colour: u16) {
        for _ in 0..many {
            let (off, late) = (self.any(), 0.25 * self.next());
            let vel = way * (0.5 + self.next()) + wide * off;
            self.fly(Kind::Dust, at + 6.0 * off, vel, late, colour);
        }
    }

    /// Dust running out over the ground all round.
    fn ring(&mut self, many: usize, at: DVec3, fast: f64, colour: u16) {
        for k in 0..many {
            let a = (k as f64 + self.next()) * TAU / many as f64;
            let out = DVec3::new(a.cos(), 0.0, a.sin());
            let vel = out * fast * (0.8 + 0.4 * self.next()) + DVec3::Y * 25.0;
            let at = at + out * 14.0 + DVec3::Y * 4.0;
            let late = 0.1 * self.next();
            self.fly(Kind::Dust, at, vel, late, colour);
        }
    }

    /// Something bright going out all round, or only square to `way`.
    pub(super) fn flash(
        &mut self,
        many: usize,
        at: DVec3,
        fast: f64,
        way: Option<DVec3>,
        colours: [u16; 2],
    ) {
        for k in 0..many {
            let mut out = self.any();
            if let Some(way) = way {
                out -= way * out.dot(way);
            }
            let vel = out.normalize_or(DVec3::Y) * fast * (0.7 + 0.6 * self.next());
            let late = 0.3 * self.next() * SLASH_LIFE;
            self.fly(Kind::Slash, at, vel, late, colours[k % 2]);
        }
    }

    /// A case spins out to the right. Keep it small even close to the eye.
    pub fn brass(&mut self, at: DVec3, right: DVec3) {
        let vel = right * (96. + self.next() * 38.) + DVec3::Y * 65.;
        self.list.push(Particle {
            pos: at,
            vel,
            age: 0.,
            colour: c::GOLD.0,
            kind: Kind::Brass,
        });
    }

    pub fn tracer(&mut self, muzzle: DVec3, to: DVec3) {
        let dir = (to - muzzle).normalize_or_zero();
        self.flash(6, muzzle, 42., Some(dir), [c::LAMP.0, c::YELLOW.0]);
        let length = muzzle.distance(to).min(550.);
        for k in 0..24 {
            let at = muzzle + dir * (length * k as f64 / 24.);
            self.fly(Kind::Slash, at, DVec3::ZERO, 0.155, c::LAMP.0);
        }
    }

    /// A bolt of colour `colour` leaves `at`, along `way`.
    pub fn fizzes(&mut self, at: DVec3, way: DVec3, colour: u16) {
        self.flash(5, at, 38.0, Some(way), [colour, c::WHITE.0]);
    }

    /// One ends there.
    pub fn bolt_ends(&mut self, shows: Shows, at: DVec3, dir: DVec3, colour: u16) {
        let at = at - 2.0 * dir;
        let (sparks, ring, wide) = match shows {
            Shows::Nothing => return,
            Shows::Sparks => (8, 8, 70.0),
            Shows::Burst => (18, 22, 190.0),
        };
        self.flash(ring, at, wide, None, [colour, c::WHITE.0]);
        for _ in 0..sparks {
            let off = self.any();
            let late = 0.5 + 0.5 * self.next();
            self.fly(Kind::Spark, at, wide * off - 60.0 * dir, late, colour);
        }
    }

    pub fn impact(&mut self, at: DVec3, dir: DVec3, colour: u16) {
        self.bits(5, at, (-dir * 55., 65.), colour);
        self.dust(4, at, (-dir * 40., 30.), dust_of(colour));
    }

    /// A blow falls. What it falls on, if that's bricks, is of `colour`.
    pub fn struck(&mut self, blow: &Blow, colour: Option<u16>) {
        let (at, way) = (blow.at(), blow.way());
        if blow.on != On::Bricks {
            self.struck_body(blow);
            return;
        }
        let colour = colour.unwrap_or(c::LIGHT_GREY.0);
        let dust = dust_of(colour);
        let before = self.fights.len();
        match blow.how {
            // Down on the ground; or into a wall, and what flies comes back
            // out of it.
            How::Club if blow.strength > 0.0 => {
                self.bits(12, at - 10.0 * way, (-110.0 * way, 90.0), colour);
                self.dust(9, at - 12.0 * way, (-70.0 * way, 60.0), dust);
                self.bits(4, at - 10.0 * way, (-90.0 * way, 120.0), c::FLAME.0);
            }
            How::Club => {
                self.ring(26, at, 190.0, dust);
                self.bits(10, at, (DVec3::Y * 80.0, 90.0), colour);
            }
            How::Stomp => {
                self.ring(52, at, 420.0, dust);
                self.ring(30, at, 230.0, dust);
                self.bits(18, at, (DVec3::Y * 150.0, 150.0), colour);
            }
            How::Bite | How::Rake | How::Roll => self.dust(4, at, (DVec3::ZERO, 60.0), dust),
            // (`bursts`)
            How::Burst(_) => {}
        }
        if matches!(blow.how, How::Club | How::Stomp) {
            // Their arms are only then on their way down.
            self.fights[before..].iter_mut().for_each(|p| p.age -= DOWN);
        }
    }

    /// Somebody's hit, or what they ride in.
    fn struck_body(&mut self, blow: &Blow) {
        let (at, way) = (blow.at(), blow.way());
        let flat = way.with_y(0.0).normalize_or(DVec3::X);
        let side = flat.cross(DVec3::Y);
        match blow.how {
            // Two rows of teeth that meet.
            How::Bite => {
                for (k, up) in (0..10).map(|k| (k / 2, if k % 2 == 0 { 1.0 } else { -1.0 })) {
                    let off = side * (k as f64 - 2.0) * 5.0;
                    // (Those in the middle stand out furthest.)
                    let out = flat * (k as f64 - 2.0).abs() * 2.5;
                    let from = at + off - out + DVec3::Y * 17.0 * up;
                    let vel = DVec3::NEG_Y * 75.0 * up;
                    self.fly(Kind::Slash, from, vel, 0.0, c::WHITE.0);
                }
            }
            // Four lines down across them, one after the other.
            How::Rake => {
                for (line, k) in (0..36).map(|k| (k / 9, k % 9)) {
                    let down = k as f64 / 8.0 - 0.5;
                    let off = side * ((line as f64 - 1.5) * 8.0 + 16.0 * down);
                    let from = at + off - DVec3::Y * 44.0 * down;
                    let late = -0.014 * k as f64 - 0.012 * line as f64;
                    self.fly(Kind::Slash, from, DVec3::ZERO, late, c::WHITE.0);
                }
                self.bits(8, at, (60.0 * flat, 80.0), c::YELLOW.0);
            }
            How::Roll => {
                self.flash(20, at, 210.0, Some(flat), [c::LIME.0, c::TAN.0]);
                self.bits(9, at, (90.0 * flat, 110.0), c::LIME.0);
                self.bits(6, at, (90.0 * flat, 110.0), c::BARK.0);
                self.dust(4, at, (60.0 * flat, 60.0), c::DARK_TAN.0);
            }
            How::Club | How::Stomp => {
                self.flash(14, at, 230.0, Some(flat), [c::WHITE.0, c::YELLOW.0]);
                self.dust(5, at, (90.0 * flat, 60.0), c::LIGHT_GREY.0);
            }
            How::Burst(_) => {}
        }
        if blow.on == On::Vehicle {
            self.bits(7, at, (-60.0 * flat, 120.0), c::METAL.0);
            self.bits(6, at, (-60.0 * flat, 150.0), c::FLAME.0);
        } else {
            self.bits(7, at, (70.0 * flat, 80.0), c::RED.0);
        }
    }

    /// A brick of `colour` at `at` has given.
    pub fn gives(&mut self, at: DVec3, colour: u16) {
        for _ in 0..9 {
            let off = self.any();
            let vel = off * 130.0 + DVec3::Y * (60.0 + 110.0 * self.next());
            let late = 0.2 * self.next();
            self.fly(Kind::Bit, at + off * 8.0, vel, late, colour);
        }
        self.dust(2, at, (DVec3::ZERO, 70.0), dust_of(colour));
    }

    /// One of `kind` leaves whoever throws it at `at`, going `way`.
    pub fn leaves(&mut self, kind: BoltKind, at: DVec3, way: DVec3) {
        match kind {
            BoltKind::Ember => {
                self.flash(10, at, 120.0, None, [c::FLAME.0, c::LAVA.0]);
                self.bits(6, at, (170.0 * way, 60.0), c::FLAME.0);
                self.dust(3, at, (60.0 * way, 40.0), c::CINDER.0);
            }
            BoltKind::Star => {
                let pair = [c::CRYSTAL_PINK.0, c::WHITE.0];
                self.flash(20, at, 170.0, Some(way), pair);
            }
            BoltKind::Snowball => {
                self.bits(8, at, (120.0 * way, 70.0), c::SNOW.0);
                self.dust(4, at, (70.0 * way, 40.0), c::SNOW.0);
            }
            BoltKind::Boulder => {
                self.bits(10, at, (90.0 * way, 90.0), c::ROCK.0);
                self.dust(8, at, (60.0 * way, 70.0), c::LIGHT_GREY.0);
            }
        }
    }

    /// And bursts at `at`.
    pub fn bursts(&mut self, kind: BoltKind, at: DVec3) {
        match kind {
            BoltKind::Ember => {
                self.flash(22, at, 230.0, None, [c::FLAME.0, c::LAVA.0]);
                for _ in 0..14 {
                    let off = self.any();
                    let late = 0.4 + 0.8 * self.next();
                    self.fly(Kind::Spark, at + 8.0 * off, 150.0 * off, late, c::FLAME.0);
                }
                self.dust(6, at, (DVec3::Y * 30.0, 90.0), c::CINDER.0);
            }
            BoltKind::Star => {
                let pair = [c::CRYSTAL_PINK.0, c::WHITE.0];
                self.flash(30, at, 260.0, None, pair);
                for _ in 0..10 {
                    let off = self.any();
                    let late = 0.6 * self.next();
                    self.fly(Kind::Mote, at + 18.0 * off, 20.0 * off, late, pair[0]);
                }
            }
            BoltKind::Snowball => {
                self.bits(16, at, (DVec3::Y * 30.0, 130.0), c::SNOW.0);
                self.dust(9, at, (DVec3::ZERO, 90.0), c::SNOW.0);
            }
            BoltKind::Boulder => {
                self.bits(26, at, (DVec3::Y * 90.0, 170.0), c::ROCK.0);
                self.ring(18, at, 240.0, c::LIGHT_GREY.0);
            }
        }
    }

    /// No more of them than there may be: the furthest go.
    pub(super) fn thin_out(&mut self) {
        let Some(eye) = self.focus else { return };
        let all = &mut self.fights;
        all.retain(|p| (p.pos - eye).abs().max_element() < FAR);
        if all.len() > MOST {
            let far = |p: &Particle| p.pos.distance_squared(eye);
            all.select_nth_unstable_by(MOST, |a, b| far(a).total_cmp(&far(b)));
            all.truncate(MOST);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn of_a_hordes_blows_the_nearest_are_seen() {
        let mut p = Particles {
            focus: Some(DVec3::ZERO),
            ..Particles::default()
        };
        for k in (0..60).rev() {
            let at = DVec3::X * 20.0 * k as f64;
            p.struck(&Blow::new(How::Stomp, On::Bricks, at, DVec3::NEG_Y), None);
        }
        p.update(0.01);
        assert_eq!(p.fights.len(), MOST);
        let furthest = p.fights.iter().map(|b| b.pos.x).fold(0.0, f64::max);
        assert!(furthest < 400.0, "{furthest}");
        // And they're soon over.
        for _ in 0..300 {
            p.update(0.01);
        }
        assert!(p.fights.is_empty());
    }

    #[test]
    fn blows_far_off_are_drawn_coarser() {
        let mut p = Particles {
            focus: Some(DVec3::ZERO),
            ..Particles::default()
        };
        p.bursts(BoltKind::Star, DVec3::X * 1200.0);
        p.update(0.02);
        assert!(p.mesh().is_none_or(|(_, m)| m.quads.is_empty()));
        assert!(!p.far_mesh().unwrap().1.quads.is_empty());
    }

    #[test]
    fn everything_that_is_struck_shows_it() {
        let bolts = [
            BoltKind::Ember,
            BoltKind::Star,
            BoltKind::Snowball,
            BoltKind::Boulder,
        ];
        let own = [How::Bite, How::Rake, How::Roll, How::Club, How::Stomp];
        for how in own.into_iter().chain(bolts.map(How::Burst)) {
            for on in [On::Body, On::Vehicle] {
                let mut p = Particles::default();
                p.struck(&Blow::new(how, on, DVec3::ZERO, DVec3::X), None);
                assert!(p.fights.len() > 5, "{how:?} on {on:?}");
            }
        }
        for kind in bolts {
            let mut p = Particles::default();
            p.leaves(kind, DVec3::ZERO, DVec3::X);
            let left = p.fights.len();
            p.bursts(kind, DVec3::ZERO);
            assert!(left > 5 && p.fights.len() > 2 * left, "{kind:?}");
        }
    }
}
