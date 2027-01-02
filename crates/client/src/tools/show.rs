//! How tools look: their models, drawn like players' figures are, and the
//! player's own hands holding them as they see them.

use std::f64::consts::PI;

use brickstead_common::colour as c;
use brickstead_common::protocol::HandLight;
use brickstead_common::shape::Colour;
use brickstead_common::survival::gear::Kit;
use brickstead_common::survival::material;
use glam::{DQuat, DVec3, Vec3};

use super::hook::hand;
use super::{Gear, Tool, compass, ease, fishing, kit, light, rifle, smooth, turned_aside};
use crate::avatar::{ARMS, MIDDLE_AT, Model, PALM};
use crate::camera::Camera;
use crate::mesh::SectionMesh;
use crate::renderer::Placed;

/// The models, in the order of [`parts`].
const PICK: usize = 0;
const HOOK: usize = 1;
const ROPE: usize = 2;
const WING: usize = 3;
const CLAW: usize = 4;
const GLOVE: usize = 5;
const PICKAXE: usize = 6;
const SHOVEL: usize = 7;
const AXE: usize = 8;
const HAMMER: usize = 9;
const SACK: usize = 10;
/// The three trowels; the lights and the compass have several, too.
const TROWEL: usize = 11;
const LIGHT: usize = TROWEL + 3;
const COMPASS: usize = LIGHT + light::PARTS;
/// A net and a rod, and that one's line and float.
const NET: usize = COMPASS + compass::PARTS;
const ROD: usize = NET + 1;
const LINE: usize = NET + 2;
const FLOAT: usize = NET + 3;
pub(crate) const RIFLE: usize = NET + 4;
/// Better tools, swords and armour (`kit.rs`).
pub(super) const KIT: usize = RIFLE + rifle::PARTS;

/// How many there are of the game's own: what packs add comes after.
pub(crate) fn given() -> usize {
    KIT + kit::parts().len()
}

/// A pick's tip, from where it's held; and what touches the wall of a claw
/// and a glove, from the palm.
const TIP: DVec3 = DVec3::new(0.0, 12.6, -8.6);
const CLAW_TIP: DVec3 = DVec3::new(0.0, 5.4, -7.6);
const GLOVE_TIP: DVec3 = DVec3::new(0.0, 3.0, -2.6);

/// What climbs with `tool`: its part, and its tip.
fn climber(tool: Tool) -> (usize, DVec3) {
    match tool {
        Tool::Claws => (CLAW, CLAW_TIP),
        Tool::Gloves => (GLOVE, GLOVE_TIP),
        _ => (PICK, TIP),
    }
}
/// How long a piece of rope is.
const PIECE: f64 = 14.0;

/// The tools' parts, their handles in the middle: a pick pointing along
/// -Z, a hook and a piece of rope along -Z, a wing flying along -Z, a claw and a glove
/// with their fingers up and what holds towards -Z.
pub fn parts() -> Vec<SectionMesh> {
    [pick(), hook(), rope(), wing(), claw(), glove()]
        .into_iter()
        .chain(MINING.map(|t| mining_tool(t, c::METAL, None)))
        .chain([sack()])
        .chain([
            trowel(c::METAL, c::PLANKS),
            trowel(c::DARK_GREY, c::RED),
            trowel(c::GOLD, c::DARK_BLUE),
        ])
        .chain(light::parts())
        .chain(compass::parts())
        .chain([
            fishing::net(),
            fishing::rod(),
            line(0.13, c::WHITE),
            fishing::float(),
        ])
        .chain(rifle::parts())
        .chain(kit::parts())
        .map(|m| m.0)
        .collect()
}

/// What's mined with, in the order of their models.
pub(super) const MINING: [material::Tool; 4] = [
    material::Tool::Pickaxe,
    material::Tool::Shovel,
    material::Tool::Axe,
    material::Tool::Hammer,
];

fn pick() -> Model {
    let mut m = Model::default();
    let v = Vec3::new;
    m.tube(
        &[(v(0.0, -3.4, 0.6), 1.1), (v(0.0, 4.0, 0.0), 1.0)],
        c::BLACK,
    );
    m.tube(
        &[(v(0.0, -4.2, 0.7), 0.7), (v(0.0, -3.4, 0.6), 1.3)],
        c::ORANGE,
    );
    m.tube(
        &[(v(0.0, 4.0, 0.0), 0.75), (v(0.0, 14.0, 0.6), 0.7)],
        c::ORANGE,
    );
    // Its head: a hammer behind, a long bent spike in front.
    m.tube(
        &[
            (v(0.0, 14.4, 4.0), 1.0),
            (v(0.0, 14.6, 2.4), 1.0),
            (v(0.0, 14.8, 0.6), 1.1),
            (v(0.0, 14.7, -2.6), 0.85),
            (v(0.0, 14.0, -5.8), 0.6),
            (v(0.0, 12.6, -8.6), 0.2),
        ],
        c::METAL,
    );
    m
}

