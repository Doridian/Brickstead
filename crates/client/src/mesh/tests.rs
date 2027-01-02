use std::collections::HashMap;

use brickstead_common::orientation::Orientation;
use brickstead_common::section::BrickFlags;
use brickstead_common::shape::{BrickKind, Colour};
use brickstead_common::world::Brick;
use glam::I64Vec3;

use super::*;

fn place(world: &mut World, reg: &ShapeRegistry, name: &str, pos: [i64; 3], yaw: u8) {
    world
        .place(
            reg,
            Brick {
                kind: BrickKind {
                    shape: reg.by_name(name).unwrap(),
                    colour: Colour(0),
                },
                pos: I64Vec3::from_array(pos),
                orient: Orientation::yaw(yaw),
                flags: BrickFlags::default(),
                state: 0,
            },
        )
        .unwrap();
}

#[test]
fn water_reaches_into_the_bounds_of_odd_shapes() {
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    // Seaweed with water on every side of its bounds.
    place(&mut world, &reg, "seaweed", [100, 0, 100], 0);
    let size = reg
        .get(reg.by_name("seaweed").unwrap())
        .unwrap()
        .placed_bounds(Orientation::yaw(0))
        .size();
    let water = |world: &mut World, pos: I64Vec3| {
        world.flood(brickstead_common::lattice::WorldBox {
            min: pos,
            max: pos + I64Vec3::new(10, 4, 10),
        });
    };
    for y in (0..size.y as i64).step_by(4) {
        for z in (90..110 + size.z as i64).step_by(10) {
            for x in (90..110 + size.x as i64).step_by(10) {
                let inside = (100..100 + size.x as i64).contains(&x)
                    && (100..100 + size.z as i64).contains(&z);
                if !inside {
                    water(&mut world, I64Vec3::new(x, y, z));
                }
            }
        }
    }
    let m = mesh_section(&reg, &world, SectionPos::default());
    let water_faces = &m.quads[(m.quads.len() as u32 - m.clear_quads) as usize..];
    let inward = water_faces.iter().filter(|q| {
        let p = [q.pos & 1023, q.pos >> 10 & 1023, q.pos >> 20 & 1023];
        let (x, z) = (p[0] as i64, p[2] as i64);
        q.face() != 2
            && q.face() != 3
            && (100..=100 + size.x as i64).contains(&x)
            && (100..=100 + size.z as i64).contains(&z)
    });
    assert_eq!(inward.count(), 0, "water shows a wall around the seaweed");
}

/// Total visible area per face direction.
fn areas(quads: &[Quad]) -> [i64; 6] {
    let mut a = [0; 6];
    for q in quads {
        a[q.face() as usize] += q.area();
    }
    a
}

/// How far over its place a sheet's corners are (`Quad::slope`).
fn rises(q: &Quad) -> [i32; 4] {
    let top = q.colour >> 16;
    [
        q.size & 255,
        q.size >> 8 & 255,
        q.size >> 16 & 15 | (top & 15) << 4,
        top >> 4 & 255,
    ]
    .map(|r| r as i32 - 128)
}

#[test]
fn lone_brick_has_six_faces() {
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    place(&mut world, &reg, "brick_2x4", [0, 0, 0], 0);
    let m = mesh_section(&reg, &world, SectionPos::default());
    assert_eq!(m.studs.len(), 8);
    let q = m.quads;
    assert_eq!(q.len(), 6);
    assert!(q.iter().all(|q| q.size >> 23 == 0b1111));
    // 20 × 12 × 40 units.
    assert_eq!(areas(&q), [480, 480, 800, 800, 240, 240]);
}

#[test]
fn stacked_bricks_hide_the_shared_face() {
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    place(&mut world, &reg, "brick_2x4", [0, 0, 0], 0);
    // A 2x2 on top of the first half: covers 20 × 20 of the 20 × 40 top.
    place(&mut world, &reg, "brick_2x2", [0, 12, 0], 0);
    let m = mesh_section(&reg, &world, SectionPos::default());
    // 4 studs on the 2x2, 4 left uncovered on the 2x4.
    assert_eq!(m.studs.len(), 8);
    assert!(
        m.studs
            .iter()
            .filter(|s| s.pos >> 10 & 1023 == 12)
            .all(|s| s.pos >> 20 & 1023 >= 20)
    );
    let q = m.quads;
    let a = areas(&q);
    assert_eq!(
        a[2],
        800 - 400 + 400,
        "+Y: rest of the 2x4 plus the 2x2 top"
    );
    assert_eq!(a[3], 800, "-Y: only the 2x4 underside");
    // The uncovered part of the 2x4 top is one quad with a cut edge.
    let partial: Vec<_> = q
        .iter()
        .filter(|q| q.face() == 2 && q.size >> 23 != 0b1111)
        .collect();
    assert_eq!(partial.len(), 1);
    assert_eq!(partial[0].area(), 400);
}

#[test]
fn neighbours_hide_faces_across_section_borders() {
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    // Section (0,0,0) brick touching x = 640 from below; neighbour's
    // brick starts at x = 640.
    place(&mut world, &reg, "brick_2x2", [620, 0, 0], 0);
    place(&mut world, &reg, "brick_2x2", [640, 0, 0], 0);
    let own = mesh_section(&reg, &world, SectionPos::default()).quads;
    assert_eq!(areas(&own)[0], 0, "+X face is hidden by the neighbour");
    let theirs = mesh_section(&reg, &world, SectionPos(glam::IVec3::X)).quads;
    assert_eq!(areas(&theirs)[1], 0, "-X face is hidden by us");
}

