//! A compass with an altimeter in it. Its card turns so that the letter at
//! the mark on top is the way one faces; it swings a little and settles.
//! Letters and digits glow, to be read at night.

use std::f64::consts::{PI, TAU};

use glam::{DQuat, DVec3, Vec2, Vec3};
use superbrick_common::colour as c;
use superbrick_common::shape::Colour;
use superbrick_worldgen::SEA_LEVEL;

use super::show::placed;
use crate::avatar::Model;
use crate::renderer::Placed;

/// The case, the card, and the digits with a minus after them, from the
/// first of [`parts`] on.
const CASE: usize = 0;
const CARD: usize = 1;
const DIGITS: usize = 2;
/// How many there are.
pub const PARTS: usize = DIGITS + 11;
const MINUS: usize = DIGITS + 10;
/// How big it is, of the size it's modelled.
const SIZE: f64 = 0.44;
/// Where the digits' middle is, and how far apart they are.
const WINDOW: DVec3 = DVec3::new(-0.9, -11.6, 1.6);
const APART: f64 = 2.7;
/// Units in a metre, as F3 has them.
const METRE: f64 = 100.0;
/// How strongly the card's drawn to the north, and what stops it swinging
/// (a second); how much of a turn drags it along.
const DRAWN: f64 = 45.0;
const DAMPED: f64 = 4.5;
const DRAGGED: f64 = 0.3;

/// Its parts, facing +Z with their top towards +Y.
pub fn parts() -> Vec<Model> {
    let mut all = vec![case(), card()];
    all.extend((0..10).map(digit));
    let mut minus = Model::default();
    line(&mut minus, [-0.75, 0.0], [0.75, 0.0], 0.45, 0.0, c::LAMP);
    all.push(minus);
    all
}

/// A stroke from `a` to `b`, `w` wide, facing +Z at `z`.
fn line(m: &mut Model, a: [f32; 2], b: [f32; 2], w: f32, z: f32, colour: Colour) {
    let (a, b) = (Vec2::from(a), Vec2::from(b));
    let aside = (b - a).normalize().perp() * w / 2.0;
    m.quad(
        [a + aside, a - aside, b - aside, b + aside].map(|p| p.extend(z)),
        colour,
    );
}

fn case() -> Model {
    let mut m = Model::default();
    let v = Vec3::new;
    let round = |m: &mut Model, levels: &[(f32, f32)], colour| {
        let rings: Vec<Vec<Vec3>> = (levels.iter())
            .map(|&(z, r)| {
                let at = |k: i32| (k as f32 + 0.5) / 24.0 * TAU as f32;
                (0..24)
                    .map(|k| v(r * at(k).cos(), r * at(k).sin(), z))
                    .collect()
            })
            .collect();
        m.loft(&rings, colour);
    };
    // The altimeter's box, then the round case over it.
    let boxed = |m: &mut Model, (x, y): (f32, f32), z: (f32, f32), colour| {
        let ring = |z: f32| {
            let (lo, hi) = (-11.6 - y, -11.6 + y);
            vec![v(x, lo, z), v(x, hi, z), v(-x, hi, z), v(-x, lo, z)]
        };
        m.loft(&[ring(z.0), ring(z.1)], colour);
    };
    boxed(&mut m, (8.0, 3.3), (-1.4, 0.9), c::DARK_GREY);
    boxed(&mut m, (7.3, 2.6), (0.9, 1.2), c::BLACK);
    round(
        &mut m,
        &[(-1.6, 7.0), (-1.0, 8.4), (0.8, 8.4), (1.3, 7.8)],
        c::GOLD,
    );
    round(&mut m, &[(1.3, 7.2), (1.5, 7.2)], c::BLACK);
    // The mark, over the card's edge.
    let mark = [v(-1.2, 8.8, 2.3), v(0.0, 6.0, 2.3), v(1.2, 8.8, 2.3)];
    m.quad([mark[0], mark[1], mark[2], mark[2]], c::RED);
    m.block(
        0.0,
        &[(7.9, 1.2, 1.1, 0.2, -1.1), (8.9, 1.2, 1.1, 0.2, -1.1)],
        c::RED,
    );
    // "m", after the digits.
    let z = 1.6;
    for x in [5.0, 5.9, 6.8] {
        line(&mut m, [x, -12.9], [x, -11.4], 0.35, z, c::LIGHT_GREY);
    }
    line(&mut m, [4.8, -11.4], [6.9, -11.4], 0.35, z, c::LIGHT_GREY);
    m
}