/// What's mined with: its handle up from the hand, its edge towards -Z.
/// It's `of` some colour, with bands of `trim` round its handle.
pub(super) fn mining_tool(tool: material::Tool, of: Colour, trim: Option<Colour>) -> Model {
    let mut m = Model::default();
    let v = Vec3::new;
    m.tube(
        &[(v(0.0, -4.5, 0.0), 0.95), (v(0.0, 15.0, 0.0), 0.8)],
        c::PLANKS_DARK,
    );
    for y in [5.0, 9.0].into_iter().filter(|_| trim.is_some()) {
        let band = [(v(0.0, y, 0.0), 1.25), (v(0.0, y + 1.2, 0.0), 1.25)];
        m.tube(&band, trim.unwrap_or(of));
    }
    match tool {
        material::Tool::Pickaxe => m.tube(
            &[
                (v(0.0, 12.6, 8.4), 0.25),
                (v(0.0, 14.6, 4.6), 0.9),
                (v(0.0, 15.4, 0.0), 1.35),
                (v(0.0, 14.6, -4.6), 0.9),
                (v(0.0, 12.6, -8.4), 0.25),
            ],
            of,
        ),
        material::Tool::Shovel => m.block(
            0.0,
            &[
                (13.4, 1.1, 0.8, 0.3, 0.0),
                (15.0, 3.2, 0.6, 0.3, -0.2),
                (19.6, 3.0, 0.5, 0.2, -0.6),
                (22.4, 1.0, 0.3, 0.1, -1.0),
            ],
            of,
        ),
        material::Tool::Axe => m.block(
            0.0,
            &[
                (9.6, 0.25, 0.9, 0.1, -6.2),
                (12.0, 0.8, 3.2, 0.3, -3.4),
                (14.6, 0.8, 3.2, 0.3, -3.4),
                (16.6, 0.25, 0.9, 0.1, -6.2),
            ],
            of,
        ),
        material::Tool::Hammer => m.block(
            0.0,
            &[(12.6, 1.9, 4.2, 0.6, 0.0), (16.2, 1.9, 4.2, 0.6, 0.0)],
            trim.map_or(c::DARK_GREY, |_| of),
        ),
    }
    m
}

fn mines_with(tool: material::Tool, grade: u8) -> usize {
    if let Some(better) = kit::tool(tool, grade) {
        return KIT + better;
    }
    match tool {
        material::Tool::Pickaxe => PICKAXE,
        material::Tool::Shovel => SHOVEL,
        material::Tool::Axe => AXE,
        material::Tool::Hammer => HAMMER,
    }
}

/// A trowel: held by its handle, its blade out along -Z.
fn trowel(blade: Colour, handle: Colour) -> Model {
    let mut m = Model::default();
    let v = Vec3::new;
    m.tube(&[(v(0.0, 0.0, 4.5), 0.9), (v(0.0, 0.0, -2.0), 1.1)], handle);
    m.tube(
        &[
            (v(0.0, 0.0, -2.0), 0.5),
            (v(0.0, 0.2, -4.0), 0.5),
            (v(0.0, -2.0, -5.0), 0.5),
        ],
        c::LIGHT_GREY,
    );
    // Broad where the neck comes down on it, and pointed.
    let rings = [(-3.6, 3.0), (-5.0, 3.6), (-9.0, 2.6), (-14.0, 0.5)].map(|(z, half)| {
        [(-half, -2.4), (half, -2.4), (half, -1.9), (-half, -1.9)]
            .map(|(x, y)| v(x, y, z))
            .to_vec()
    });
    m.loft(&rings, blade);
    m
}

/// A bag left lying, tied up at the top.
fn sack() -> Model {
    let mut m = Model::default();
    m.block(
        0.0,
        &[
            (0.0, 5.0, 5.0, 1.6, 0.0),
            (4.5, 6.4, 6.4, 2.2, 0.0),
            (8.6, 4.4, 4.4, 1.6, 0.0),
            (10.4, 1.9, 1.9, 0.7, 0.0),
        ],
        c::REDDISH_BROWN,
    );
    m.block(
        0.0,
        &[(10.2, 2.3, 2.3, 0.8, 0.0), (11.2, 2.3, 2.3, 0.8, 0.0)],
        c::YELLOW,
    );
    m.block(
        0.0,
        &[(11.2, 1.9, 1.9, 0.7, 0.0), (13.4, 3.4, 3.4, 1.0, 0.0)],
        c::REDDISH_BROWN,
    );
    m
}

