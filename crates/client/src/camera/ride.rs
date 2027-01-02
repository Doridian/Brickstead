//! Going down a closed slide (`brickstead_common::slide`), lying in its
//! water: along the way through its pieces, up their walls in the bends,
//! and round and round a funnel till it lets go. Nothing's bumped into on
//! the way, as the pieces' own boxes are steps.

use brickstead_common::slide::{self, BORE, BOWL, FUNNEL_MID, Placed, Slide, bowl};

use glam::DVec2;

use super::*;

/// How fast (units a second) the water runs where it's level, and how much
/// faster straight down.
const WATER: f64 = 160.0;
const STEEPER: f64 = 300.0;
/// How much it holds who's faster or slower than it: by this, times how much
/// they are, to the power of 1.5. (So one's soon swept along, and on a slope
/// gets no faster than the water by more than gravity makes up for.)
const HOLD: f64 = 0.2;
/// The same in a funnel, where there's less of it.
const BOWL_HOLD: f64 = 0.07;
/// How far the middle of who lies in it is from that of the pipe, and how
/// far over their feet it is.
const OUT: f64 = 15.0;
const MIDDLE: f64 = 9.5;
/// How soon swinging up the wall wears off (times a second), and how far up
/// it goes (radians): in a pipe, and in what's open.
const SETTLE: f64 = 5.0;
const UP_WALL: f64 = 1.9;
const UP_CHUTE: f64 = 0.8;
/// What legs and arms do (units/s²), along it and across.
const LEGS: f64 = 260.0;
const LEAN: f64 = 300.0;
/// How near (units) to the way in they have to be, going there.
const MOUTH: f64 = 14.0;
/// How long after getting out (seconds) they aren't taken in again.
const OUT_FOR: f64 = 0.7;
/// A funnel's hole lets go of who's this near its middle (units).
const HOLE: f64 = 15.0;
/// Further than this (units) from where they were left, something else has
/// moved them.
const TAKEN: f64 = 20.0;
/// The longest step (seconds) it's worked out in.
const STEP_OF: f64 = 1.0 / 120.0;

/// Where in a piece they are.
#[derive(Clone, Copy, Debug)]
enum Spot {
    /// After `s` of its way, going at `v`; `bank` up the wall (radians,
    /// to the left), swinging at `swing`.
    Pipe {
        s: f64,
        v: f64,
        bank: f64,
        swing: f64,
    },
    /// In a funnel's bowl: `r` from its middle, `turn` round from its +x
    /// towards its +z, and how fast both change (units a second).
    Bowl {
        r: f64,
        turn: f64,
        out: f64,
        round: f64,
    },
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Riding {
    on: Option<(Placed, Spot)>,
    /// How long they're not taken in yet.
    wait: f64,
}

/// What drag does (units/s²) to who's `off` from how fast the water is.
fn hold(off: DVec2, much: f64) -> DVec2 {
    -off * off.length().sqrt() * much
}

/// A direction's angle as of `Camera::yaw`.
fn yaw_of(way: DVec3) -> f64 {
    (-way.x).atan2(-way.z)
}

/// What a step along it came to.
enum Went {
    On(Spot),
    /// Past its end, by so far, or back out of its beginning (less than 0).
    Past(f64, Spot),
    /// Through the hole.
    Through,
}

impl Spot {
    /// Where their middle is, and which way they face, in the piece's frame.
    fn at(&self, slide: Slide) -> (DVec3, DVec3) {
        match *self {
            Spot::Pipe { s, bank, .. } => {
                let w = slide.way(s);
                let left = DVec3::new(w.along.z, 0.0, -w.along.x).normalize_or_zero();
                let (sin, cos) = bank.sin_cos();
                (w.at + (left * sin - DVec3::Y * cos) * OUT, w.along)
            }
            Spot::Bowl { r, turn, round, .. } => {
                let (sin, cos) = turn.sin_cos();
                let up = bowl(r).0 + MIDDLE + 1.0;
                let at = DVec3::new(FUNNEL_MID + r * cos, up, FUNNEL_MID + r * sin);
                (at, DVec3::new(-sin, 0.0, cos) * round.signum())
            }
        }
    }