#[test]
fn solid_block_only_shows_its_hull() {
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    // 4 × 4 × 2 bricks, alternating orientation per course.
    for y in 0..2 {
        for i in 0..4 {
            for j in 0..2 {
                let (pos, yaw) = if y % 2 == 0 {
                    ([i * 20, y * 12, j * 40], 0)
                } else {
                    ([j * 40, y * 12, i * 20], 1)
                };
                place(&mut world, &reg, "brick_2x4", pos, yaw);
            }
        }
    }
    let m = mesh_section(&reg, &world, SectionPos::default());
    // Only the top course's studs show: 4 × 2 bricks × 8 studs.
    assert_eq!(m.studs.len(), 64);
    let q = m.quads;
    // 80 × 24 × 80 block.
    assert_eq!(areas(&q), [1920, 1920, 6400, 6400, 1920, 1920]);
}

#[test]
fn water_shows_what_is_under_it_and_is_one_liquid() {
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    let mut put = |name: &str, pos: [i64; 3], colour: Colour| {
        world
            .place(
                &reg,
                Brick {
                    kind: BrickKind {
                        shape: reg.by_name(name).unwrap(),
                        colour,
                    },
                    pos: I64Vec3::from_array(pos),
                    orient: Orientation::IDENTITY,
                    flags: BrickFlags::default(),
                    state: 0,
                },
            )
            .unwrap();
    };
    let water = brickstead_common::colour::WATER;
    // (Inside one cell of the swell's grid, which cuts the surface.)
    put("brick_2x2", [80, 100, 80], Colour(0));
    let _ = water;
    world.flood(brickstead_common::lattice::WorldBox {
        min: I64Vec3::new(80, 112, 80),
        max: I64Vec3::new(120, 116, 100),
    });
    let m = mesh_section(&reg, &world, SectionPos(Default::default()));
    let (opaque, clear) = m.quads.split_at(m.quads.len() - m.clear_quads as usize);
    // The brick's top still shows, through the water.
    assert!(opaque.iter().any(|q| q.face() == 2));
    // The water's bottom on the brick is hidden, and so are the two
    // plates' touching sides; the second plate's bottom is open.
    let faces = |f: u8| clear.iter().filter(|q| q.face() == f).count();
    assert_eq!(faces(3), 1);
    assert_eq!(faces(0), 1);
    assert_eq!(faces(1), 1);
    assert!(clear.iter().all(|q| q.colour_index() == water.0));
    // A liquid: no studs, and the two plates' tops are one quad.
    assert_eq!(m.clear_studs, 0);
    assert_eq!(faces(2), 1);
}

/// Water stepping down is one sheet: the studs' corners meet, with no
/// walls between them, over small gaps too; but not down a long drop.
#[test]
fn water_running_down_is_smooth() {
    let reg = ShapeRegistry::builtin();
    let steps = |drop: i64, deep: i64| {
        let mut world = World::new();
        for k in 0..6 {
            let top = 1500 - k * drop;
            world.flood(brickstead_common::lattice::WorldBox {
                min: I64Vec3::new(100 + 10 * k, top - deep, 100),
                max: I64Vec3::new(110 + 10 * k, top, 140),
            });
        }
        let pos = SectionPos::containing(I64Vec3::new(100, 1400, 100));
        mesh_section(&reg, &world, pos).quads
    };
    for (drop, deep) in [(30, 40), (30, 20)] {
        let quads = steps(drop, deep);
        let sheet: Vec<&Quad> = quads
            .iter()
            .filter(|q| q.face() == 2 && q.size >> 27 & 1 == 1)
            .collect();
        assert_eq!(sheet.len(), 6 * 4, "every stud");
        let mut heights = HashMap::new();
        for q in &sheet {
            let at = |s: u32| (q.pos >> s & 1023) as i32;
            let top = q.colour >> 16;
            let rise = [
                q.size & 255,
                q.size >> 8 & 255,
                q.size >> 16 & 15 | (top & 15) << 4,
                top >> 4 & 255,
            ];
            for (r, (u, v)) in rise.into_iter().zip([(0, 0), (10, 0), (10, 10), (0, 10)]) {
                let y = at(10) + r as i32 - 128;
                let old = heights.insert((at(0) + v, at(20) + u), y);
                assert!(old.is_none_or(|o| o == y), "corners meet");
            }
        }
        // Down all the way, and nothing standing between the steps.
        for k in 0..6 {
            assert!(heights[&(100 + 10 * k, 120)] >= heights[&(110 + 10 * k, 120)]);
        }
        let mut faces = quads.iter().filter(|q| q.pos & 1023 < 160).map(Quad::face);
        assert!(!faces.any(|f| f == 0));
    }
    assert!(steps(200, 220).iter().all(|q| q.size >> 27 & 1 == 0));
}

/// Falling, what runs is cells part full with air between them
/// (`flow.rs`): that's drawn as one fall, on past the section's edge too, and
/// however little is in them.
#[test]
fn a_thin_fall_is_drawn_in_one_piece() {
    use brickstead_common::water::{CELL, Q};
    let reg = ShapeRegistry::builtin();
    for held in [5, 15, 31] {
        let mut world = World::new();
        // Over the edge between two sections, at 1280.
        for cell in 300..340 {
            let lo = cell * CELL;
            world.set_water(12, 12, lo, lo + CELL, &[(lo, lo + held, false)]);
        }
        let mut walls = 0;
        for y in [1200, 1300] {
            let pos = SectionPos::containing(I64Vec3::new(100, y, 100));
            let quads = mesh_section(&reg, &world, pos).quads;
            let of = |face| quads.iter().filter(|q| q.face() == face).count();
            // Its top is in the upper one; its foot, which has one too, in the
            // lower one.
            assert_eq!((of(2), of(3)), if y > 1280 { (1, 0) } else { (1, 1) });
            walls += of(0);
        }
        assert_eq!(walls, 2, "one a section with {held} of {CELL}, {Q} a unit");
    }
}