/// A bag lying at `at`, `time` seconds on: it turns, to be noticed.
pub fn left_lying(first: usize, at: DVec3, time: f64) -> Placed {
    let up = DVec3::Y * (2.0 + 1.5 * (time * 2.0).sin());
    placed(first + SACK, at + up, DQuat::from_rotation_y(time), 1.2)
}

/// Strokes a second, mining.
pub const STROKES: f64 = 2.6;

/// How far through a stroke mining is at `time`, up (0) to down (1).
pub fn stroke(time: f64) -> f64 {
    let t = (time * STROKES).fract();
    if t < 0.55 {
        smooth(1.0 - t / 0.55)
    } else {
        smooth((t - 0.55) / 0.45).powi(2)
    }
}

fn hook() -> Model {
    let mut m = Model::default();
    let v = Vec3::new;
    m.tube(
        &[(v(0.0, 0.0, 9.0), 0.6), (v(0.0, 0.0, 0.0), 0.8)],
        c::DARK_GREY,
    );
    for (x, y) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
        let at = |out: f32, z: f32| v(x * out, y * out, z);
        m.tube(
            &[
                (at(0.0, 0.4), 0.7),
                (at(2.4, -0.6), 0.65),
                (at(4.4, 0.8), 0.5),
                (at(5.2, 3.6), 0.2),
            ],
            c::METAL,
        );
    }
    m
}

fn rope() -> Model {
    line(0.42, c::TAN)
}

/// A piece of rope or line, so thick.
fn line(thick: f32, colour: Colour) -> Model {
    let mut m = Model::default();
    // (Overlapping the next a little, so it doesn't gape where it bends.)
    let end = PIECE as f32 / 2.0 + 0.3;
    m.tube(
        &[
            (Vec3::new(0.0, 0.0, end), thick),
            (Vec3::new(0.0, 0.0, -end), thick),
        ],
        colour,
    );
    m
}

/// The glider: held by its bar, at the middle.
fn wing() -> Model {
    let mut m = Model::default();
    let v = Vec3::new;
    let nose = v(0.0, 21.0, -24.0);
    let keel = v(0.0, 23.0, 14.0);
    for side in [-1.0f32, 1.0] {
        let tip = v(side * 52.0, 24.0, 8.0);
        // The sail in stripes, from the keel to the tip, billowing.
        let front = |k: f32| nose.lerp(tip, k);
        let back = |k: f32| {
            let p = keel.lerp(tip + v(0.0, 0.0, 6.0), k);
            p + v(0.0, 3.0 * (k * std::f32::consts::PI).sin(), 0.0)
        };
        for k in 0..6 {
            let (a, b) = (k as f32 / 6.0, (k + 1) as f32 / 6.0);
            let colour = if k % 2 == 0 { c::ORANGE } else { c::WHITE };
            let q = [front(a), front(b), back(b), back(a)];
            let mut under = q;
            under.reverse();
            m.quad(q, colour);
            m.quad(under, colour);
        }
        m.tube(&[(nose, 0.8), (tip, 0.6)], c::DARK_GREY);
        m.tube(
            &[(v(side * 9.0, 0.0, 0.0), 0.6), (v(0.0, 22.0, -4.0), 0.6)],
            c::DARK_GREY,
        );
    }
    m.tube(&[(nose, 0.8), (keel, 0.7)], c::DARK_GREY);
    m.tube(
        &[(v(-9.5, 0.0, 0.0), 0.8), (v(9.5, 0.0, 0.0), 0.8)],
        c::BLACK,
    );
    m
}

/// A climbing claw, over a hand: a cuff, a plate over its back, and three
/// bent steel fingers.
fn claw() -> Model {
    let mut m = Model::default();
    let v = Vec3::new;
    m.block(
        0.0,
        &[(-5.6, 2.6, 2.6, 0.9, 0.0), (-2.6, 2.7, 2.7, 0.9, 0.0)],
        c::BLACK,
    );
    m.block(
        0.0,
        &[(-4.7, 2.9, 2.9, 1.0, 0.0), (-3.7, 2.9, 2.9, 1.0, 0.0)],
        c::YELLOW,
    );
    m.block(
        0.0,
        &[
            (-2.6, 2.8, 1.1, 0.5, -1.6),
            (2.6, 3.3, 1.1, 0.5, -1.4),
            (3.6, 3.1, 0.8, 0.4, -1.0),
        ],
        c::DARK_GREY,
    );
    for x in [-2.2f32, 0.0, 2.2] {
        let w = x * 1.25;
        m.tube(
            &[
                (v(x, 1.6, 1.2), 0.85),
                (v(w, 5.4, 0.6), 0.8),
                (v(w, 7.6, -1.8), 0.7),
                (v(w, 7.6, -4.6), 0.55),
                (v(w, 5.4, -7.6), 0.15),
            ],
            c::METAL,
        );
    }
    m
}