    /// How fast they go, in the piece's frame.
    fn speed(&self, slide: Slide) -> DVec3 {
        match *self {
            Spot::Pipe { s, v, .. } => slide.way(s).along * v,
            Spot::Bowl {
                turn, out, round, ..
            } => {
                let (sin, cos) = turn.sin_cos();
                DVec3::new(cos, 0.0, sin) * out + DVec3::new(-sin, 0.0, cos) * round
            }
        }
    }

    /// `dt` seconds on, with the legs going `ahead` and to the `left`.
    fn step(self, slide: Slide, (ahead, left): (f64, f64), dt: f64) -> Went {
        match self {
            Spot::Pipe {
                mut s,
                mut v,
                mut bank,
                mut swing,
            } => {
                let down = -slide.way(s).along.y;
                let off = DVec2::X * (v - WATER - STEEPER * down);
                v += (GRAVITY * down + hold(off, HOLD).x + LEGS * ahead) * dt;
                s += v * dt;
                // Hanging from the middle of the pipe, as it were.
                let flung = slide.bends(s) * v * v;
                let (sin, cos) = bank.sin_cos();
                let pull = (-GRAVITY * sin + (LEAN * left - flung) * cos) / OUT;
                swing += (pull - SETTLE * swing) * dt;
                bank += swing * dt;
                let most = if slide == Slide::Chute {
                    UP_CHUTE
                } else {
                    UP_WALL
                };
                if bank.abs() > most {
                    (bank, swing) = (bank.clamp(-most, most), 0.0);
                }
                let spot = Spot::Pipe { s, v, bank, swing };
                if s < 0.0 {
                    Went::Past(s, spot)
                } else if s > slide.long() {
                    Went::Past(s - slide.long(), spot)
                } else {
                    Went::On(spot)
                }
            }
            Spot::Bowl {
                mut r,
                mut turn,
                mut out,
                mut round,
            } => {
                let steep = bowl(r).1;
                let inwards = GRAVITY * steep / (1.0 + steep * steep);
                // The water goes round as well, slower the further in, and
                // down the hole. (The way the pipe comes in.)
                let water = DVec2::new(-60.0, -(20.0 + 0.7 * r));
                let held = hold(DVec2::new(out, round) - water, BOWL_HOLD);
                let was = r;
                out += (round * round / r - inwards + held.x) * dt;
                round += (held.y - LEGS * 0.3 * ahead * -round.signum()) * dt;
                r += out * dt;
                // (What goes round nearer in goes round faster.)
                round *= (was / r.max(1.0)).clamp(0.5, 2.0);
                let rim = BOWL[BOWL.len() - 1].0 as f64 - 4.0;
                if r > rim {
                    (r, out) = (rim, -0.2 * out.abs());
                }
                if r < HOLE {
                    return Went::Through;
                }
                turn += round / r * dt;
                Went::On(Spot::Bowl {
                    r,
                    turn,
                    out,
                    round,
                })
            }
        }
    }

