//! Where players and constructs are, in as few bytes as show: it's most of
//! what a server says, to everyone many times a second. `bitcode` packs each
//! field of a list by how far its values are apart, so what's whole numbers
//! of small steps takes two bytes where a `f64` takes eight.

use glam::{DQuat, DVec3};

use super::{HandLight, Holding, PlayerState, Posture};
use crate::survival::gear::Kit;

/// Steps to a unit that places are told in.
const STEPS: f64 = 64.0;

/// A place, to the nearest step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
struct Spot {
    x: i64,
    y: i64,
    z: i64,
}

impl Spot {
    fn new(at: DVec3) -> Self {
        let [x, y, z] = (at * STEPS).round().as_i64vec3().to_array();
        Self { x, y, z }
    }

    fn get(self) -> DVec3 {
        DVec3::new(self.x as f64, self.y as f64, self.z as f64) / STEPS
    }
}

/// How something's turned: three parts of its quaternion, and which is left
/// out. That's the largest, so the others are no more than this, and it
/// follows from them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
struct Turned {
    left_out: u8,
    a: i16,
    b: i16,
    c: i16,
}

const MOST: f64 = std::f64::consts::FRAC_1_SQRT_2;

impl Turned {
    fn new(rot: DQuat) -> Self {
        let q = rot.normalize().to_array();
        let largest = (0..4).max_by(|&a, &b| q[a].abs().total_cmp(&q[b].abs()));
        let left_out = largest.unwrap_or(3);
        // (Turned the other way round all four, it's the same.)
        let to = i16::MAX as f64 / MOST * q[left_out].signum();
        let [a, b, c] = [1, 2, 3].map(|k| (q[(left_out + k) % 4] * to).round() as i16);
        Self {
            left_out: left_out as u8,
            a,
            b,
            c,
        }
    }

    fn get(self) -> DQuat {
        // (Whatever a server says.)
        let left_out = self.left_out as usize % 4;
        let mut q = [0.0; 4];
        for (k, v) in [self.a, self.b, self.c].into_iter().enumerate() {
            q[(left_out + k + 1) % 4] = v as f64 * MOST / i16::MAX as f64;
        }
        let rest: f64 = q.iter().map(|v| v * v).sum();
        q[left_out] = (1.0 - rest).max(0.0).sqrt();
        DQuat::from_array(q).normalize()
    }
}

/// Where construct `id` is: a point `p` of it as spawned is now at
/// `centre + offset + rot * (p - centre)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub struct Moved {
    pub id: u32,
    offset: Spot,
    rot: Turned,
}

impl Moved {
    pub fn new(id: u32, offset: DVec3, rot: DQuat) -> Self {
        Self {
            id,
            offset: Spot::new(offset),
            rot: Turned::new(rot),
        }
    }

    pub fn offset(&self) -> DVec3 {
        self.offset.get()
    }

    pub fn rot(&self) -> DQuat {
        self.rot.get()
    }
}

/// An angle (radians), in 65536ths of a turn.
fn angle(a: f32) -> i16 {
    (a as f64 / std::f64::consts::TAU * 65536.0).round() as i64 as i16
}

fn radians(a: i16) -> f32 {
    (a as f64 / 65536.0 * std::f64::consts::TAU) as f32
}

/// A player as others are told of them (`PlayerState`).
#[derive(Clone, Copy, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Sighting {
    pub id: u32,
    pos: Spot,
    yaw: i16,
    pitch: i16,
    seated: bool,
    holding: Holding,
    light: HandLight,
    posture: Posture,
    kit: Kit,
}

impl Sighting {
    pub fn new(p: &PlayerState) -> Self {
        Self {
            id: p.id,
            pos: Spot::new(p.pos),
            yaw: angle(p.yaw),
            pitch: angle(p.pitch),
            seated: p.seated,
            holding: p.holding,
            light: p.light,
            posture: p.posture,
            kit: p.kit,
        }
    }

    pub fn state(&self) -> PlayerState {
        PlayerState {
            id: self.id,
            pos: self.pos.get(),
            yaw: radians(self.yaw),
            pitch: radians(self.pitch),
            seated: self.seated,
            holding: self.holding,
            light: self.light,
            posture: self.posture,
            kit: self.kit,
        }
    }

    /// Whether they've only moved or turned since `before`.
    pub fn only_moved(&self, before: &Self) -> bool {
        let as_before = Self {
            pos: before.pos,
            yaw: before.yaw,
            pitch: before.pitch,
            ..*self
        };
        as_before == *before
    }
}