/// A gecko glove: fingers spread, each with a round pad, pale underneath.
fn glove() -> Model {
    let mut m = Model::default();
    let v = Vec3::new;
    m.block(
        0.0,
        &[(-6.0, 2.7, 2.6, 0.9, 0.0), (-2.8, 2.5, 2.4, 0.9, 0.0)],
        c::DARK_GREEN,
    );
    m.block(
        0.0,
        &[
            (-2.8, 2.4, 1.5, 0.7, 0.6),
            (-0.5, 3.3, 1.4, 0.8, 0.9),
            (3.2, 3.2, 1.2, 0.7, 1.1),
        ],
        c::LIME,
    );
    m.block(
        0.0,
        &[(-1.6, 2.3, 0.3, 0.1, 2.3), (2.4, 2.4, 0.3, 0.1, 2.3)],
        c::CREAM,
    );
    for (from, to) in [
        (v(-2.4, 2.8, -1.1), v(-4.6, 6.6, -1.4)),
        (v(-0.8, 3.0, -1.1), v(-1.6, 8.0, -1.4)),
        (v(0.8, 3.0, -1.1), v(1.6, 8.0, -1.4)),
        (v(2.4, 2.8, -1.1), v(4.6, 6.6, -1.4)),
        (v(0.0, -1.0, -1.0), v(5.6, 0.6, -1.4)),
    ] {
        m.tube(&[(from, 0.9), (to, 0.75)], c::LIME);
        // The pad: a short thick disc facing the wall.
        m.tube(
            &[(to + v(0.0, 0.0, 0.7), 1.5), (to - v(0.0, 0.0, 0.6), 1.6)],
            c::LIME,
        );
        m.tube(
            &[(to - v(0.0, 0.0, 0.6), 1.35), (to - v(0.0, 0.0, 1.1), 1.25)],
            c::CREAM,
        );
    }
    m
}

/// A part drawn with its middle at `at`.
pub(super) fn placed(part: usize, at: DVec3, turned: DQuat, scale: f64) -> Placed {
    let middle = turned * DVec3::splat(MIDDLE_AT * scale);
    (part, at - middle, scale as f32, turned)
}

/// Turned so that -Z goes along `dir`.
pub(super) fn facing(dir: DVec3) -> DQuat {
    let dir = dir.normalize_or(DVec3::NEG_Z);
    let level = DVec3::new(dir.x, 0.0, dir.z);
    let yaw = if level.length_squared() > 1e-9 {
        (-dir.x).atan2(-dir.z)
    } else {
        0.0
    };
    DQuat::from_rotation_y(yaw) * DQuat::from_rotation_x(dir.y.clamp(-1.0, 1.0).asin())
}

/// Rope from `a` to `b`, `length` of it: straight if that's no more than
/// it takes, else hanging. `part` is what it's of.
fn strung(part: usize, a: DVec3, b: DVec3, length: f64) -> Vec<Placed> {
    let far = a.distance(b);
    if far < 1.0 {
        return Vec::new();
    }
    // (How far a shallow bow of that length hangs.)
    let slack = (length - far).max(0.0);
    let sag = (0.375 * slack * far).sqrt().min(0.5 * length);
    let n = ((far + slack) / PIECE).ceil().clamp(1.0, 90.0);
    let at = |k: f64| {
        let f = k / n;
        a.lerp(b, f) - DVec3::Y * 4.0 * sag * f * (1.0 - f)
    };
    let mut out = Vec::new();
    for k in 0..n as usize {
        let (p, q) = (at(k as f64), at(k as f64 + 1.0));
        // Pieces are only ever as long as they are: a stretch longer than
        // one gets as many as it takes.
        let m = (p.distance(q) / PIECE).ceil().max(1.0) as usize;
        for j in 0..m {
            let mid = p.lerp(q, (j as f64 + 0.5) / m as f64);
            out.push(placed(part, mid, facing(q - p), 1.0));
        }
    }
    out
}

