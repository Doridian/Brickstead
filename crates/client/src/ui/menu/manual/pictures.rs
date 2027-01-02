//! The booklet's pictures: for each setting a small build of the game's own
//! pieces that shows what it does, as it's set. What bricks can't show
//! (sound, light, a turn) is printed beside them.

use brickstead_common::colour::*;
use brickstead_common::lattice::{UNITS_PER_BRICK as B, UNITS_PER_PLATE as P, UNITS_PER_STUD as S};
use brickstead_common::shape::Colour;
use glam::Vec2;

use super::print::Print;
use crate::ui::inventory::Rect;
use crate::ui::menu::bricks::Build;
use crate::ui::options::{Item, Options};

/// What a picture's of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Of {
    Item(Item),
    Hdr,
    /// The brick there are so many of, at a chapter's head.
    Chapter(u8),
}

/// All of them stand in a room this big (units), so that a stud is as big in
/// one as in another.
pub(super) const ROOM: [f32; 3] = [60.0, 44.0, 60.0];

/// Which of its pictures `of` has with these options.
pub(super) fn set(of: Of, o: &Options, hdr: bool) -> u16 {
    let Of::Item(item) = of else {
        return hdr as u16;
    };
    // (So many steps of a slider make a difference in the picture.)
    let steps = |n: u16| (o.along(item).unwrap_or(0.0) * n as f32).round() as u16;
    match item {
        Item::Volume | Item::Weather => steps(4),
        Item::Mouse | Item::Distance => steps(2),
        Item::Fov => steps(6),
        Item::Bright => steps(3),
        Item::Tape => steps(5),
        _ => o.chosen(item).map_or(u16::MAX, |k| k as u16),
    }
}

/// A fir, its trunk's corner at (x, z), `y` up.
fn fir(b: &mut Build, [x, y, z]: [i32; 3], leaf: Colour, trunk: Colour) {
    b.put("round_brick_1x1", trunk, [x, y, z]);
    b.put("round_plate_4x4", leaf, [x - 15, y + B, z - 15]);
    b.put("round_plate_4x4", leaf, [x - 15, y + B + P, z - 15]);
    b.put("round_brick_2x2", leaf, [x - 5, y + B + 2 * P, z - 5]);
    b.put("cone_1x1", leaf, [x, y + 2 * B + 2 * P, z]);
}

fn meadow(b: &mut Build) {
    b.flat("plate", (6, 6), GREEN, [0, 0, 0]);
}

/// A house three studs wide and two deep, its corner there.
fn house(b: &mut Build, [x, y, z]: [i32; 3], [wall, roof]: [Colour; 2]) {
    b.flat("brick", (3, 2), wall, [x, y, z]);
    b.flat("brick", (3, 2), wall, [x, y + B, z]);
    for k in 0..3 {
        b.put("slope_ridge_1x2", roof, [x + k * S, y + 2 * B, z]);
    }
}

/// A screen on a foot, its front of bricks in the colours `of` says for
/// each (across, up from the bottom).
fn screen(b: &mut Build, of: impl Fn(i32, i32) -> Colour) {
    b.flat("plate", (4, 2), DARK_GREY, [S, 0, 2 * S]);
    for row in 0..3 {
        let y = P + row * B;
        b.flat("brick", (6, 1), DARK_GREY, [0, y, 2 * S]);
        for x in 0..6 {
            b.flat("brick", (1, 1), of(x, row), [x * S, y, 3 * S]);
        }
    }
    b.flat("tile", (6, 1), DARK_GREY, [0, P + 3 * B, 2 * S]);
    b.flat("tile", (6, 1), DARK_GREY, [0, P + 3 * B, 3 * S]);
}

fn mouse(b: &mut Build) {
    b.flat("plate", (4, 6), DARK_TAN, [S, 0, 0]);
    b.flat("brick", (2, 3), WHITE, [2 * S, P, 2 * S]);
    b.put("slope_curved_1x2", LIGHT_GREY, [2 * S, P + B, 3 * S]);
    b.put("slope_curved_1x2", LIGHT_GREY, [3 * S, P + B, 3 * S]);
    b.flat("plate", (2, 1), WHITE, [2 * S, P + B, 2 * S]);
}