/// Where water's surface slants along the side of a stream, the wall under it
/// ends there, rather than standing out over it.
#[test]
fn walls_of_water_slant_with_its_top() {
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    for k in 0..6 {
        world.flood(brickstead_common::lattice::WorldBox {
            min: I64Vec3::new(100 + 10 * k, 1470 - 10 * k, 100),
            max: I64Vec3::new(110 + 10 * k, 1500 - 10 * k, 140),
        });
    }
    let pos = SectionPos::containing(I64Vec3::new(100, 1400, 100));
    let quads = mesh_section(&reg, &world, pos).quads;
    // Those on its side at z = 140: how high either end is, by x.
    let side = |q: &&Quad| q.face() == 4 && q.size >> 27 & 1 == 1;
    let mut ends: Vec<[u32; 3]> = (quads.iter().filter(side))
        .map(|q| {
            let low = q.pos >> 10 & 1023;
            [
                q.pos & 1023,
                low + (q.size & 1023),
                low + (q.size >> 10 & 1023),
            ]
        })
        .collect();
    ends.sort_unstable();
    // (At the very ends it's only half as steep, but slants too.)
    assert_eq!(ends.len(), 6, "a wall a stud: {ends:?}");
    for w in ends.windows(2) {
        assert_eq!(w[0][2], w[1][1], "they meet: {ends:?}");
    }
    assert!(ends.iter().all(|e| e[1] > e[2]), "{ends:?}");
}

/// A trickle over a ledge comes straight down, and lies flat where it lands:
/// neither is drawn up or down to the other. However thin it runs on from
/// there it's seen, unless it has come to rest.
#[test]
fn a_fall_stands_on_its_pool() {
    use brickstead_common::water::{CELL, Q};
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    let mut film = |x: i64, cell: i64, held: i64| {
        let lo = cell * CELL;
        world.set_water(x, 12, lo, lo + CELL, &[(lo, lo + held, false)]);
    };
    // Along x: the ledge, the fall, and a floor it runs out over.
    (10..12).for_each(|x| film(x, 340, 5));
    (300..=340).for_each(|cell| film(12, cell, 3));
    (13..16).for_each(|x| film(x, 300, 2));
    film(16, 300, 1);
    let mut tops = Vec::new();
    for y in [1200, 1300] {
        let pos = SectionPos::containing(I64Vec3::new(100, y, 100));
        let base = pos.origin().y as i32;
        let quads = mesh_section(&reg, &world, pos).quads;
        // (The fall's own top says how white it is, and is level like the others.)
        let sheet = |q: &Quad| q.size >> 27 & 1 == 1;
        let level = quads
            .iter()
            .filter(|q| sheet(q))
            .all(|q| rises(q) == [0; 4]);
        assert!(level, "all level");
        let up = quads.iter().filter(|q| q.face() == 2);
        tops.extend(up.map(|q| {
            let wide = if sheet(q) { 10 } else { q.size >> 10 & 1023 };
            (base + (q.pos >> 10 & 1023) as i32, wide)
        }));
    }
    let one = CELL / Q;
    let (ledge, floor) = ((340 * one + 1) as i32, (300 * one + 1) as i32);
    let wide = |at: i32| (tops.iter().filter(|t| t.0 == at).map(|t| t.1)).sum::<u32>();
    assert_eq!((wide(ledge), wide(floor)), (30, 40), "{tops:?}");
}

/// Still water whose level isn't quite the same all over isn't a waterfall
/// anywhere: not where it's deep, over a ledge in it, or by a rock that
/// overhangs it. Running down it is.
#[test]
fn nearly_level_water_has_no_white_in_it() {
    let reg = ShapeRegistry::builtin();
    let pool = |by: i64| {
        let mut world = World::new();
        place(&mut world, &reg, "brick_2x2", [120, 1500, 120], 0);
        place(&mut world, &reg, "brick_2x2", [160, 1440, 160], 0);
        for (x, z) in (0..100).map(|k| (k % 10, k / 10)) {
            let top = 1500 - (x + z) % 2 * by;
            let deep = if x < 5 { 600 } else { 40 };
            let under = (6..8).contains(&x) && (6..8).contains(&z);
            let spans = match under {
                true => vec![(1452, top), (1400, 1440)],
                false => vec![(top - deep, top)],
            };
            for (lo, hi) in spans {
                world.flood(brickstead_common::lattice::WorldBox {
                    min: I64Vec3::new(100 + 10 * x, lo, 100 + 10 * z),
                    max: I64Vec3::new(110 + 10 * x, hi, 110 + 10 * z),
                });
            }
        }
        let pos = SectionPos::containing(I64Vec3::new(100, 1400, 100));
        let quads = mesh_section(&reg, &world, pos).quads;
        let sheet = quads
            .iter()
            .filter(|q| q.face() == 2 && q.size >> 27 & 1 == 1);
        (
            sheet.clone().count(),
            sheet.filter(|q| q.size >> 28 != 0).count(),
        )
    };
    let (sloped, white) = pool(1);
    assert!(sloped >= 40, "{sloped} studs run into each other");
    assert_eq!(white, 0);
    assert!(pool(30).1 > 80);
}