    /// At `p` in the bowl of a funnel (in its frame), going at `v`.
    fn in_bowl(p: DVec3, v: DVec3) -> Self {
        let from = DVec3::new(p.x - FUNNEL_MID, 0.0, p.z - FUNNEL_MID);
        let r = from.length().max(1.0);
        let to = from / r;
        Spot::Bowl {
            r,
            turn: to.z.atan2(to.x),
            out: v.dot(to),
            round: v.dot(DVec3::new(-to.z, 0.0, to.x)),
        }
    }
}

/// Where who's at `middle`, going at `v` and wanting to go `dir`, would be in
/// `p`, if they're in it or about to be.
fn caught(p: &Placed, middle: DVec3, v: DVec3, dir: DVec3) -> Option<Spot> {
    let (own, v, dir) = (p.to_own(middle), p.turned_back(v), p.turned_back(dir));
    let slide = p.slide;
    if slide == Slide::Funnel {
        let from = DVec3::new(own.x - FUNNEL_MID, 0.0, own.z - FUNNEL_MID).length();
        let over = own.y - bowl(from).0;
        let rim = BOWL[BOWL.len() - 1].0 as f64;
        if (BOWL[0].0 as f64..rim).contains(&from) && (0.0..MIDDLE + 20.0).contains(&over) {
            return Some(Spot::in_bowl(own, v));
        }
    }
    let s = slide.beside(own);
    let w = slide.way(s);
    let off = own - w.at;
    let left = DVec3::new(w.along.z, 0.0, -w.along.x).normalize_or_zero();
    // (Stood before it, they're higher than it: it takes them lying down.)
    let (across, up) = (off.dot(left), off.y);
    let within = across.abs() < BORE - 3.0 && (-BORE..BORE).contains(&up);
    let inside = (0.0..=slide.long()).contains(&s);
    let going = (-MOUTH..0.0).contains(&s) && dir.dot(w.along) > 0.5;
    (within && (inside || going)).then(|| Spot::Pipe {
        s: s.max(0.0),
        v: v.dot(w.along),
        bank: (across / OUT).clamp(-0.7, 0.7).asin(),
        swing: 0.0,
    })
}

impl Riding {
    pub(super) fn is_on(&self) -> bool {
        self.on.is_some()
    }
}

impl FlyController {
    /// How far the view leans over (radians), up the wall of a slide.
    pub fn lean(&self) -> f32 {
        match self.ride.on {
            Some((_, Spot::Pipe { bank, .. })) => bank as f32 * 0.4,
            _ => 0.0,
        }
    }