/// Where hand `k` (right, left) has its tool while nothing else has a say,
/// from the eye, and how it's turned: `back` as far as it strikes, and `chop`
/// the same at nothing but air.
fn at_rest(tool: Tool, k: usize, back: f64, chop: f64, breath: f64) -> (DVec3, DQuat) {
    let side = if k == 0 { 1.0 } else { -1.0 };
    match tool {
        Tool::Picks | Tool::Claws | Tool::Gloves => {
            let at = DVec3::new(side * 11.0, -13.0 + breath + 4.0 * chop, -17.5 - 4.0 * chop);
            let turned =
                DQuat::from_rotation_y(side * 0.25) * DQuat::from_rotation_x(-0.35 - 0.6 * chop);
            (at, turned)
        }
        Tool::Hook => {
            let at = DVec3::new(side * 8.0, -9.0 + breath, -17.0);
            let out = back * if k == 0 { 6.0 } else { 0.0 };
            (at - DVec3::Z * out, facing(DVec3::new(0.0, -0.5, -1.0)))
        }
        Tool::Compass
        | Tool::Rifle(_)
        | Tool::Given(_)
        | Tool::Flashlight
        | Tool::Trowel
        | Tool::SteelTrowel
        | Tool::GoldenTrowel => {
            let at = DVec3::new(side * 7.2, -10.0 + breath, -17.0);
            (at, DQuat::IDENTITY)
        }
        Tool::Net | Tool::Rod | Tool::Fish => {
            let out = back * if k == 0 { 1.0 } else { 0.0 };
            let at = DVec3::new(side * 8.5, -10.5 + breath + 2.0 * out, -18.0 - 5.0 * out);
            let tip = match tool {
                Tool::Net => 0.45 - 1.1 * out,
                Tool::Rod => 0.1 + 0.6 * out,
                _ => 0.0,
            };
            (at, DQuat::from_rotation_x(tip))
        }
        Tool::Glider => {
            let at = DVec3::new(side * 6.5, -9.5 + breath, -17.0);
            (at, DQuat::IDENTITY)
        }
    }
}

/// A line from the tip of a rod, and its float.
fn line_out(first: usize, tip: DVec3, float: DVec3, bites: bool, time: f64) -> Vec<Placed> {
    // Drawn under, and up again, when something has it.
    let dip = if bites {
        6.0 + 5.0 * (time * 13.0).sin()
    } else {
        0.8 * (time * 2.1).sin()
    };
    let there = float - DVec3::Y * dip;
    let slack = if bites { 1.0 } else { 1.0002 };
    // (A piece is as long as it is, and mustn't stick out over the tip.)
    let tip = tip + (float - tip).normalize_or_zero() * 0.45 * PIECE;
    let end = there + DVec3::Y * 7.0;
    let mut out = strung(first + LINE, tip, end, slack * tip.distance(end));
    out.push(placed(first + FLOAT, there, DQuat::IDENTITY, 1.6));
    out
}

/// What another player holds, their hands at `hands` (right, left) and
/// facing `yaw`, banked so far to the left under a glider: the meshes' numbers start at `first`.
pub fn in_hands(
    first: usize,
    holding: brickstead_common::protocol::Holding,
    hands: [(DVec3, DQuat); 2],
    (yaw, bank): (f64, f64),
    climbing: f64,
    kit: Kit,
) -> Vec<Placed> {
    use brickstead_common::protocol::Holding;
    let ahead = DQuat::from_rotation_y(yaw);
    // Hanging down, they point ahead; in a wall, they're upright.
    let carried = |turned: DQuat| turned * DQuat::from_rotation_x(-1.3);
    match holding {
        Holding::Nothing | Holding::Rifle { .. } | Holding::Given { .. } => Vec::new(),
        Holding::Picks(_) | Holding::Claws(_) | Holding::Gloves(_) => hands
            .iter()
            .map(|&(at, turned)| {
                let up = ahead * DQuat::from_rotation_x(-0.15);
                let turned = carried(turned).slerp(up, climbing);
                let part = match holding {
                    Holding::Claws(_) => CLAW,
                    Holding::Gloves(_) => GLOVE,
                    _ => PICK,
                };
                placed(first + part, at, turned, 1.0)
            })
            .collect(),
        Holding::Tool(tool) => {
            let (at, turned) = hands[0];
            vec![placed(
                first + mines_with(tool, kit.tools),
                at,
                carried(turned),
                1.0,
            )]
        }
        Holding::Sword => {
            let (at, turned) = hands[0];
            let sword = kit::sword(kit.sword);
            (sword.iter())
                .map(|s| placed(first + KIT + s, at, carried(turned), 1.0))
                .collect()
        }
        Holding::Net | Holding::Rod => {
            let (at, _) = hands[0];
            let part = if holding == Holding::Net { NET } else { ROD };
            let turned = ahead * DQuat::from_rotation_x(-0.2);
            vec![placed(first + part, at, turned, 1.0)]
        }
        Holding::Hook(None) => {
            let (at, turned) = hands[0];
            vec![placed(first + HOOK, at, turned * facing(DVec3::NEG_Y), 1.0)]
        }
        Holding::Hook(Some(at)) => {
            let from = hands[0].0;
            let mut out = strung(first + ROPE, from, at, 0.0);
            out.push(placed(first + HOOK, at, facing(at - from), 1.0));
            out
        }
        Holding::Compass => {
            // Flat on their hand, tipped up to them.
            let turned = ahead * DQuat::from_rotation_x(-0.9);
            let at = hands[0].0 + ahead * DVec3::new(0.0, 3.0, -1.0);
            let height = compass::metres(at.y - 26.0).round() as i32;
            compass::shown(first + COMPASS, at, turned, -yaw, height)
        }
        // Folded, it's in their pack.
        Holding::Glider(false) => Vec::new(),
        Holding::Glider(true) => {
            let at = (hands[0].0 + hands[1].0) / 2.0;
            let turned = ahead * DQuat::from_rotation_z(bank);
            vec![placed(first + WING, at, turned, 1.0)]
        }
    }
}