/// Water's top is cut along the swell's grid, and each quad's corners
/// carry how much of the swell the water there has: all of it where
/// it's deep all round, none at its edge.
#[test]
fn the_water_top_carries_the_swell() {
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    let water = brickstead_common::colour::WATER;
    // 160 × 160, as deep as it takes, up to the sea's level.
    let _ = water;
    let sea = brickstead_worldgen::SEA_LEVEL;
    let pos = SectionPos::containing(I64Vec3::new(0, sea - 1, 0));
    world.flood(brickstead_common::lattice::WorldBox {
        min: I64Vec3::new(0, sea - 600, 0),
        max: I64Vec3::new(160, sea, 160),
    });
    let m = mesh_section(&reg, &world, pos);
    let tops: Vec<&Quad> = m.quads.iter().filter(|q| q.face() == 2).collect();
    assert_eq!(tops.len(), 16, "one per 40 × 40 cell");
    // Each corner's share, by its (x, z).
    let mut shares = HashMap::new();
    for q in &tops {
        let (x, z) = ((q.pos & 1023) as i32, (q.pos >> 20 & 1023) as i32);
        let (du, dv) = ((q.size & 1023) as i32, (q.size >> 10 & 1023) as i32);
        // u is z, v is x.
        for (k, (u, v)) in [(0, 0), (du, 0), (du, dv), (0, dv)].into_iter().enumerate() {
            let share = (q.colour >> (16 + 3 * k)) & 7;
            let old = shares.insert((x + v, z + u), share);
            assert!(old.is_none_or(|o| o == share), "corners agree");
        }
    }
    assert_eq!(shares[&(80, 80)], 7, "deep all round");
    // Its edges round off where it drops away (the open sides, at 160),
    // not where it runs on into the next section (at 0).
    let edges = |x: u32, z: u32| {
        tops.iter()
            .find(|q| q.pos & 1023 == x && q.pos >> 20 & 1023 == z)
            .unwrap()
            .size
            >> 23
            & 15
    };
    assert_eq!(edges(0, 0), 0);
    assert_eq!(edges(120, 120), 2 | 8);
    assert_eq!(edges(0, 120), 2);
    assert_eq!(shares[&(40, 120)], 7);
    assert_eq!(shares[&(0, 80)], 0, "at the edge");
    assert_eq!(shares[&(160, 160)], 0);
}

#[test]
fn a_bricks_own_bottom_is_marked_however_it_is_turned() {
    let reg = ShapeRegistry::builtin();
    for index in 0..24 {
        let orient = Orientation::new(index).unwrap();
        let mut world = World::new();
        let brick = Brick {
            kind: BrickKind {
                shape: reg.by_name("brick_2x4").unwrap(),
                colour: Colour(0),
            },
            pos: I64Vec3::new(200, 200, 200),
            orient,
            flags: BrickFlags::default(),
            state: 0,
        };
        world.place(&reg, brick).unwrap();
        let m = mesh_section(&reg, &world, SectionPos::default());
        let under: Vec<&Quad> = m.quads.iter().filter(|q| q.colour >> 16 & 1 != 0).collect();
        let bottom = face_of(orient.apply_dir(Dir::NegY));
        assert!(
            under.iter().all(|q| q.face() == bottom),
            "orientation {index}: only its bottom face"
        );
        let area: u32 = under
            .iter()
            .map(|q| (q.size & 1023) * (q.size >> 10 & 1023))
            .sum();
        assert_eq!(area, 20 * 40, "orientation {index}: the whole 2x4 bottom");
        // A whole face from its own corner: the stud grid starts at 0;
        // the hollow is a brick's height less its top.
        assert!(under.iter().all(|q| q.colour >> 17 & 255 == 0));
        assert!(under.iter().all(|q| q.colour >> 25 == 11));
    }
}

#[test]
fn slopes_draw_their_faces_and_hide_what_is_behind_them() {
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    place(&mut world, &reg, "slope_2x2", [100, 100, 100], 0);
    let m = mesh_section(&reg, &world, SectionPos::default());
    assert!(m.quads.is_empty());
    assert_eq!(m.free.len(), 9);
    // The two studs on top show.
    assert_eq!(m.studs.len(), 2);
    // Every corner is inside the slope's box.
    for f in &m.free {
        for c in f.corners {
            let p = [c & 1023, c >> 10 & 1023, c >> 20 & 1023];
            assert!((100..=120).contains(&p[0]) && (100..=112).contains(&p[1]));
            assert!((100..=120).contains(&p[2]));
        }
    }
    // A brick against its back (-Z) loses the face there, all of it;
    // one against its front keeps the part above the lip.
    place(&mut world, &reg, "brick_2x2", [100, 100, 80], 0);
    place(&mut world, &reg, "brick_2x2", [100, 100, 120], 0);
    let m = mesh_section(&reg, &world, SectionPos::default());
    let a = areas(&m.quads);
    // +Z faces: the front brick's front only (the back brick's front is
    // hidden).
    assert_eq!(a[4], 20 * 12);
    // -Z faces: the back brick's back, and the front brick's back above
    // the lip.
    assert_eq!(a[5], 20 * 12 + 20 * 8);
}

/// Grass on the ground is listed after what's always drawn, held at its
/// foot and loose at its tips, and hides nothing under it; a flower's
/// stem is green whatever colour it blooms in.
#[test]
fn grass_is_apart_and_bends_from_its_foot() {
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    place(&mut world, &reg, "brick_1x1", [100, 100, 100], 0);
    let bare = mesh_section(&reg, &world, SectionPos(IVec3::ZERO));
    place(&mut world, &reg, "grass_tall", [100, 112, 100], 0);
    place(&mut world, &reg, "slope_2x2", [200, 100, 100], 0);
    let slope = reg.get(reg.by_name("slope_2x2").unwrap()).unwrap();
    let m = mesh_section(&reg, &world, SectionPos(IVec3::ZERO));
    assert_eq!(m.free.len(), m.grass_free as usize + slope.faces.len());
    assert_eq!(m.glass_free, 0);
    assert!(m.studs.len() > bare.studs.len());
    for q in &m.free[m.free.len() - m.grass_free as usize..] {
        assert_eq!(q.colour_edges >> 30, 3);
        for (k, p) in q.corners.iter().enumerate() {
            let y = (p >> 10 & 1023) as i32 - 112;
            let share = q.colour_edges >> (22 + 2 * k) & 3;
            assert_eq!(share == 0, y < 6, "{y}: {share}");
        }
    }
    let mut world = World::new();
    place(&mut world, &reg, "tulip", [100, 100, 100], 0);
    let m = mesh_section(&reg, &world, SectionPos(IVec3::ZERO));
    let green = brickstead_common::colour::GREEN.0;
    assert!(m.free.iter().any(|q| q.colour_edges as u16 == green));
    assert!(m.free.iter().any(|q| q.colour_edges as u16 != green));
}