/// The card: north up.
fn card() -> Model {
    let mut m = Model::default();
    let z = 1.8;
    // Ticks every 30 degrees between the letters.
    for k in 0..12 {
        if k % 3 != 0 {
            let d = Vec2::from_angle(k as f32 / 12.0 * TAU as f32);
            line(
                &mut m,
                (d * 5.4).into(),
                (d * 6.8).into(),
                0.35,
                z,
                c::LIGHT_GREY,
            );
        }
    }
    let letters: [(f32, Colour, &[[f32; 2]]); 4] = [
        (
            0.0,
            c::LAVA,
            &[[-1.0, -1.4], [-1.0, 1.4], [1.0, -1.4], [1.0, 1.4]],
        ),
        (
            0.75,
            c::LAMP,
            &[
                [1.0, 1.4],
                [-1.0, 1.4],
                [-1.0, 0.0],
                [0.7, 0.0],
                [-1.0, 0.0],
                [-1.0, -1.4],
                [1.0, -1.4],
            ],
        ),
        (
            0.5,
            c::LAMP,
            &[
                [1.0, 1.3],
                [-1.0, 1.3],
                [-1.0, 0.0],
                [1.0, 0.0],
                [1.0, -1.3],
                [-1.0, -1.3],
            ],
        ),
        (
            0.25,
            c::LAMP,
            &[
                [-1.3, 1.4],
                [-0.7, -1.4],
                [0.0, 0.8],
                [0.7, -1.4],
                [1.3, 1.4],
            ],
        ),
    ];
    for (turn, colour, strokes) in letters {
        // Each with its head outwards.
        let up = Vec2::from_angle(turn * TAU as f32);
        let at = |[x, y]: [f32; 2]| up.rotate(Vec2::new(x, y + 5.2)).into();
        for s in strokes.windows(2) {
            line(&mut m, at(s[0]), at(s[1]), 0.6, z, colour);
        }
    }
    // The needle, red to the north.
    for (k, colour) in [(1.0f32, c::RED), (-1.0, c::WHITE)] {
        let z = z + 0.1;
        let v = Vec3::new;
        m.quad(
            [
                v(-0.8 * k, 0.0, z),
                v(0.8 * k, 0.0, z),
                v(0.0, 3.4 * k, z),
                v(0.0, 3.4 * k, z),
            ],
            colour,
        );
    }
    m
}

/// A digit in seven strokes.
fn digit(n: usize) -> Model {
    let mut m = Model::default();
    let (x, y) = (0.85, 1.75);
    let strokes = [
        ([-x, y], [x, y]),
        ([x, y], [x, 0.0]),
        ([x, 0.0], [x, -y]),
        ([x, -y], [-x, -y]),
        ([-x, -y], [-x, 0.0]),
        ([-x, 0.0], [-x, y]),
        ([-x, 0.0], [x, 0.0]),
    ];
    let lit: u8 = [
        0b0111111, 0b0000110, 0b1011011, 0b1001111, 0b1100110, 0b1101101, 0b1111101, 0b0000111,
        0b1111111, 0b1101111,
    ][n];
    for (k, (a, b)) in strokes.into_iter().enumerate() {
        if lit >> k & 1 != 0 {
            line(&mut m, a, b, 0.5, 0.0, c::LAMP);
        }
    }
    m
}

/// How high (metres over the sea) feet are at `y`.
pub fn metres(y: f64) -> f64 {
    (y - SEA_LEVEL as f64) / METRE
}

/// The compass with its middle at `at`, its card turned by `card` to the
/// left, and `height` in its window: its meshes start at `first`.
pub fn shown(first: usize, at: DVec3, turned: DQuat, card: f64, height: i32) -> Vec<Placed> {
    let part = |k: usize, from: DVec3, spun: DQuat| {
        placed(first + k, at + turned * from * SIZE, turned * spun, SIZE)
    };
    let mut out = vec![
        part(CASE, DVec3::ZERO, DQuat::IDENTITY),
        part(CARD, DVec3::ZERO, DQuat::from_rotation_z(card)),
    ];
    let signs = height.clamp(-9999, 99999).to_string();
    let n = signs.len() as f64;
    for (k, s) in signs.bytes().enumerate() {
        let x = (k as f64 - (n - 1.0) / 2.0) * APART;
        let which = if s == b'-' {
            MINUS
        } else {
            DIGITS + (s - b'0') as usize
        };
        out.push(part(which, WINDOW + DVec3::X * x, DQuat::IDENTITY));
    }
    out
}

