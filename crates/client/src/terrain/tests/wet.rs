//! The eye at the water and in it.

use super::*;

/// The sea wets what its waves reach as they stand, and carries it.
#[test]
fn the_eye_is_never_right_at_the_waters_surface() {
    use crate::water::{clear_of_surface, under};

    let mut t = Terrain::new(1);
    t.world.flood(WorldBox {
        min: I64Vec3::new(0, 100, 0),
        max: I64Vec3::new(80, 140, 80),
    });
    let at = |y: f64| DVec3::new(40.0, y, 40.0);
    for k in -30..30 {
        let y = 140.0 + k as f64 * 0.1;
        let eye = clear_of_surface(&t, at(y));
        assert!((eye.y - 140.0).abs() > 0.8, "{y} {eye}");
        assert!((eye.y - y).abs() <= 0.91, "{y} {eye}");
        // The same side as it was, and it's told so.
        assert_eq!(eye.y < 140.0, y < 140.0, "{y} {eye}");
        assert_eq!(under(&t, eye).is_some(), y < 140.0, "{y}");
    }
    assert_eq!(clear_of_surface(&t, at(120.0)), at(120.0));
}

/// An eye in the water of a hall without windows has no daylight about it, by
/// the wall either, with the open sky right behind that. Without a roof it has.
#[test]
fn its_dark_in_a_pool_under_a_roof_up_to_the_wall() {
    use brickstead_common::colour::{DARK_GREY, WHITE};
    for roof in [true, false] {
        let mut t = Terrain::new(1);
        let (wide, high) = (12, 10);
        for x in -1..=wide {
            for z in -1..=wide {
                let wall = x < 0 || z < 0 || x == wide || z == wide;
                for y in 0..=high {
                    if (wall || y == 0 || y == high) && (roof || y < high) {
                        let at = I64Vec3::new(20 * x, 4000 + 12 * y, 20 * z);
                        t.put("brick_2x2", if wall { DARK_GREY } else { WHITE }, at);
                    }
                }
            }
        }
        for at in [[120.0, 120.0], [20.0, 120.0], [230.0, 230.0]] {
            let eye = DVec3::new(at[0], 4040.0, at[1]);
            t.meshed.insert(SectionPos::containing(eye.as_i64vec3()));
            let open = crate::lit_air::LitAir::new(&t).open(eye, true);
            assert_eq!(open < 0.5, roof, "at {eye}: {open}");
        }
    }
}