/// Bark is grained up the trunk, lying down too; planks along
/// themselves.
#[test]
fn grain_runs_along_the_piece() {
    use brickstead_common::colour::{BARK, PLANKS, RED};
    let reg = ShapeRegistry::builtin();
    let at = |name: &str, c, o| {
        let s = reg.get(reg.by_name(name).unwrap()).unwrap();
        grain_axis(s, c, o)
    };
    let (up, turned) = (Orientation::IDENTITY, Orientation::yaw(1));
    let felled = Orientation::all()
        .find(|o| o.apply_dir(Dir::PosY) == Dir::PosX)
        .unwrap();
    assert_eq!(at("trunk_2x2", BARK, up), 0);
    assert_eq!(at("trunk_2x2", BARK, felled), 1);
    let long = at("brick_2x4", PLANKS, up);
    assert_ne!(long, 0);
    assert_eq!(at("brick_2x4", PLANKS, turned), 3 - long);
    assert_eq!(at("brick_2x4", RED, turned), 0);
}

#[test]
fn glass_comes_last_and_hides_only_see_through_faces() {
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    let glass = brickstead_common::colour::GLASS;
    let mut put = |pos: [i64; 3], colour: Colour| {
        world
            .place(
                &reg,
                Brick {
                    kind: BrickKind {
                        shape: reg.by_name("brick_1x1").unwrap(),
                        colour,
                    },
                    pos: I64Vec3::from_array(pos),
                    orient: Orientation::IDENTITY,
                    flags: BrickFlags::default(),
                    state: 0,
                },
            )
            .unwrap();
    };
    put([100, 100, 100], glass);
    put([110, 100, 100], glass);
    put([120, 100, 100], Colour(0));
    let m = mesh_section(&reg, &world, SectionPos::default());
    // Two glass bricks in a row: 9 faces of 12 (not where they touch
    // each other or the white brick); the white brick's face against
    // the glass still shows, through it.
    assert_eq!(m.glass_quads, 9);
    assert_eq!(m.clear_quads, 9);
    assert_eq!(m.quads.len() - m.clear_quads as usize, 6);
    let glass_quads = &m.quads[m.quads.len() - 9..];
    assert!(glass_quads.iter().all(|q| q.colour_index() == glass.0));
    assert_eq!(m.glass_studs, 2);
}

/// A thin sheet on a floor ends where it meets that, with no wall round it a
/// stud wide; what's deeper has one.
#[test]
fn a_thin_sheet_runs_out_at_its_edge() {
    use brickstead_common::water::Q;
    let reg = ShapeRegistry::builtin();
    let sides = |deep: i64| {
        let mut world = World::new();
        for (x, z) in (0..4).flat_map(|x| (0..4).map(move |z| (x, z))) {
            let brick = Brick {
                kind: BrickKind {
                    shape: reg.by_name("brick_2x2").unwrap(),
                    colour: brickstead_common::colour::RED,
                },
                pos: I64Vec3::new(40 + 20 * x, 88, 40 + 20 * z),
                orient: Orientation::IDENTITY,
                flags: BrickFlags::default(),
                state: 0,
            };
            world.place(&reg, brick).unwrap();
        }
        let water = [(100 * Q, (100 + deep) * Q, false)];
        for (x, z) in (6..10).flat_map(|x| (6..10).map(move |z| (x, z))) {
            world.set_water(x, z, 100 * Q, 120 * Q, &water);
        }
        let m = mesh_section(&reg, &world, SectionPos::default());
        let water = brickstead_common::colour::WATER.0;
        let all = m.quads.iter().filter(|q| q.colour_index() == water);
        all.filter(|q| !matches!(q.face(), 2 | 3)).count()
    };
    assert_eq!(sides(2), 0);
    assert!(sides(12) >= 4, "{}", sides(12));
}

/// One sees the water in an aquarium from the side, through its glass, but
/// not the side of water that ice stands against.
#[test]
fn water_shows_through_panes_but_not_through_ice() {
    use brickstead_common::colour::{GLASS, ICE, RED, WATER};
    let reg = ShapeRegistry::builtin();
    let sides = |wall: Colour| {
        let mut world = World::new();
        for (x, z) in [(0, 1), (2, 1), (1, 0), (1, 2)] {
            let brick = Brick {
                kind: BrickKind {
                    shape: reg.by_name("brick_1x1").unwrap(),
                    colour: wall,
                },
                pos: I64Vec3::new(100 + 10 * x, 100, 100 + 10 * z),
                orient: Orientation::IDENTITY,
                flags: BrickFlags::default(),
                state: 0,
            };
            world.place(&reg, brick).unwrap();
        }
        let q = brickstead_common::water::Q;
        world.set_water(11, 11, 100 * q, 108 * q, &[(100 * q, 108 * q, false)]);
        let m = mesh_section(&reg, &world, SectionPos::default());
        let water = m.quads.iter().filter(|q| q.colour_index() == WATER.0);
        let sides = water.filter(|q| !matches!(q.face(), 2 | 3));
        // (It stands there, and doesn't fall.)
        sides.inspect(|q| assert_ne!(q.colour >> 30 & 1, 0)).count()
    };
    assert_eq!(sides(GLASS), 4);
    assert_eq!(sides(ICE), 0);
    assert_eq!(sides(RED), 0);
}