    /// `dt` seconds of going down a slide, if they're in one or come into it.
    pub(super) fn ride(&mut self, camera: &mut Camera, held: &Holds, dt: f64, t: &Terrain) -> bool {
        self.ride.wait = (self.ride.wait - dt).max(0.0);
        let (reg, world) = (t.registry(), t.world());
        let feet = camera.pos - DVec3::Y * self.posture.eye();
        let middle = feet + DVec3::Y * self.posture.height() / 2.0;
        let held_by = |p: &Placed| world.find(reg, p.brick.key()).is_some();
        let (mut on, mut spot) = match self.ride.on.take() {
            // (Somebody may have taken it away, or us: to a bed, a seat or
            // another place.)
            Some((p, spot))
                if held_by(&p) && self.eye_in(&p, &spot).distance(camera.pos) < TAKEN =>
            {
                (p, spot)
            }
            Some(_) => return false,
            None => {
                if self.ride.wait > 0.0 || self.gear.busy() {
                    return false;
                }
                let v = self.went + self.thrown + DVec3::Y * self.fall;
                let near = slide::near(reg, world, middle, BORE + MOUTH);
                let found = near
                    .into_iter()
                    .find_map(|p| caught(&p, middle, v, held.dir).map(|spot| (p, spot)));
                let Some((p, spot)) = found else {
                    return false;
                };
                self.sounds.push((Sound::Splash, 0.5));
                self.bend += camera.pos.y - self.eye_in(&p, &spot).y;
                (p, spot)
            }
        };
        let open = matches!(on.slide, Slide::Chute | Slide::Funnel);
        if held.wants.jump && open {
            self.leave(camera, &on, &spot);
            self.fall = JUMP_SPEED;
            return false;
        }
        let steps = (dt / STEP_OF).ceil().max(1.0);
        for _ in 0..steps as u32 {
            let (_, facing) = spot.at(on.slide);
            let was = yaw_of(on.turned(facing));
            // (Which way the legs push goes by where they look.)
            let facing = on.turned(facing).with_y(0.0).normalize_or_zero();
            let left = DVec3::new(facing.z, 0.0, -facing.x);
            let legs = (held.dir.dot(facing), held.dir.dot(left));
            match spot.step(on.slide, legs, dt / steps) {
                Went::On(next) => spot = next,
                Went::Through => {
                    self.leave(camera, &on, &spot);
                    // (The hole's sides take most of going round.)
                    self.thrown *= 0.15;
                    self.fall = -150.0;
                    return true;
                }
                Went::Past(far, past) => {
                    let Some(next) = self.pass(t, &mut on, far, past) else {
                        if self.come_out(camera, &on, &past, far, t) {
                            return true;
                        }
                        // (No way out: there they lie.)
                        let Spot::Pipe { bank, .. } = past else {
                            return true;
                        };
                        spot = Spot::Pipe {
                            s: if far < 0.0 { 0.0 } else { on.slide.long() },
                            v: 0.0,
                            bank,
                            swing: 0.0,
                        };
                        break;
                    };
                    spot = next;
                }
            }
            let turned = yaw_of(on.turned(spot.at(on.slide).1)) - was;
            let turned = (turned + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
                - std::f64::consts::PI;
            if turned.abs() < 1.0 {
                camera.yaw = (camera.yaw + turned as f32).rem_euclid(std::f32::consts::TAU);
            }
        }
        camera.pos = self.eye_in(&on, &spot);
        self.posture = Posture::Prone;
        let speed = on.turned(spot.speed(on.slide));
        self.stride += speed.length() * dt;
        if self.stride > STROKE {
            self.stride = 0.0;
            self.sounds.push((Sound::Swim, 0.6));
        }
        self.ride.on = Some((on, spot));
        // What's left of walking is over.
        (self.went, self.skid) = (speed.with_y(0.0), DVec3::ZERO);
        (self.thrown, self.fall) = (DVec3::ZERO, 0.0);
        (self.aboard, self.pushing) = (None, None);
        (self.on_ground, self.on_ice, self.wet) = (false, false, true);
        (self.lag, self.aloft) = (0.0, STEPPING);
        true
    }

    fn eye_in(&self, on: &Placed, spot: &Spot) -> DVec3 {
        let middle = on.to_world(spot.at(on.slide).0);
        middle + DVec3::Y * (Posture::Prone.eye() - MIDDLE)
    }

    /// On into the piece past the end of `on` they went `far` over, if
    /// there's one: where they are in it.
    fn pass(&self, t: &Terrain, on: &mut Placed, far: f64, spot: Spot) -> Option<Spot> {
        let Spot::Pipe { s, v, bank, swing } = spot else {
            return None;
        };
        if on.slide == Slide::Funnel && far > 0.0 {
            let (at, _) = spot.at(on.slide);
            return Some(Spot::in_bowl(at, spot.speed(on.slide)));
        }
        let back = far < 0.0;
        let (next, begins) = slide::next(t.registry(), t.world(), on, back)?;
        *on = next;
        let far = far.abs();
        // (Two that begin where the other does: it's the other way round.)
        let same = begins != back;
        let side = if same { 1.0 } else { -1.0 };
        debug_assert!(s.is_finite());
        Some(Spot::Pipe {
            s: if begins { far } else { next.slide.long() - far },
            v: v * side,
            bank: bank * side,
            swing: swing * side,
        })
    }

    /// Out of the end of `on`, as far as there's room. Whether there is.
    fn come_out(
        &mut self,
        camera: &mut Camera,
        on: &Placed,
        spot: &Spot,
        far: f64,
        t: &Terrain,
    ) -> bool {
        let end = if far < 0.0 { 0.0 } else { on.slide.long() };
        let w = on.way(end);
        let out = w.along * if far < 0.0 { -1.0 } else { 1.0 };
        // (What's there may not have arrived yet.)
        if !t.has_section(w.at + out * MOUTH) {
            return false;
        }
        // (From wholly inside: what one's in already stops nobody.)
        let feet = w.at - out * HALF_WIDTH - DVec3::Y * (BORE - 3.0);
        let eye = feet + DVec3::Y * Posture::Prone.eye();
        let body = crouching(eye, Posture::Prone);
        let way = 2.0 * HALF_WIDTH + 1.0;
        let moved = physics::sweep(t, body, out * way).0;
        if moved.dot(out) < way - 0.01 {
            return false;
        }
        self.bend += camera.pos.y - (eye + moved).y;
        camera.pos = eye + moved;
        self.let_go(on.turned(spot.speed(on.slide)));
        true
    }

    /// Off where they are in it.
    fn leave(&mut self, camera: &mut Camera, on: &Placed, spot: &Spot) {
        let mut eye = self.eye_in(on, spot);
        if on.slide == Slide::Chute {
            // (Over its steps, which aren't as round as it looks.)
            eye.y = on.to_world(slide_rim()).y + Posture::Prone.eye();
        }
        camera.pos = eye;
        self.let_go(on.turned(spot.speed(on.slide)));
    }

    fn let_go(&mut self, v: DVec3) {
        self.posture = Posture::Prone;
        self.ride = Riding {
            on: None,
            wait: OUT_FOR,
        };
        self.thrown = v.with_y(0.0).clamp_length_max(MOST_SHOVE);
        (self.fall, self.skid, self.went) = (v.y, DVec3::ZERO, DVec3::ZERO);
        self.on_ground = false;
        self.wet = false;
    }
}

/// How high an open chute's sides are, in its own frame.
fn slide_rim() -> DVec3 {
    DVec3::Y * 24.0
}

#[cfg(test)]
mod tests {
    use brickstead_common::lattice::SectionPos;
    use brickstead_common::orientation::Orientation;
    use brickstead_common::section::BrickFlags;
    use brickstead_common::shape::{BrickKind, Colour};
    use brickstead_common::world::Brick;
    use glam::{I64Vec3, IVec3};

