use super::*;

/// Land as high (plates) as `high` says, with `wet` steps of water on it,
/// and the sea from x = 100 on.
fn land(high: impl Fn(i64, i64) -> i64, wet: impl Fn(i64, i64) -> i64) -> impl Fn(Column) -> Land {
    move |(x, z)| {
        let ground = high(x, z) * CELL;
        match x {
            100.. => Land::Gone,
            _ => Land::Open {
                ground,
                top: ground + wet(x, z),
            },
        }
    }
}

/// A slope down to the sea, with a hollow three plates deep and nine studs
/// wide on it.
fn dented(x: i64, z: i64) -> i64 {
    let slope = (200 - x).div_euclid(4);
    if x.abs() <= 4 && z.abs() <= 4 {
        slope.min(45)
    } else {
        slope
    }
}

#[test]
fn rain_runs_downhill_into_a_hollow() {
    let (spots, level) = hollow((-60, 2), land(dented, |_, _| 0)).expect("a hollow");
    assert_eq!(level, 45 * CELL + STEP);
    let low = spots.iter().filter(|s| s.top < level);
    assert!(low.clone().count() > 60);
    assert!(low.clone().all(|s| s.at.0.abs() <= 4 && s.at.1.abs() <= 4));
}

#[test]
fn a_full_hollow_runs_over() {
    let full = |x: i64, z: i64| (48 - dented(x, z)).max(0) * CELL;
    let inside = |x: i64, z: i64| x.abs() <= 4 && z.abs() <= 4;
    let wet = move |x, z| if inside(x, z) { full(x, z) } else { 0 };
    assert_eq!(hollow((-60, 2), land(dented, wet)), None, "into the sea");
}

#[test]
fn no_water_stands_on_flat_land_or_slopes() {
    assert_eq!(hollow((0, 0), land(|_, _| 3, |_, _| 0)), None);
    assert_eq!(hollow((0, 0), land(|x, _| -x, |_, _| 0)), None);
}

#[test]
fn rain_that_runs_under_a_roof_is_gone() {
    let open = land(dented, |_, _| 0);
    let roofed = |c: Column| if c == (0, 0) { Land::Roofed } else { open(c) };
    assert_eq!(hollow((-60, 2), roofed), None);
}