/// Another player's light in their left hand (`light::in_hand`).
pub fn light_in_hand(first: usize, what: HandLight, hand: DVec3, look: DQuat) -> Option<Placed> {
    light::in_hand(first + LIGHT, what, hand, look)
}

/// How the player's own hands are, as they see them: each going from
/// where it was to where it's to be.
#[derive(Default)]
pub struct Hands {
    /// How long ago each last struck (seconds, right and left).
    since: [Option<f64>; 2],
    /// Where each was when it did: its tool's handle and how that's
    /// turned, in the world.
    from: [Option<(DVec3, DQuat)>; 2],
    pub(super) now: [Option<(DVec3, DQuat)>; 2],
    /// How far the wing is spread, and the picks are in a wall, 0 to 1.
    spread: f64,
    planted: f64,
    /// How far the upper body's turned from the wall, looking to the side:
    /// to the left, or less than nothing to the right.
    aside: f64,
    dial: compass::Dial,
    /// Seconds, for breathing.
    time: f64,
}

/// How far round an arm goes with the view, off the wall (radians).
const ASIDE: f64 = 1.4;
/// How long a strike takes (seconds).
const STRIKE: f64 = 0.2;
/// The player's own hands are drawn this much nearer, and as much
/// smaller: they look the same, and never go into a wall in front.
pub(crate) const NEARER: f64 = 0.4;

impl Hands {
    /// Hand `k` (right, left) strikes now.
    pub fn strike(&mut self, k: usize) {
        self.since[k] = Some(0.0);
        self.from[k] = self.now[k];
    }
}

impl Gear {
    /// The player's own hand while they mine, from the first stroke on.
    fn mining_hand(&mut self, view: &Camera, first: usize, kit: Kit, dt: f64) -> Vec<Placed> {
        let mut out = self.light_hand(view, first + LIGHT);
        self.fights = (self.fights - dt).max(0.0);
        let sword = kit::sword(kit.sword).filter(|_| self.fights > 0.0);
        let with = match self.mining {
            Some(tool) => Some(mines_with(tool, kit.tools)),
            None => sword.map(|s| KIT + s),
        };
        let Some(with) = with else {
            self.hands.time = 0.0;
            return out;
        };
        self.hands.time += dt;
        let look = DQuat::from_rotation_y(view.yaw as f64)
            * DQuat::from_rotation_x(view.pitch as f64)
            * DQuat::from_rotation_z(view.roll as f64);
        let down = stroke(self.hands.time);
        let hand = view.pos + look * DVec3::new(9.5, -10.5 - 3.0 * down, -17.0 - 5.0 * down);
        let turned =
            look * DQuat::from_rotation_y(0.25) * DQuat::from_rotation_x(0.35 - 1.25 * down);
        let near = |(part, at, scale, turned): Placed| {
            let middle = view.pos + (at - view.pos) * NEARER;
            (part, middle, scale * NEARER as f32, turned)
        };
        let (part, at) = arm(0, view.pos, look, hand);
        out.extend([
            near(placed(first + with, hand, turned, 0.8)),
            near(placed(part, at.0, at.1, 1.0)),
        ]);
        out
    }