    use super::*;

    use std::f32::consts::PI;

    const TICK: f32 = 1.0 / 60.0;

    /// High up in the air, where there's nothing but `pieces`, each on the
    /// end of the one before.
    fn run(pieces: &[Slide]) -> (Terrain, Vec<Placed>) {
        let sections =
            (0..6 * 6 * 6).map(|k| SectionPos(IVec3::new(k % 6, 40 + k / 36, k / 6 % 6)));
        let mut t = Terrain::made(7, sections);
        let reg = t.registry().clone();
        let mut out: Vec<Placed> = Vec::new();
        let mut at = (DVec3::new(1800.0, 28000.0, 1800.0), DVec3::Z);
        for &slide in pieces {
            let of = |q: u8, pos: I64Vec3| {
                let brick = Brick {
                    kind: BrickKind {
                        shape: reg.by_name(slide.name()).unwrap(),
                        colour: Colour(3),
                    },
                    pos,
                    orient: Orientation::yaw(q),
                    flags: BrickFlags::default(),
                    state: 0,
                };
                Placed::of(&reg, &brick).unwrap()
            };
            let q = (0..4)
                .find(|&q| of(q, I64Vec3::ZERO).way(0.0).along.dot(at.1) > 0.99)
                .unwrap();
            let off = at.0 - of(q, I64Vec3::ZERO).way(0.0).at;
            let p = of(q, off.round().as_i64vec3());
            assert!(t.world.place(&reg, p.brick).is_ok(), "{slide:?}");
            let end = p.way(slide.long());
            at = (end.at, end.along.round());
            out.push(p);
        }
        (t, out)
    }

    /// Somebody standing at the beginning of `p`, looking along it.
    fn at_the_top(p: &Placed) -> (Camera, FlyController) {
        let w = p.way(12.0);
        let mut camera = Camera::new(w.at + DVec3::Y * (EYE - 24.0));
        camera.yaw = yaw_of(w.along) as f32;
        let fly = FlyController {
            walking: true,
            ..Default::default()
        };
        (camera, fly)
    }