/// A logic part's insides follow its look: with none, its shutter is
/// at rest, its fibres dark and its power light red; looking powered
/// with its input on, the shutter moves across, its input glows and
/// the light goes green. Its glass is drawn as glass, its floor and
/// studs not.
#[test]
fn logic_parts_show_what_they_do() {
    use brickstead_common::colour;
    use brickstead_common::shape::{Cue, Look, PartLook, Signal};
    let reg = ShapeRegistry::builtin();
    let shape = reg.by_name("gate_not").unwrap();
    let paint = reg.get(shape).unwrap().paint.clone().unwrap();
    let shutter = |when: bool| {
        paint
            .looks
            .iter()
            .find(|l| l.1 == Look::Show(Cue::On(Signal::A), when))
            .unwrap()
            .0
    };
    let mesh = |colour: Colour, state: u32| {
        let mut world = World::new();
        world
            .place(
                &reg,
                Brick {
                    kind: BrickKind { shape, colour },
                    pos: I64Vec3::new(100, 12, 100),
                    orient: Orientation::yaw(0),
                    flags: BrickFlags::default(),
                    state,
                },
            )
            .unwrap();
        let m = mesh_section(&reg, &world, SectionPos::containing(I64Vec3::ZERO));
        let colours: Vec<u16> = m.quads.iter().map(|q| q.colour_index()).collect();
        let glass = &m.quads[m.quads.len() - m.glass_quads as usize..];
        assert!(glass.iter().all(
            |q| q.colour_index() == colour::GLASS.0 || q.colour_index() == colour::FIBER_OFF.0
        ));
        assert!(m.studs.len() >= 4, "studs on top");
        colours
    };
    let has = |c: &[u16], k: Colour| c.contains(&k.0);
    let rest = mesh(colour::RED, 0);
    assert!(
        has(&rest, colour::RED) && !has(&rest, colour::LIME),
        "unpowered"
    );
    assert!(!has(&rest, colour::fiber(100)));
    assert_eq!(
        box_colours(reg.get(shape).unwrap(), colour::RED, 0).collect::<Vec<_>>()[shutter(true)],
        None
    );
    assert!(
        box_colours(reg.get(shape).unwrap(), colour::RED, 0).collect::<Vec<_>>()[shutter(false)]
            .is_some()
    );
    let look = PartLook::default().with(Signal::A, 1.0).powered(true);
    let on = mesh(colour::LOOKED, look.0);
    assert!(has(&on, colour::LIME), "powered");
    assert!(has(&on, colour::fiber(100)), "its input lit");
    let drawn = box_colours(reg.get(shape).unwrap(), colour::LOOKED, look.0).collect::<Vec<_>>();
    assert!(
        drawn[shutter(true)].is_some() && drawn[shutter(false)].is_none(),
        "shutter across"
    );
}

#[test]
fn quads_are_told_apart_by_the_way_they_face() {
    let quad = |face: u32| Quad {
        pos: 0,
        size: 1 | 1 << 10 | face << 20,
        colour: 0,
    };
    let mut quads: Vec<Quad> = [2, 0, 5, 2, 3, 0, 2].map(quad).into();
    let faces = by_face(&mut quads);
    for (i, face) in FACE_ORDER.into_iter().enumerate() {
        let run = &quads[faces[i] as usize..faces[i + 1] as usize];
        assert!(run.iter().all(|q| q.face() == face), "{face}");
    }
    assert_eq!((faces[0], faces[6]), (0, 7));
}

/// Water that rises is drawn on its way, and each quad that is has beside it
/// what says so.
#[test]
fn water_that_came_is_drawn_growing() {
    use crate::glide::Glides;
    use brickstead_common::water::Q;
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    for (x, z) in (4..8).flat_map(|x| (4..8).map(move |z| (x, z))) {
        world.set_water(x, z, 0, 400 * Q, &[(100 * Q, 106 * Q, false)]);
    }
    let pos = SectionPos(IVec3::ZERO);
    let mut glides = Glides::default();
    for (x, z) in (4..8).flat_map(|x| (4..8).map(move |z| (x, z))) {
        let new = world.section(pos).unwrap().water().column(x, z).to_vec();
        assert!(glides.note(pos, (x, z), (&[], &new), 5.0));
    }
    let still = mesh_gliding(&reg, &world, pos, true, &glides.by(pos, 5.0 + 60.0));
    let m = mesh_gliding(&reg, &world, pos, true, &glides.by(pos, 5.0));
    let moves = |m: &SectionMesh| m.quads.iter().filter(|q| q.is_moves()).count();
    assert_eq!(moves(&still), 0);
    // Its sixteen studs, and a wall on each side.
    assert!(moves(&m) >= 16 + 4, "{}", moves(&m));
    let first = m.quads.iter().position(|q| q.is_moves()).unwrap();
    assert!(first > 0 && !m.quads[first - 1].is_moves());
}

