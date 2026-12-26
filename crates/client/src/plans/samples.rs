//! Plans to look at the library with, for pictures and measuring.

use brickstead_common::colour::*;
use brickstead_common::craft::ready::piece;
use brickstead_common::orientation::Orientation;
use brickstead_common::plan::{MAX_BRICKS, Plan};
use brickstead_common::shape::Colour;
use brickstead_common::world::Brick;
use glam::I64Vec3;

use super::shapes;

/// Walls of bricks round a yard `w` by `d` bricks (of 2x2 studs), `h` high,
/// with a floor, glass in them if they're a house's, and battlements if not.
fn walls(at: I64Vec3, (w, d, h): (i64, i64, i64), wall: Colour, house: bool) -> Vec<Brick> {
    let up = Orientation::IDENTITY;
    let put = |name: &str, colour, x: i64, y: i64, z: i64| {
        piece(
            shapes(),
            name,
            colour,
            up,
            at + I64Vec3::new(x * 20, y, z * 20),
        )
    };
    let mut out = Vec::new();
    let floor = |y, colour, out: &mut Vec<Brick>| {
        for x in (0..w).step_by(2) {
            for z in (0..d).step_by(2) {
                out.push(put("plate_4x4", colour, x, y, z));
            }
        }
    };
    floor(0, DARK_GREY, &mut out);
    let tops = if house { h } else { h + 1 };
    for y in 0..tops {
        for x in 0..w {
            for z in 0..d {
                let round = x == 0 || z == 0 || x == w - 1 || z == d - 1;
                let gap = !house && y == h && (x + z) % 2 == 1;
                let door = z == d - 1 && x == w / 2 && y < 2;
                if !round || gap || door {
                    continue;
                }
                let pane = house && (1..h - 1).contains(&y) && (x + z) % 3 == 1;
                let colour = match (pane, y % 4) {
                    (true, _) => BLUE_GLASS,
                    (false, 3) if !house => DARK_GREY,
                    _ => wall,
                };
                // Every other course ties its bricks together, along x and
                // along z by turns, each time one brick further on.
                let (along, end, turn) = match y % 4 {
                    1 if x == 0 || x == w - 1 => (z, d, Orientation::IDENTITY),
                    3 if z == 0 || z == d - 1 => (x, w, Orientation::yaw(1)),
                    _ => (0, 0, Orientation::IDENTITY),
                };
                let at = at + I64Vec3::new(x * 20, 4 + 12 * y, z * 20);
                let along = along - y / 4 % 2;
                match along % 2 {
                    _ if y >= h || end == 0 || along < 0 => {
                        out.push(piece(shapes(), "brick_2x2", colour, up, at));
                    }
                    0 if along + y / 4 % 2 + 1 < end => {
                        out.push(piece(shapes(), "brick_2x4", colour, turn, at));
                    }
                    0 => out.push(piece(shapes(), "brick_2x2", colour, up, at)),
                    _ => {}
                }
            }
        }
    }
    if house {
        for k in 0..w.min(d) / 4 + 1 {
            let (w, d) = (w - 2 * k, d - 2 * k);
            for (x, z) in (0..w)
                .step_by(2)
                .flat_map(|x| (0..d).step_by(2).map(move |z| (x, z)))
            {
                out.push(put("plate_4x4", DARK_RED, x + k, 4 + 12 * h + 4 * k, z + k));
            }
        }
    }
    out
}

/// A house, a keep, and as big a castle as a plan can be.
pub fn samples() -> Vec<Plan> {
    let plan = |name: &str, bricks: &[Brick]| Plan::of(shapes(), name, false, bricks, &[]);
    let house = walls(I64Vec3::ZERO, (8, 6, 5), CREAM, true);
    let keep = walls(I64Vec3::ZERO, (6, 6, 14), LIGHT_GREY, false);
    let mut castle = Vec::new();
    for (x, z) in [(0, 0), (52, 0), (0, 52), (52, 52)] {
        let at = I64Vec3::new(x * 20, 0, z * 20);
        castle.extend(walls(at, (12, 12, 40), LIGHT_GREY, false));
    }
    let long = [
        ((12, 2), (40, 8)),
        ((12, 54), (40, 8)),
        ((2, 12), (8, 40)),
        ((54, 12), (8, 40)),
    ];
    for ((x, z), (w, d)) in long {
        let at = I64Vec3::new(x * 20, 0, z * 20);
        castle.extend(walls(at, (w, d, 26), SANDSTONE, false));
    }
    castle.extend(walls(
        I64Vec3::new(480, 0, 480),
        (16, 16, 44),
        LIGHT_GREY,
        false,
    ));
    castle.truncate(MAX_BRICKS);
    vec![
        plan("Lake house", &house),
        plan("Keep", &keep),
        plan("Castle", &castle),
    ]
}

/// Not a test: writes them to `$BRICKSTEAD_PLANS`.
#[test]
#[ignore]
fn plans_to_look_at() {
    assert!(std::env::var_os("BRICKSTEAD_PLANS").is_some());
    for plan in samples() {
        println!("{}: {} pieces", plan.name, plan.bricks.len());
        let kept = super::store::keep(super::store::slug(&plan.name), plan.write(shapes()), None);
        while !kept.is_over() {
            if let Some(done) = kept.take() {
                done.unwrap();
            }
        }
    }
}

/// How long the ghost of a big plan takes to make, on the thread that does.
#[test]
#[ignore]
fn how_long_a_big_ghost_takes() {
    use brickstead_common::plan::Pose;
    let plan = samples().pop().unwrap();
    let from = std::time::Instant::now();
    let posed = plan.posed(shapes(), Pose::default());
    let turned = from.elapsed();
    let model = super::model::Model::of(shapes(), &posed.bricks, &[], posed.size);
    let (n, parts) = (plan.bricks.len(), model.parts.len());
    println!(
        "{n} pieces: turned in {turned:?}, meshed in {:?}, {parts} parts",
        from.elapsed() - turned
    );
}