/// How the card swings and what the altimeter reads.
#[derive(Default)]
pub struct Dial {
    /// How far the card is off from north (radians, to the left), and how
    /// fast it swings.
    off: f64,
    speed: f64,
    /// Which way its holder faced last.
    yaw: Option<f64>,
    height: Option<i32>,
}

impl Dial {
    /// `dt` on, held by someone facing `yaw` with their feet at `y`.
    pub fn step(&mut self, yaw: f64, y: f64, dt: f64) {
        let was = self.yaw.replace(yaw).unwrap_or(yaw);
        let turned = (yaw - was + PI).rem_euclid(TAU) - PI;
        self.off = (self.off + turned * DRAGGED).clamp(-1.0, 1.0);
        let steps = (dt * 120.0).ceil().clamp(1.0, 60.0);
        let dt = (dt / steps).min(1.0 / 60.0);
        for _ in 0..steps as usize {
            self.speed -= (self.off * DRAWN + self.speed * DAMPED) * dt;
            self.off += self.speed * dt;
        }
        // (Not to and fro between two numbers.)
        let now = metres(y);
        if self.height.is_none_or(|h| (now - h as f64).abs() > 0.6) {
            self.height = Some(now.round() as i32);
        }
    }

    /// How far the card is turned to the left, as its holder sees it.
    pub fn card(&self) -> f64 {
        self.off - self.yaw.unwrap_or(0.0)
    }

    pub fn height(&self) -> i32 {
        self.height.unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The way on the face that a direction over the ground is, for someone
    /// facing `yaw`: +Y at the mark.
    fn seen(d: &Dial, north: DVec3) -> DVec3 {
        DQuat::from_rotation_z(d.card()) * north
    }

    #[test]
    fn the_letter_at_the_mark_is_the_way_one_faces() {
        // As on the card: east's to the right of north.
        for (yaw, letter) in [
            (0.0, DVec3::Y),
            (PI / 2.0, DVec3::NEG_X),
            (PI, DVec3::NEG_Y),
            (-PI / 2.0, DVec3::X),
        ] {
            let mut d = Dial::default();
            d.step(yaw, 0.0, 0.01);
            assert!(seen(&d, letter).distance(DVec3::Y) < 1e-6, "{yaw}");
        }
    }

    #[test]
    fn it_swings_and_settles_whatever_the_frame_rate() {
        for dt in [1.0 / 20.0, 1.0 / 60.0, 1.0 / 240.0] {
            let mut d = Dial::default();
            d.step(0.0, 0.0, dt);
            d.step(1.0, 0.0, dt);
            assert!(d.off > 0.1, "{}", d.off);
            let mut past = 0.0f64;
            for _ in 0..(3.0 / dt) as u32 {
                d.step(1.0, 0.0, dt);
                past = past.min(d.off);
            }
            assert!(past < -0.02, "{past}");
            assert!(d.off.abs() < 0.01, "{}", d.off);
            // North by way of the back is no turn at all.
            d.step(1.0 + TAU, 0.0, dt);
            assert!(d.off.abs() < 0.01);
        }
    }

    #[test]
    fn it_reads_metres_over_the_sea() {
        let sea = SEA_LEVEL as f64;
        let mut d = Dial::default();
        d.step(0.0, sea, 0.01);
        assert_eq!(d.height(), 0);
        d.step(0.0, sea + 12_345.0, 0.01);
        assert_eq!(d.height(), 123);
        // It doesn't flicker at the half.
        d.step(0.0, sea + 12_352.0, 0.01);
        assert_eq!(d.height(), 123);
        d.step(0.0, sea - 700.0, 0.01);
        assert_eq!(d.height(), -7);
        // The case, the card, and a mesh for each sign of it.
        assert_eq!(shown(0, DVec3::ZERO, DQuat::IDENTITY, 0.0, -7).len(), 4);
        let all = parts();
        for p in shown(0, DVec3::ZERO, DQuat::IDENTITY, 0.0, -1_234_567) {
            assert!(p.0 < all.len() && !all[p.0].0.free.is_empty());
        }
    }
}