/// What's new of the other players a client can see.
#[derive(Clone, Debug, Default, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct PlayerNews {
    /// Those who came into sight, moved or changed.
    pub here: Vec<Sighting>,
    /// Those who aren't there any more, by id.
    pub gone: Vec<u32>,
}

impl PlayerNews {
    pub fn is_empty(&self) -> bool {
        self.here.is_empty() && self.gone.is_empty()
    }
}

/// A player `far` (units) off is told of every so many tenths of a second, if
/// they've only moved. Clients ease them along as much slower, so they go as
/// smoothly: from where it's two they're some 30 pixels tall, from where it's
/// sixteen four. But who has a rifle in hand, and its sight to look through,
/// or what a pack has that fires, has to hit them.
pub fn sighted_every(far: f64, in_hand: Holding) -> u32 {
    match far {
        _ if matches!(in_hand, Holding::Rifle { .. } | Holding::Given { .. }) => 1,
        f if f < 1800.0 => 1,
        f if f < 3600.0 => 2,
        f if f < 7200.0 => 4,
        f if f < 14_400.0 => 8,
        _ => 16,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{ServerMsg, to_wire};

    /// Far nearer than anybody could see, however it's turned.
    #[test]
    fn constructs_are_told_as_they_are() {
        let mut rot = DQuat::IDENTITY;
        for k in 0..2000 {
            let axis = DVec3::new((k as f64).sin(), 0.3, (k as f64 * 0.7).cos()).normalize();
            rot = (DQuat::from_axis_angle(axis, 0.37) * rot).normalize();
            let offset = DVec3::new(k as f64 * 1234.567, -0.3 * k as f64, 7.0 / 3.0);
            for rot in [rot, -rot] {
                let m = Moved::new(k, offset, rot);
                assert!(m.offset().distance(offset) < 0.02);
                // Of something 100 studs long, its ends.
                let end = DVec3::new(0.0, 600.0, 800.0);
                let off = (m.rot() * end).distance(rot * end);
                assert!(off < 0.08, "{off}");
            }
        }
        let still = Moved::new(1, DVec3::ZERO, DQuat::IDENTITY);
        assert_eq!(
            (still.offset(), still.rot()),
            (DVec3::ZERO, DQuat::IDENTITY)
        );
    }

    #[test]
    fn nonsense_from_a_server_is_a_rotation_too() {
        let all = Turned {
            left_out: 255,
            a: i16::MIN,
            b: i16::MIN,
            c: i16::MIN,
        };
        assert!(all.get().is_normalized());
    }

    /// A town's windmills: some eleven bytes each, where as floats they're 41.
    #[test]
    fn a_hundred_windmills_take_little() {
        let all = (0..108).map(|k| {
            let turn = DQuat::from_rotation_z(k as f64);
            Moved::new(40 + k, turn * DVec3::X * 90.0 - DVec3::X * 90.0, turn)
        });
        let bytes = to_wire(&ServerMsg::ConstructsMove(all.collect())).len();
        assert!(bytes < 108 * 14, "{bytes}");
    }

    #[test]
    fn players_are_told_as_they_are() {
        for k in 0..100 {
            let p = PlayerState {
                id: k,
                pos: DVec3::new(-1e7 + k as f64 / 3.0, 77.7, 1e6),
                yaw: k as f32 * 0.06 - 3.0,
                pitch: k as f32 * 0.03 - 1.5,
                seated: k % 2 == 0,
                holding: Holding::Glider(true),
                light: HandLight::Torch,
                posture: Posture::Prone,
                kit: Kit::default(),
            };
            let told = Sighting::new(&p);
            let s = told.state();
            assert!(s.pos.distance(p.pos) < 0.02);
            let turned = (s.yaw - p.yaw).abs().max((s.pitch - p.pitch).abs());
            assert!(turned < 1e-4, "{turned}");
            let as_told = PlayerState {
                pos: p.pos,
                yaw: p.yaw,
                pitch: p.pitch,
                ..s
            };
            assert_eq!(as_told, p);
            let on = PlayerState {
                pos: p.pos + 1.0,
                yaw: 0.0,
                ..p
            };
            assert!(Sighting::new(&on).only_moved(&told));
            let up = PlayerState {
                posture: Posture::Standing,
                ..on
            };
            assert!(!Sighting::new(&up).only_moved(&told));
        }
    }
}