    /// Lets them go till they're out, and says after how many seconds, and
    /// how fast they went at most.
    fn till_out(t: &Terrain, camera: &mut Camera, fly: &mut FlyController) -> (f64, f64) {
        let mut fastest: f64 = 0.0;
        fly.update(camera, TICK, Some(t));
        assert!(fly.ride.is_on(), "not in it");
        for k in 1..60 * 60 {
            let was = camera.pos;
            fly.update(camera, TICK, Some(t));
            let went = camera.pos.distance(was) / TICK as f64;
            assert!(went < 1200.0, "a leap of {went} at {was}");
            if !fly.ride.is_on() {
                return (k as f64 * TICK as f64, fastest);
            }
            fastest = fastest.max(went);
        }
        panic!("still in it at {}", camera.pos);
    }

    #[test]
    fn whoever_gets_in_comes_out_at_the_other_end_of_every_piece() {
        use Slide::*;
        for of in [
            &[Chute][..],
            &[Chute, Tube],
            &[Chute, Slope],
            &[Chute, Left],
            &[Chute, Right, Chute],
            &[Chute, Slope, Slope, Slope, Left, Right, Tube, Chute],
            &[Chute, Left, Left, Left, Left, Left, Left, Chute],
            &[Chute, Steep, Chute],
            &[Chute, Long, SwayLeft, SwayRight, Chute],
            &[Chute, Steep, Steep, Steep, Long, Tube, Chute, Tube, Chute],
        ] {
            let (t, all) = run(of);
            let (mut camera, mut fly) = at_the_top(&all[0]);
            let (took, fastest) = till_out(&t, &mut camera, &mut fly);
            let last = all.last().unwrap();
            let end = last.way(last.slide.long()).at;
            println!("{of:?}: {took:.1} s, {fastest:.0} units/s at most");
            assert!(
                camera.pos.distance(end) < 60.0,
                "{of:?}: {}",
                camera.pos - end
            );
            // (Three steep ones on end give 780; the land's have two at most.)
            assert!(
                took < 4.0 * of.len() as f64 && fastest < 800.0,
                "{took} {fastest}"
            );
        }
    }

    #[test]
    fn a_funnel_lets_one_through_after_a_few_rounds() {
        for before in [&[][..], &[Slide::Slope; 3]] {
            let (t, all) = run(&[&[Slide::Chute], before, &[Slide::Funnel]].concat());
            let (mut camera, mut fly) = at_the_top(&all[0]);
            let yaw = camera.yaw;
            let mut turned = 0.0;
            let mut last = yaw;
            let mut took = 0.0;
            loop {
                fly.update(&mut camera, TICK, Some(&t));
                took += TICK;
                let by = (camera.yaw - last + PI).rem_euclid(2.0 * PI) - PI;
                (turned, last) = (turned + by, camera.yaw);
                assert!(took < 30.0, "still in it");
                if !fly.ride.is_on() {
                    break;
                }
            }
            let rounds = turned.abs() / (2.0 * PI);
            println!("{took:.1} s, {rounds:.1} rounds");
            assert!((1.5..6.0).contains(&rounds), "{rounds}");
            let funnel = all.last().unwrap();
            let hole = funnel.to_world(DVec3::new(FUNNEL_MID, 0.0, FUNNEL_MID));
            for _ in 0..20 {
                fly.update(&mut camera, TICK, Some(&t));
            }
            let under = camera.pos - hole;
            assert!(
                under.y < -10.0 && under.with_y(0.0).length() < 60.0,
                "{under}"
            );
        }
    }