    /// The player's own hands and what's in them, seen from `view`, `dt`
    /// after they last were. `first` is where the tools' meshes start.
    pub fn first_person(&mut self, view: &Camera, first: usize, kit: Kit, dt: f64) -> Vec<Placed> {
        let Some(tool) = self.held.filter(|t| *t != Tool::Flashlight) else {
            return self.mining_hand(view, first, kit, dt);
        };
        let h = &mut self.hands;
        h.time = (h.time + dt) % 1000.0;
        let planted = self.climb.is_some() || self.mantle.is_some();
        ease(&mut h.planted, planted as u8 as f64, 14.0, dt);
        ease(&mut h.spread, self.glide.is_some() as u8 as f64, 9.0, dt);

        let eye = view.pos;
        let look = DQuat::from_rotation_y(view.yaw as f64)
            * DQuat::from_rotation_x(view.pitch as f64)
            * DQuat::from_rotation_z(view.roll as f64);
        let breath = 0.25 * (h.time * 1.7).sin();
        if matches!(tool, Tool::Rifle(_)) {
            return self.rifle.shown(view, first + RIFLE, look, breath);
        }
        if matches!(tool, Tool::Given(_)) {
            let mut out = self.blaster.shown(view, first + given(), look, breath);
            // (Three or more: both hands are on it.)
            if out.len() < 3 {
                out.extend(self.light_hand(view, first + LIGHT));
            }
            return out;
        }
        // Looking to the side from a wall, that arm goes along; both are
        // wanted to climb with.
        let wall = self.climb.as_ref().map(|c| {
            let yaw = (-c.into.x).atan2(-c.into.z);
            let off = view.yaw as f64 - yaw;
            (c.still(), yaw, (off + PI).rem_euclid(2.0 * PI) - PI)
        });
        let aside = match wall {
            Some((true, _, off)) => turned_aside(off, h.aside),
            _ => 0.0,
        };
        ease(&mut h.aside, aside, 7.0, dt);
        let swing = |since: Option<f64>| {
            let t = (since.unwrap_or(1.0) / STRIKE).min(1.0);
            // Drawn back, then quickly in.
            (t, (PI * t.powf(1.4)).sin())
        };
        // Each hand's tool: where it's held and how it's turned.
        let mut hold = [(DVec3::ZERO, DQuat::IDENTITY); 2];
        for (k, hold) in hold.iter_mut().enumerate() {
            let side = if k == 0 { 1.0 } else { -1.0 };
            if let Some(s) = &mut h.since[k] {
                *s += dt;
            }
            let (t, back) = swing(h.since[k]);
            let rest = at_rest(tool, k, back, back * (1.0 - h.planted), breath);
            let rest = (eye + look * rest.0, look * rest.1);
            *hold = rest;
            if let (true, Some(c)) = (tool.climbs(), &self.climb) {
                // Its tip where it's dug in, the handle leaning out from
                // the wall.
                let yaw = (-c.into.x).atan2(-c.into.z);
                let turned = DQuat::from_rotation_y(yaw)
                    * DQuat::from_rotation_z(side * 0.1)
                    * DQuat::from_rotation_x(-0.12);
                let dug = (c.tips[k] - turned * climber(tool).1, turned);
                let from = h.from[k].unwrap_or(rest);
                let s = smooth(t.powf(1.6));
                let at = from.0.lerp(dug.0, s) + (DVec3::Y * 3.0 - c.into * 5.0) * back;
                let turned = from.1.slerp(dug.1, s) * DQuat::from_rotation_x(0.75 * back);
                *hold = (at, turned);
                let out = (-side * h.aside).max(0.0);
                if out > 0.0 {
                    // Before their chest, as far as that turns.
                    let off = wall.map_or(0.0, |w| w.2.abs().min(ASIDE));
                    let chest = DQuat::from_rotation_y(yaw - side * off)
                        * DQuat::from_rotation_x((view.pitch as f64 * 0.7).clamp(-0.7, 0.7));
                    let free = eye + chest * DVec3::new(side * 8.0, -10.0 + breath, -19.0);
                    let tilt = DQuat::from_rotation_z(-side * 0.25) * DQuat::from_rotation_x(-0.3);
                    *hold = (
                        at.lerp(free, 0.9 * out),
                        turned.slerp(chest * tilt, 0.9 * out),
                    );
                }
            } else if tool.climbs() && h.planted > 0.01 {
                // Let go of the wall: back to rest.
                let from = h.now[k].unwrap_or(rest);
                let s = 1.0 - h.planted;
                *hold = (from.0.lerp(rest.0, s), from.1.slerp(rest.1, s));
            }
            h.now[k] = Some(*hold);
        }

        let mut out = Vec::new();
        let mut near = |(part, at, scale, turned): Placed| {
            let middle = eye + (at - eye) * NEARER;
            out.push((part, middle, scale * NEARER as f32, turned));
        };
        let mut world = Vec::new();
        match tool {
            Tool::Picks | Tool::Claws | Tool::Gloves => {
                for (at, turned) in hold {
                    near(placed(first + climber(tool).0, at, turned, 1.0));
                }
            }
            Tool::Hook => {
                let (at, turned) = hold[0];
                match &self.hook {
                    None => near(placed(first + HOOK, at, turned, 1.0)),
                    Some(hook) => {
                        // The rope's drawn as it is, from just before the
                        // hands: it goes to something in the world.
                        let from = hand(eye) + look * DVec3::new(2.0, 0.0, -12.0);
                        let (there, along, length) = hook.shown(from);
                        world = strung(first + ROPE, from, there, length);
                        world.push(placed(first + HOOK, there, facing(along), 1.0));
                        // Both hands on it.
                        let way = (there - from).normalize_or(DVec3::NEG_Z);
                        hold[0].0 = from + way * 5.0;
                        hold[1].0 = from + way * 0.5;
                    }
                }
            }
            // (That's in `light_hand`.)
            Tool::Flashlight | Tool::Rifle(_) | Tool::Given(_) => {}
            Tool::Trowel | Tool::SteelTrowel | Tool::GoldenTrowel => {
                let which = match tool {
                    Tool::Trowel => 0,
                    Tool::SteelTrowel => 1,
                    _ => 2,
                };
                let (at, turned) = hold[0];
                let turned = turned * DQuat::from_rotation_y(0.35) * DQuat::from_rotation_x(0.25);
                near(placed(first + TROWEL + which, at, turned, 1.0));
            }
            Tool::Net => near(placed(first + NET, hold[0].0, hold[0].1, 0.6)),
            // (What it is, is put there by whoever knows how they look.)
            Tool::Fish => {}
            Tool::Rod => {
                let (at, turned) = hold[0];
                near(placed(first + ROD, at, turned, 0.8));
                if let Some((float, bites)) = self.float {
                    let tip = at + turned * fishing::ROD_TIP * 0.8;
                    world = line_out(first, tip, float, bites, h.time);
                }
            }
            Tool::Compass => {
                let feet = eye.y - crate::camera::EYE;
                h.dial.step(view.yaw as f64, feet, dt);
                let at = eye + look * DVec3::new(7.2, -1.1 + breath, -17.0);
                let turned = look * DQuat::from_rotation_x(-0.35);
                let (card, height) = (h.dial.card(), h.dial.height());
                for p in compass::shown(first + COMPASS, at, turned, card, height) {
                    near(p);
                }
            }
            Tool::Glider => {
                if h.spread > 0.02 {
                    let mid = (hold[0].0 + hold[1].0) / 2.0;
                    let folded = 0.3 + 0.7 * h.spread;
                    // (Partly as it's turned, which isn't quite where they
                    // look.)
                    let turned =
                        (self.glide.as_ref()).map_or(look, |g| look.slerp(g.turned(), 0.6));
                    near(placed(first + WING, mid, turned, folded));
                }
            }
        }
        let show_arms = match tool {
            Tool::Glider => h.spread > 0.02,
            Tool::Compass
            | Tool::Hook
            | Tool::Trowel
            | Tool::SteelTrowel
            | Tool::GoldenTrowel
            | Tool::Net
            | Tool::Rod
            | Tool::Fish
                if self.hook.is_none() =>
            {
                // Only the hand that throws (or holds it).
                let (part, at) = arm(0, eye, look, hold[0].0);
                near(placed(part, at.0, at.1, 1.0));
                world.extend(self.light_hand(view, first + LIGHT));
                false
            }
            _ => true,
        };
        if show_arms {
            for (k, hold) in hold.iter().enumerate() {
                let (part, at) = arm(k, eye, look, hold.0);
                near(placed(part, at.0, at.1, 1.0));
            }
        }
        out.extend(world);
        out
    }
}

/// The player's own arm `k` (right, left), reaching to `hand` from their
/// shoulder: which part, where its joint is and how it's turned.
pub(crate) fn arm(k: usize, eye: DVec3, look: DQuat, hand: DVec3) -> (usize, (DVec3, DQuat)) {
    let side = if k == 0 { 1.0 } else { -1.0 };
    let palm = PALM * DVec3::new(side, 1.0, 1.0);
    let shoulder = eye + look * DVec3::new(side * 9.0, -15.0, 4.0);
    let reach = (hand - shoulder).normalize_or(DVec3::NEG_Z);
    // As it hangs, turned to where it's to go: the way the view is, so its
    // elbow stays down.
    let ready = look * DQuat::from_rotation_x(PI / 2.0);
    let turned = DQuat::from_rotation_arc((ready * palm).normalize(), reach) * ready;
    (ARMS[k], (hand - turned * palm, turned))
}