/// The tiles of a pool that goes up and down here and there have the corners
/// they share in one place: what one draws a little over its level, the next
/// does too, or there's a crack.
#[test]
fn tiles_of_moving_water_share_their_corners() {
    use crate::glide::Glides;
    use brickstead_common::water::Q;
    let reg = ShapeRegistry::builtin();
    let pos = SectionPos(IVec3::ZERO);
    let studs = || (4..20usize).flat_map(|x| (4..20usize).map(move |z| (x, z)));
    // (Much the same all over, a little wavy, and with steps.)
    for (rough, rises) in [(0, 12), (6, 0), (6, 12), (20, 40)] {
        let mut world = World::new();
        let mut glides = Glides::default();
        for (x, z) in studs() {
            place(
                &mut world,
                &reg,
                "plate_1x1",
                [x as i64 * 10, 96, z as i64 * 10],
                0,
            );
            let k = (x * 7 + z * 13) as i64 % 29;
            let level = 106 * Q + (x * z) as i64 % 7 * rough / 6;
            let rose = match k {
                0 => 4 * rises,
                1 => rises,
                2 => -rises,
                _ => 0,
            };
            let mut column = |top: i64| {
                world.set_water(x as i64, z as i64, 0, 400 * Q, &[(100 * Q, top, false)]);
                world.section(pos).unwrap().water().column(x, z).to_vec()
            };
            let (old, new) = (column(level - rose), column(level));
            glides.note(pos, (x, z), (&old, &new), 5.0);
        }
        let m = mesh_gliding(&reg, &world, pos, true, &glides.by(pos, 5.0));
        // How high (quarter units) each stud's tile has its corners.
        let mut tops = std::collections::BTreeMap::new();
        for (i, q) in m.quads.iter().enumerate().filter(|(_, q)| q.face() == 2) {
            let (x, y, z) = (q.pos & 1023, q.pos >> 10 & 1023, q.pos >> 20 & 1023);
            let (x, y, z) = (x as i32 / 10, y as i32 * 4, z as i32 / 10);
            if q.size >> 27 & 1 == 0 {
                let (deep, wide) = (q.size & 1023, q.size >> 10 & 1023);
                let all =
                    (0..wide as i32 / 10).flat_map(|a| (0..deep as i32 / 10).map(move |b| (a, b)));
                tops.extend(all.map(|(a, b)| ((x + a, z + b), [y; 4])));
                continue;
            }
            let over = [
                q.size & 255,
                q.size >> 8 & 255,
                q.size >> 16 & 15 | (q.colour >> 16 & 15) << 4,
                q.colour >> 20 & 255,
            ];
            let moves = m.quads.get(i + 1).filter(|q| q.is_moves());
            let top = |k: usize| {
                let lift = moves.map_or(0, |m| (m.pos >> (8 * k) & 255) as i32 - 128);
                y + 4 * (over[k] as i32 - 128) + lift
            };
            tops.insert((x, z), [0, 1, 2, 3].map(top));
        }
        assert_eq!(tops.len(), 16 * 16);
        // (Nor is there a wall between two of them.)
        let inside = |q: &&Quad| {
            let (x, z) = ((q.pos & 1023) as i32, (q.pos >> 20 & 1023) as i32);
            let at = if q.face() < 2 { x } else { z };
            q.colour as u16 == brickstead_common::colour::WATER.0
                && [0, 1, 4, 5].contains(&q.face())
                && (41..199).contains(&at)
        };
        let walls: Vec<_> = (m.quads.iter().filter(inside))
            .map(|q| {
                (
                    q.face(),
                    q.pos & 1023,
                    q.pos >> 10 & 1023,
                    q.pos >> 20 & 1023,
                    q.size & 1023,
                    q.size >> 10 & 1023,
                )
            })
            .collect();
        assert!(walls.is_empty(), "{rough}, {rises}: {walls:?}");
        for (x, z) in (5..20).flat_map(|x| (5..20).map(move |z| (x, z))) {
            let all = [(0, 0, 0), (0, 1, 1), (1, 1, 2), (1, 0, 3)];
            let all = all.map(|(dx, dz, k)| tops[&(x - dx, z - dz)][k]);
            assert!(
                all.iter().all(|&l| l == all[0]),
                "{rough}, {rises}: at {x}, {z}: {all:?}"
            );
        }
    }
}

/// Lava that has run down a slope is one sheet, cold at its edges; the land's
/// own has the flat tops it always does.
#[test]
fn loose_lava_slopes_and_the_lands_own_lies_flat() {
    use brickstead_common::water::{Fluid, Q};
    let reg = ShapeRegistry::builtin();
    let pos = SectionPos(IVec3::ZERO);
    let meshed = |natural: bool| {
        let mut world = World::new();
        for (x, z) in (4..12).flat_map(|x| (4..8).map(move |z| (x, z))) {
            let top = (200 - 4 * x) * Q;
            world.set_fluid(
                x,
                z,
                0,
                400 * Q,
                &[(top - 3 * Q, top, natural, Fluid::Lava)],
            );
            if !natural {
                let layer = ((top - 1) / (4 * Q)) as u8;
                world.set_runs(pos, (x as usize, z as usize), vec![(layer, [20, 0])]);
            }
        }
        mesh_section(&reg, &world, pos)
    };
    let slopes = |m: &SectionMesh| {
        let all = m.quads.iter().filter(|q| q.face() == 2);
        all.filter(|q| q.size >> 27 & 1 != 0).count()
    };
    let (loose, lands) = (meshed(false), meshed(true));
    assert_eq!((slopes(&loose), slopes(&lands)), (8 * 4, 0));
    // Each says how hot it is, the hotter the further from its edges.
    let heat: Vec<u32> = (loose.quads.iter().filter(|q| q.is_moves()))
        .map(|q| q.size & 15)
        .collect();
    assert_eq!(heat.len(), 8 * 4);
    let (least, most) = (heat.iter().min().unwrap(), heat.iter().max().unwrap());
    assert!(*least > 0 && most > least, "{heat:?}");
}

/// A thin sheet's edge goes down into the floor it lies on, but not out of
/// that again at the other side, were it only a plate thick.
#[test]
fn a_sheets_edge_stays_inside_a_floor_of_one_plate() {
    use brickstead_common::water::Q;
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    for (x, z) in (0..4).flat_map(|x| (0..4).map(move |z| (x, z))) {
        place(
            &mut world,
            &reg,
            "plate_2x2",
            [40 + 20 * x, 96, 40 + 20 * z],
            0,
        );
    }
    for (x, z) in [(5, 5), (7, 7), (8, 7), (9, 10), (10, 9)] {
        world.set_water(x, z, 100 * Q, 120 * Q, &[(100 * Q, 102 * Q, false)]);
    }
    let m = mesh_section(&reg, &world, SectionPos::default());
    let sheets: Vec<&Quad> = (m.quads.iter())
        .filter(|q| q.face() == 2 && q.size >> 27 & 1 == 1)
        .collect();
    assert_eq!(sheets.len(), 5);
    for q in sheets {
        let lowest = rises(q).iter().min().unwrap() + (q.pos >> 10 & 1023) as i32;
        assert!(lowest > 96, "{lowest}");
    }
}