    #[test]
    fn they_are_swung_up_the_outside_of_a_bend() {
        for (bend, side) in [(Slide::Left, -1.0), (Slide::Right, 1.0)] {
            let (t, all) = run(&[Slide::Chute, Slide::Slope, bend, bend, bend]);
            let (mut camera, mut fly) = at_the_top(&all[0]);
            let mut most: f32 = 0.0;
            fly.update(&mut camera, TICK, Some(&t));
            while fly.ride.is_on() {
                fly.update(&mut camera, TICK, Some(&t));
                most = most.max(fly.lean() * side);
            }
            assert!(most > 0.2, "{bend:?}: {most}");
        }
    }

    #[test]
    fn one_jumps_out_of_an_open_chute_and_not_out_of_a_pipe() {
        let (t, all) = run(&[Slide::Chute, Slide::Tube, Slide::Tube]);
        let (mut camera, mut fly) = at_the_top(&all[0]);
        fly.update(&mut camera, TICK, Some(&t));
        let low = camera.pos.y;
        assert!(fly.ride.is_on());
        fly.act(Act::Up, true);
        fly.update(&mut camera, TICK, Some(&t));
        assert!(!fly.ride.is_on());
        fly.act(Act::Up, false);
        for _ in 0..10 {
            fly.update(&mut camera, TICK, Some(&t));
        }
        assert!(camera.pos.y > low + 25.0, "{}", camera.pos.y - low);
        let (mut camera, mut fly) = at_the_top(&all[1]);
        fly.update(&mut camera, TICK, Some(&t));
        fly.act(Act::Up, true);
        fly.update(&mut camera, TICK, Some(&t));
        assert!(fly.ride.is_on());
    }

    #[test]
    fn they_lie_still_where_the_end_is_shut_and_go_on_once_it_is_open() {
        let (mut t, all) = run(&[Slide::Chute, Slide::Tube]);
        let reg = t.registry().clone();
        let end = all[1].way(all[1].slide.long()).at;
        let wall = Brick {
            kind: BrickKind {
                shape: reg.by_name("brick_2x4").unwrap(),
                colour: Colour(3),
            },
            pos: end.round().as_i64vec3() - I64Vec3::new(20, 24, 0),
            orient: Orientation::yaw(1),
            flags: BrickFlags::default(),
            state: 0,
        };
        let put: Vec<_> = (0..4)
            .map(|k| {
                let pos = wall.pos + I64Vec3::Y * 12 * k;
                t.world.place(&reg, Brick { pos, ..wall }).unwrap()
            })
            .collect();
        let (mut camera, mut fly) = at_the_top(&all[0]);
        for _ in 0..300 {
            fly.update(&mut camera, TICK, Some(&t));
        }
        assert!(fly.ride.is_on(), "{}", camera.pos - end);
        assert!(camera.pos.distance(end) < 20.0, "{}", camera.pos - end);
        for r in put {
            t.world.remove(&reg, r);
        }
        for _ in 0..30 {
            fly.update(&mut camera, TICK, Some(&t));
        }
        assert!(!fly.ride.is_on());
    }

    #[test]
    fn a_slide_taken_away_lets_go_of_who_is_in_it() {
        let (mut t, all) = run(&[Slide::Chute]);
        let reg = t.registry().clone();
        let (mut camera, mut fly) = at_the_top(&all[0]);
        fly.update(&mut camera, TICK, Some(&t));
        assert!(fly.ride.is_on());
        let r = t.world.find(&reg, all[0].brick.key()).unwrap();
        t.world.remove(&reg, r);
        fly.update(&mut camera, TICK, Some(&t));
        assert!(!fly.ride.is_on());
    }