/// `of` as it's built when it's `set` so.
pub fn build(of: Of, set: u16) -> Build {
    let mut b = Build::default();
    let b = &mut b;
    match of {
        Of::Chapter(k) => {
            let colour = [RED, BLUE, GREEN][k as usize % 3];
            b.flat("brick", (4, 2), colour, [S, 16, 2 * S]);
        }
        Of::Hdr => lamp(b, if set > 0 { FLAME } else { LAMP_OFF }),
        Of::Item(item) => self::item(b, item, set),
    }
    std::mem::take(b)
}

fn lamp(b: &mut Build, colour: Colour) {
    b.put("round_plate_2x2", DARK_GREY, [2 * S, 0, 2 * S]);
    b.put("round_brick_1x1", DARK_GREY, [2 * S + 5, P, 2 * S + 5]);
    b.put("round_brick_2x2", colour, [2 * S, P + B, 2 * S]);
    b.put("dome_2x2", colour, [2 * S, P + 2 * B, 2 * S]);
}

fn item(b: &mut Build, item: Item, set: u16) {
    let on = set > 0;
    match item {
        Item::Volume => {
            for k in 0..3 {
                b.flat("brick", (3, 2), DARK_GREY, [S, k * B, S]);
            }
            b.flat("tile", (3, 2), DARK_GREY, [S, 3 * B, S]);
            b.facing("round_plate_2x2", BLACK, [S + 5, 2, 3 * S]);
            b.facing("round_plate_1x1", ORANGE, [S + 10, 7, 3 * S + P]);
            b.facing("round_plate_1x1", LIGHT_GREY, [S + 10, 24, 3 * S]);
        }
        Item::Weather => {
            meadow(b);
            fir(b, [15, P, 15], GREEN, REDDISH_BROWN);
            for (x, z, y) in [(40, 20, 16), (50, 40, 10), (35, 45, 22)] {
                b.put("round_plate_1x1", MEDIUM_BLUE, [x, y, z]);
            }
        }
        Item::Mouse | Item::InvertY => mouse(b),
        Item::Goals => {
            let gold = if on { GOLD } else { LIGHT_GREY };
            b.put("plate_2x2", BLACK, [S, 0, 2 * S]);
            b.put("round_plate_1x1", gold, [S + 5, P, 2 * S + 5]);
            b.put("round_brick_1x1", gold, [S + 5, 2 * P, 2 * S + 5]);
            b.put("round_brick_2x2", gold, [S, 2 * P + B, 2 * S]);
            b.put("round_plate_2x2", gold, [S, 2 * P + 2 * B, 2 * S]);
            if set > 1 {
                for (k, colour) in [RED, YELLOW, GREEN].into_iter().enumerate() {
                    b.flat("brick", (1, 1), colour, [4 * S, k as i32 * B, 3 * S]);
                }
            }
        }
        Item::Fov => {
            b.flat("plate", (2, 3), DARK_GREY, [2 * S, 0, 2 * S]);
            b.flat("brick", (2, 3), BLACK, [2 * S, P, 2 * S]);
            b.flat("tile", (2, 2), DARK_GREY, [2 * S, P + B, 2 * S]);
            b.facing("round_plate_1x1", MEDIUM_BLUE, [2 * S + 5, P + 1, 5 * S]);
        }
        Item::Tape => screen(b, |x, y| {
            // (Any numbers that look like none in particular.)
            let n = (x * 7 + y * 13 + x * y * 5) % 11;
            match n * 5 < set as i32 * 11 {
                true => [WHITE, BLACK, LIGHT_GREY, DARK_GREY][(n % 4) as usize],
                false => YELLOW,
            }
        }),
        Item::Bright => lamp(b, [DARK_TAN, YELLOW, YELLOW, WHITE][set.min(3) as usize]),
        Item::Fullscreen => screen(b, |x, y| match on || (y == 1 && (2..4).contains(&x)) {
            true => MEDIUM_BLUE,
            false => BLACK,
        }),
        Item::Updates => {
            b.flat("plate", (4, 4), TAN, [S, 0, S]);
            b.flat("brick", (4, 1), TAN, [S, P, S]);
            b.flat("brick", (1, 3), TAN, [S, P, 2 * S]);
            b.flat("plate", (3, 1), TAN, [2 * S, P, 4 * S]);
            b.flat("plate", (1, 2), TAN, [4 * S, P, 2 * S]);
            let (colour, y) = if on { (LIME, 24) } else { (LIGHT_GREY, 4) };
            b.flat("brick", (2, 2), colour, [2 * S, y, 2 * S]);
        }
        _ => graphics(b, item, set),
    }
}

