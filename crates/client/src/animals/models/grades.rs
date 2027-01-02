//! What tells a stronger foe from a plain one: a hardened one has a crown of
//! iron spikes, and iron in its colours; a dread one is black and dark red
//! all over, with a crown of gold and a ruby in it. (And each is larger than
//! the last, `fauna::grown`.)

use super::*;

/// Where on which part the crown sits, and how wide.
fn head(species: Species) -> (Role, Vec3, f32) {
    match species {
        Species::RustHound => (Role::Head, v(0.0, 2.6, -2.6), 3.6),
        Species::Cinder => (Role::Body, v(0.0, 4.2, 0.0), 4.8),
        Species::Wrecker => (Role::Head, v(0.0, 9.4, -4.0), 6.6),
        Species::Witch => (Role::Head, v(0.0, 9.4, 0.0), 5.6),
        Species::Bramble => (Role::Body, v(0.0, 14.0, 0.0), 6.0),
        Species::Scarecrow => (Role::Head, v(0.0, 11.4, 0.0), 6.4),
        Species::Snowman => (Role::Head, v(0.0, 14.2, 0.0), 7.4),
        Species::Grin => (Role::Head, v(0.0, 9.6, 1.0), 6.0),
        Species::Wireman => (Role::Head, v(0.0, 8.2, 0.0), 3.4),
        Species::Snatchbox => (Role::Body, v(0.0, 23.5, 0.0), 8.0),
        Species::BathDuck => (Role::Head, v(0.0, 17.0, 0.0), 6.6),
        Species::Papercut => (Role::Head, v(0.0, 10.6, 0.0), 1.4),
        _ => (Role::Head, v(0.0, 17.6, -2.0), 11.0),
    }
}

/// How light a colour is, 0 to 1.
fn light(colour: Colour) -> f32 {
    let rgb = c::COLOURS.get(colour.0 as usize).map_or([0; 3], |d| d.rgb);
    let [r, g, b] = rgb.map(|v| v as f32 / 255.0);
    0.3 * r + 0.6 * g + 0.1 * b
}

/// What burns or glows goes on doing that.
fn glows(colour: Colour) -> bool {
    [c::LAMP, c::TUBE, c::FLAME, c::MAGMA].contains(&colour) || c::CRYSTALS.contains(&colour)
}

/// `colour` as one of grade `grade` has it.
fn coat(colour: Colour, grade: u8) -> Colour {
    match (grade, light(colour)) {
        (0, _) => colour,
        // (Whatever it saw or lived by, it's red.)
        (2, _) if glows(colour) => c::CRYSTAL_RUBY,
        (_, _) if glows(colour) => colour,
        // Every other of its colours turns to iron: the darker ones.
        (1, l) if l < 0.16 => c::DARK_GREY,
        (1, l) if l < 0.34 => c::METAL,
        (1, _) => colour,
        (_, l) if l < 0.2 => c::OBSIDIAN,
        (_, l) if l < 0.42 => c::BLACK,
        (_, l) if l < 0.62 => c::DARK_RED,
        _ => c::SCORCHED,
    }
}

/// `shape`, of a foe of that grade.
pub fn graded(species: Species, mut shape: Shape, grade: u8) -> Shape {
    if grade == 0 {
        return shape;
    }
    for (_, _, model) in &mut shape.parts {
        for q in &mut model.0.free {
            let was = Colour(q.colour_edges as u16);
            q.colour_edges = q.colour_edges & !0xffff | coat(was, grade).0 as u32;
        }
    }
    let (role, at, r) = head(species);
    if let Some(part) = shape.parts.iter_mut().find(|p| p.0 == role) {
        crown(&mut part.2, at, r, grade);
    }
    shape
}

/// Spikes in a ring `r` round about `at`, the front one the highest.
fn crown(m: &mut Model, at: Vec3, r: f32, grade: u8) {
    let gold = grade == 2;
    let colour = if gold { c::GOLD } else { c::METAL };
    let many = if gold { 8 } else { 6 };
    for k in 0..many {
        let (s, co) = (k as f32 / many as f32 * std::f32::consts::TAU).sin_cos();
        let out = v(s, 0.0, -co);
        let high = r * if k == 0 { 1.5 } else { 1.05 };
        let foot = at + out * r;
        m.cube(foot, v(0.42 * r, 0.24 * r, 0.42 * r), colour);
        m.cone(foot, foot + out * 0.3 * r + Vec3::Y * high, 0.3 * r, colour);
    }
    if gold {
        let front = at - Vec3::Z * 1.45 * r;
        m.cube(front, v(0.26 * r, 0.34 * r, 0.16 * r), c::CRYSTAL_RUBY);
    }
}