/// Water falling in a full column over an edge is told apart from a pool as
/// deep: one sees through it, however far down the land behind it is.
#[test]
fn a_full_column_that_falls_is_no_deep_pool() {
    use brickstead_common::water::Q;
    let reg = ShapeRegistry::builtin();
    // Whether the top of the column at (8, 8) is drawn as a sheet, and which of
    // its corners fall: in a pool
    // two studs long with walls all round it, or off a floor that ends there.
    let thin = |pool: bool| {
        let mut world = World::new();
        let round = [(7, 8), (8, 7), (8, 9), (9, 7), (9, 9), (10, 8)];
        for (x, z) in round {
            for k in (0..8).filter(|k| pool || (x, *k) == (7, 7)) {
                let at = [x * 10, 100 + 12 * k, z * 10];
                place(&mut world, &reg, "brick_1x1", at, 0);
            }
        }
        // (Its other stud lower, so that it slopes.)
        if pool {
            world.set_water(9, 8, 100 * Q, 220 * Q, &[(100 * Q, 190 * Q, false)]);
        } else {
            world.set_water(7, 8, 196 * Q, 220 * Q, &[(196 * Q, 200 * Q, false)]);
        }
        world.set_water(8, 8, 100 * Q, 220 * Q, &[(100 * Q, 195 * Q, false)]);
        let m = mesh_section(&reg, &world, SectionPos::default());
        (m.quads.iter())
            .filter(|q| q.face() == 2 && q.size >> 27 & 1 == 1)
            .filter(|q| q.pos & 1023 == 80 && q.pos >> 10 & 1023 == 195)
            .map(|q| (q.colour >> 28 & 1 == 1, q.size >> 28))
            .collect::<Vec<_>>()
    };
    // (White at the two corners away from the floor, so it gets so bit by bit.)
    assert_eq!(thin(false), [(true, 0b1100)]);
    assert_eq!(thin(true), [(false, 0)]);
}

/// Water that falls thin, with cells left empty between its drops, is drawn as
/// one fall from top to bottom, also past a section's edge; but not through a
/// plate that's between them.
#[test]
fn a_thin_fall_has_no_holes() {
    use brickstead_common::water::{CELL, Q};
    let reg = ShapeRegistry::builtin();
    // How much of the column's side (units) is drawn in the section at `y`.
    let side = |plate: bool, y: i32| {
        let mut world = World::new();
        if plate {
            place(&mut world, &reg, "plate_1x1", [80, 588, 80], 0);
        }
        // (A cell with a bit in it, and three or four with none.)
        for lo in [500, 516, 536, 552, 572, 592, 608, 628, 644, 660, 680] {
            world.set_water(8, 8, lo * Q, lo * Q + CELL, &[(lo * Q, lo * Q + 20, false)]);
        }
        let m = mesh_section(&reg, &world, SectionPos(glam::IVec3::new(0, y, 0)));
        let (mut low, mut high, mut sum) = (i64::MAX, i64::MIN, 0);
        for q in m.quads.iter().filter(|q| q.face() == 0) {
            let (from, tall) = ((q.pos >> 10 & 1023) as i64, q.area() / 10);
            (low, high, sum) = (low.min(from), high.max(from + tall), sum + tall);
        }
        (low, high, sum)
    };
    let (low, high, sum) = side(false, 0);
    assert_eq!((low, high, sum), (500, 640, 140));
    let (low, high, sum) = side(false, 1);
    assert!(low == 0 && sum == high && high > 40, "{low} {high} {sum}");
    let (_, _, sum) = side(true, 0);
    assert!(sum < 130, "{sum}");
}

/// What goes over an edge in drops, far apart, is drawn as one fall through where
/// there was some a moment ago. A pool that's let out isn't: it's as high as
/// it is.
#[test]
fn a_fall_in_drops_goes_on_where_it_fell_a_moment_ago() {
    use crate::glide::Glides;
    use brickstead_common::water::Q;
    let reg = ShapeRegistry::builtin();
    // How much of the column's side is drawn, and up to where, so long after the
    // last of what was in it, 1/15 s each, if that's told.
    let side = |all: &[Vec<[i64; 2]>], told: bool, after: f64| {
        let mut world = World::new();
        place(&mut world, &reg, "plate_1x1", [80, 0, 80], 0);
        let pos = SectionPos(IVec3::ZERO);
        let mut glides = Glides::default();
        let (mut old, mut now) = (Vec::new(), 5.0);
        for spans in all {
            let spans: Vec<_> = (spans.iter())
                .map(|s| (s[0] * Q, s[1] * Q, false))
                .collect();
            world.set_water(8, 8, 4 * Q, 640 * Q, &spans);
            let new = world.section(pos).unwrap().water().column(8, 8).to_vec();
            now += 1.0 / 15.0;
            if told {
                glides.note(pos, (8, 8), (&old, &new), now);
            }
            old = new;
        }
        let m = mesh_gliding(&reg, &world, pos, true, &glides.by(pos, now + after));
        let faces = m
            .quads
            .iter()
            .filter(|q| q.face() == 0 && q.pos >> 10 & 1023 >= 4);
        faces.fold((0, 0), |(sum, top), q| {
            let (from, tall) = ((q.pos >> 10 & 1023) as i64, q.area() / 10);
            (sum + tall, top.max(from + tall))
        })
    };
    // (A drop every three words, each 32 units down.)
    let drops = |k: i64| {
        (1..6)
            .map(|d| [96 * d - 32 * k, 96 * d - 32 * k + 8])
            .collect()
    };
    let fall: Vec<Vec<_>> = (0..3).map(drops).collect();
    let (holes, _) = side(&fall, false, 0.0);
    let (whole, top) = side(&fall, true, 0.0);
    assert!(holes < 60, "{holes}");
    assert!(whole > 450 && top > 450, "{whole} up to {top}");
    assert_eq!(side(&fall, true, 1.0).0, holes);
    let pool = [vec![[4, 60]], vec![[4, 20]]];
    assert_eq!(side(&pool, true, 0.1), (16, 20));
}