fn graphics(b: &mut Build, item: Item, set: u16) {
    let on = set > 0;
    match item {
        Item::Preset => {
            meadow(b);
            fir(b, [15, P, 15], GREEN, REDDISH_BROWN);
            if on {
                house(b, [30, P, 40], [RED, DARK_GREY]);
            }
            if set > 1 {
                b.flat("tile", (3, 2), MEDIUM_BLUE, [30, P, 10]);
                b.put("flower_tall", YELLOW, [0, P, 50]);
                b.put("flower_tall", RED, [10, P, 40]);
            }
        }
        Item::Lines => {
            b.flat("plate", (6, 6), DARK_GREY, [0, 0, 0]);
            // A heart in a mosaic, of bigger or smaller tiles.
            const FINE: [&str; 6] = [".#..#.", "######", "######", ".####.", "..##..", "......"];
            const ROUGH: [&str; 3] = ["##", "##", ".."];
            let rough = set < 3;
            let side = if rough { 2 } else { 1 };
            let n = 6 / side;
            for (x, z) in (0..n).flat_map(|z| (0..n).map(move |x| (x, z))) {
                let lit = match rough {
                    true => ROUGH[z as usize].as_bytes().get(x as usize) == Some(&b'#'),
                    false => FINE[z as usize].as_bytes()[x as usize] == b'#',
                };
                let colour = if lit { RED } else { WHITE };
                b.flat(
                    "tile",
                    (side, side),
                    colour,
                    [x * side * S, P, z * side * S],
                );
            }
        }
        Item::Distance => {
            for row in 0..3 {
                let (z, near) = ((2 - row) * 2 * S, row <= set as i32);
                match near {
                    true => b.flat("plate", (6, 2), GREEN, [0, 0, z]),
                    false => b.flat("tile", (6, 2), SAND_GREEN, [0, 0, z]),
                }
                let x = [40, 5, 30][row as usize];
                if near {
                    b.put("round_brick_1x1", REDDISH_BROWN, [x + 5, P, z + 5]);
                    b.put("round_brick_2x2", GREEN, [x, P + B, z]);
                    b.put("cone_1x1", GREEN, [x + 5, P + 2 * B, z + 5]);
                } else {
                    b.flat("brick", (1, 1), SAND_GREEN, [x + 5, P, z + 5]);
                }
            }
        }
        Item::Clouds => {
            meadow(b);
            b.put("flower_tall", RED, [50, P, 45]);
            if on {
                b.flat("plate", (4, 2), WHITE, [0, 28, 20]);
            }
            if set > 1 {
                b.flat("plate", (2, 2), WHITE, [20, 32, 20]);
                b.put("round_plate_2x2", WHITE, [35, 24, 25]);
            }
            if set > 2 {
                b.put("round_brick_2x2", WHITE, [40, 28, 20]);
                b.put("round_plate_2x2", WHITE, [0, 32, 30]);
                b.put("dome_2x2", WHITE, [20, 36, 20]);
            }
        }
        Item::Shadows => {
            b.flat("plate", (6, 6), SAND, [0, 0, 0]);
            for k in 0..3 {
                b.put("round_brick_1x1", RED, [S, P + k * B, 3 * S]);
            }
            match set {
                0 => {}
                1 => b.flat("tile", (2, 2), DARK_TAN, [2 * S, P, 2 * S]),
                _ => b.flat("tile", (4, 1), DARK_GREY, [2 * S, P, 3 * S]),
            }
        }
        Item::Smooth => {
            b.flat("plate", (4, 6), LIGHT_GREY, [S, 0, 0]);
            for (k, x) in [S, 3 * S].into_iter().enumerate() {
                let colour = [YELLOW, ORANGE][k];
                b.flat("brick", (2, 2), colour, [x, P, 0]);
                b.flat("brick", (2, 1), colour, [x, P, 2 * S]);
                if on {
                    b.put("slope_33_2x3", colour, [x, P, 3 * S]);
                    b.put("slope_33_2x3", colour, [x, P + B, 0]);
                } else {
                    for (k, deep) in [3, 2, 1].into_iter().enumerate() {
                        let y = P + k as i32 * P;
                        b.flat("plate", (2, deep), colour, [x, y, 3 * S]);
                        b.flat("plate", (2, deep), colour, [x, y + B, 0]);
                    }
                }
            }
        }
        Item::Corners => {
            b.flat("plate", (6, 6), WHITE, [0, 0, 0]);
            let dark = if on { LIGHT_GREY } else { WHITE };
            for k in 0..3 {
                let y = P + k * B;
                b.flat("brick", (6, 1), WHITE, [0, y, 0]);
                b.flat("brick", (1, 1), dark, [0, y, S]);
                b.flat("brick", (1, 4), WHITE, [0, y, 2 * S]);
            }
            b.flat("tile", (4, 1), dark, [S, P, S]);
            b.flat("tile", (1, 4), dark, [S, P, 2 * S]);
            b.flat("tile", (4, 4), WHITE, [2 * S, P, 2 * S]);
        }
        Item::Detail => {
            b.flat(
                "plate",
                (6, 6),
                if on { GREEN } else { SAND_GREEN },
                [0, 0, 0],
            );
            for (k, x) in [0, 2, 4].into_iter().enumerate() {
                for row in 0..2 {
                    let (name, colour) = match on {
                        true => ("brick_masonry_1x2", [RED, DARK_RED][(k + row) % 2]),
                        false => ("brick_1x2", RED),
                    };
                    let turn = brickstead_common::orientation::Orientation::yaw(
                        (name == "brick_1x2") as u8,
                    );
                    let at = [x * S, P + row as i32 * B, S];
                    b.turned(name, colour, at, turn);
                }
            }
            if on {
                b.put("flower_tall", YELLOW, [S, P, 4 * S]);
                b.put("grass_short", LIME, [3 * S, P, 3 * S]);
                b.put("flower_tall", WHITE, [4 * S, P, 4 * S]);
                b.put("tile_grille_1x2", LIGHT_GREY, [5 * S, P, 3 * S]);
            }
        }
        Item::FarBlur => {
            meadow(b);
            house(b, [30, P, 40], [RED, DARK_GREY]);
            let (leaf, trunk) = match on {
                true => (SAND_GREEN, LIGHT_GREY),
                false => (GREEN, REDDISH_BROWN),
            };
            fir(b, [15, P, 15], leaf, trunk);
        }
        Item::Vsync => {
            b.flat("plate", (6, 2), DARK_GREY, [0, 0, 2 * S]);
            // Off, what's over the lowest row is further on already.
            for row in 0..3 {
                let y = P + row * B;
                let shift = if on || row == 0 { 0 } else { S };
                for (k, colour) in [RED, WHITE, BLUE].into_iter().enumerate() {
                    let x = k as i32 * 2 * S + shift;
                    let wide = ((6 * S - x) / S).min(2);
                    b.flat("brick", (wide, 2), colour, [x, y, 2 * S]);
                }
                if shift > 0 {
                    b.flat("brick", (1, 2), BLUE, [0, y, 2 * S]);
                }
            }
        }
        // As many of a ball that bounces as there are pictures.
        Item::Fps => {
            b.flat("plate", (6, 2), DARK_GREY, [0, 0, 2 * S]);
            let n = set.min(4) as i32 + 2;
            for k in 0..n {
                let along = k as f32 / (n - 1) as f32;
                let up = 4.0 * along * (1.0 - along) * 26.0;
                let at = [(along * 50.0) as i32, P + up as i32, 2 * S + 5];
                b.put("round_plate_1x1", [ORANGE, YELLOW][k as usize % 2], at);
            }
        }
        _ => {}
    }
}