    /// Every slide there is in some blocks of the pools, in two worlds: who
    /// gets in upstairs ends up in the water a floor down.
    #[test]
    fn every_slide_in_the_pools_lets_one_out_into_the_water_below() {
        for (seed, blocks) in [(55, 9), (20124035, 9), (7, 9)] {
            let (t, upper, lower) = pools(seed, blocks);
            let ways_in = ways_in(&t, upper);
            assert!(ways_in.len() > 3, "{}", ways_in.len());
            let mut funnels = 0;
            for p in &ways_in {
                let (mut camera, mut fly) = at_the_top(p);
                let from = camera.pos;
                let look = (camera.yaw as f64).to_degrees();
                let (took, fastest) = till_out(&t, &mut camera, &mut fly);
                let out = camera.pos;
                for _ in 0..90 {
                    fly.update(&mut camera, TICK, Some(&t));
                }
                let now = camera.pos;
                println!("{seed}: from {from} ({look:.0}) to {out}: {took:.1} s, {fastest:.0}");
                funnels += (out.y > lower + 30.0) as i32;
                assert!(fly.wet, "{from} to {now}: not in the water");
                assert!(!fly.ride.is_on() && now.y < lower + EYE + 1.0, "{now}");
                // (And nothing's over them.)
                let body = crouching(now, Posture::Standing);
                assert_eq!(physics::sweep(&t, body, DVec3::Y * 20.0).0.y, 20.0);
            }
            println!("{} slides, {funnels} funnels", ways_in.len());
        }
    }

    /// The first storey of pools of a world, so many blocks each way, and how
    /// high its two floors are.
    fn pools(seed: u64, blocks: i32) -> (Terrain, f64, f64) {
        use brickstead_worldgen::realms::rooms::{Floor, Kind};
        let floors: Vec<Floor> = (1..=6)
            .map(|d| Floor::all(seed, d).collect::<Vec<_>>())
            .find(|f| f[0].kind == Kind::Pools)
            .unwrap();
        let (upper, lower) = (floors[0].floor, floors[1].floor);
        let y = SectionPos::containing(I64Vec3::Y * lower).0.y;
        let all = (0..blocks * blocks).map(|k| SectionPos(IVec3::new(k % blocks, y, k / blocks)));
        (Terrain::made(seed, all), upper as f64, lower as f64)
    }

    /// The chutes on the floor at `y`.
    fn ways_in(t: &Terrain, y: f64) -> Vec<Placed> {
        let mut out = Vec::new();
        for (_, s) in t.world().sections().map(|(p, s)| (p, (p, s))) {
            for (_, b) in s.1.iter() {
                let pos = s.0.origin() + b.pos.get().as_i64vec3();
                let brick = Brick {
                    kind: b.kind,
                    pos,
                    orient: b.orient,
                    flags: b.flags,
                    state: b.state,
                };
                let p = Placed::of(t.registry(), &brick);
                out.extend(p.filter(|p| p.slide == Slide::Chute && pos.y as f64 == y));
            }
        }
        out
    }

    #[test]
    fn who_is_taken_elsewhere_is_not_in_it_any_more() {
        let (t, all) = run(&[Slide::Chute, Slide::Tube]);
        let (mut camera, mut fly) = at_the_top(&all[0]);
        fly.update(&mut camera, TICK, Some(&t));
        assert!(fly.ride.is_on());
        let there = camera.pos + DVec3::new(300.0, 0.0, 0.0);
        camera.pos = there;
        fly.update(&mut camera, TICK, Some(&t));
        let went = camera.pos - there;
        assert!(
            !fly.ride.is_on() && went.with_y(0.0).length() < 20.0,
            "{went}"
        );
    }

    /// What it costs somebody on foot to be asked about, each frame.
    #[test]
    #[ignore = "a measurement"]
    fn what_looking_for_a_slide_costs() {
        let (t, all) = run(&[Slide::Chute, Slide::Tube, Slide::Left]);
        let p = all[1].way(40.0).at;
        for (at, what) in [(p, "in one"), (p + DVec3::Y * 300.0, "by none")] {
            let from = std::time::Instant::now();
            for _ in 0..10_000 {
                std::hint::black_box(slide::near(t.registry(), t.world(), at, BORE + MOUTH));
            }
            println!("{what}: {:?}", from.elapsed() / 10_000);
        }
    }
}