/// What's printed by the picture of `of`, as it's `set`, under its bricks:
/// it's in `r`, and they're about `mid`.
pub(super) fn marks(print: &mut Print, (of, set): (Of, u16), o: &Options, (r, mid): (Rect, Vec2)) {
    let px = print.px;
    let at = |x: f32, y: f32| mid + Vec2::new(x, y) * px;
    match of {
        Of::Item(Item::Volume | Item::Weather) => {
            for k in 0..set {
                let (x, tall) = (16.0 + 4.0 * k as f32, 5.0 + 4.0 * k as f32);
                print.arc(at(x, -2.0), tall);
            }
            if set == 0 {
                print.cross(at(22.0, -2.0), 4.0);
            }
        }
        Of::Item(Item::Mouse) => {
            let long = 6.0 + 7.0 * set as f32;
            print.arrow(at(5.0, 21.0), Vec2::X, long);
            print.arrow(at(-5.0, 21.0), Vec2::NEG_X, long);
        }
        Of::Item(Item::InvertY) => {
            // The hand's way, and the eye's.
            let eye = if set > 0 { Vec2::Y } else { Vec2::NEG_Y };
            print.arrow(at(-26.0, 7.0), Vec2::NEG_Y, 14.0);
            print.arrow(at(26.0, 0.0) - eye * 7.0 * px, eye, 14.0);
        }
        Of::Item(Item::Fov) => {
            let wide = (o.fov as f32 / 2.0).to_radians().tan();
            print.cone(at(0.0, 14.0), wide, 10.0);
        }
        Of::Item(Item::Bright) => print.rays(at(0.0, -7.0), set + 1),
        Of::Hdr if set > 0 => print.rays(at(0.0, -7.0), 4),
        Of::Item(Item::Updates) if set > 0 => print.arrow(at(19.0, -18.0), Vec2::Y, 14.0),
        Of::Item(Item::Fps) if o.fps > 0 => print.count(r, &format!("{}x", o.fps)),
        Of::Item(Item::Lines) if o.graphics.lines > 0 => {
            print.count(r, &format!("{}x", o.graphics.lines));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use brickstead_common::world::World;

    use super::*;
    use crate::plans::shapes;
    use crate::ui::options::{GRAPHICS, ITEMS};

    /// None of their pieces is in another, and they stay in their room.
    #[test]
    fn pictures_could_be_built() {
        let items = ITEMS.iter().chain(GRAPHICS).map(|&i| Of::Item(i));
        for of in items.chain([Of::Hdr, Of::Chapter(0), Of::Chapter(2)]) {
            for set in (0..7).chain([u16::MAX]) {
                let built = build(of, set);
                let mut world = World::new();
                assert!(!built.bricks().is_empty());
                for b in built.bricks() {
                    let shape = shapes().get(b.kind.shape).unwrap();
                    let end = b.pos + shape.placed_bounds(b.orient).size().as_i64vec3();
                    let room = end.as_vec3().cmple(glam::Vec3::new(60.0, 52.0, 60.0));
                    assert!(
                        room.all() && b.pos.min_element() >= 0,
                        "{of:?} {set}: {end}"
                    );
                    let placed = world.place(shapes(), *b);
                    assert!(placed.is_ok(), "{of:?} {set}: {} at {}", shape.name, b.pos);
                }
            }
        }
    }

    #[test]
    fn what_is_set_shows() {
        let all = ITEMS.iter().chain(GRAPHICS);
        // (The one is printed beside it, as sound and light are.)
        let printed = [
            Item::Volume,
            Item::Weather,
            Item::Mouse,
            Item::InvertY,
            Item::Fov,
        ];
        for &item in all.filter(|i| !printed.contains(i)) {
            let mut o = Options::default();
            let mut seen = Vec::new();
            for end in [0, 9] {
                match Options::choices(item) {
                    Some(all) => o.choose(item, end.min(all.len() - 1)),
                    None => o.slide(item, end as f32),
                }
                let of = Of::Item(item);
                let bricks = build(of, set(of, &o, false)).bricks().to_vec();
                seen.push(bricks);
            }
            assert!(seen[0] != seen[1], "{item:?}");
        }
    }
}
