//! Birds, all but ducks and gulls of one build (`bird`).

use super::*;

/// A bird's legs, wings, head and all, put together.
struct Bird {
    body: Model,
    head: (Vec3, Model),
    tail: (Vec3, Model),
    /// Where the right wing's jointed, its length and width, and its
    /// colours from the shoulder out.
    wing: (Vec3, f32, f32, [Colour; 3]),
    /// Where the right leg is, how thick, and its foot.
    leg: (Vec3, f32, Colour, bool),
    size: f64,
    top: f64,
}

fn bird(b: Bird) -> Shape {
    let mut parts = vec![
        (Role::Body, DVec3::ZERO, b.body),
        (Role::Head, b.head.0.as_dvec3(), b.head.1),
        (Role::Tail, b.tail.0.as_dvec3(), b.tail.1),
    ];
    let (at, long, wide, colours) = b.wing;
    for right in [true, false] {
        let side = if right { 1.0 } else { -1.0 };
        let mut m = Model::default();
        // Feathers in three bands, each a little shorter behind.
        for (k, colour) in colours.into_iter().enumerate() {
            let (a, z) = (k as f32 / 3.0, (k + 1) as f32 / 3.0);
            let ring = |t: f32| {
                let x = side * long * t;
                let half = 0.5 * wide * (1.0 - 0.55 * t * t);
                let mid = 0.15 * wide + 0.25 * wide * t;
                let thick = 0.09 * wide * (1.0 - 0.5 * t);
                vec![
                    v(x, thick, mid - half),
                    v(x, thick, mid + half),
                    v(x, -thick, mid + half),
                    v(x, -thick, mid - half),
                ]
            };
            m.loft(&[ring(a), ring(z)], colour);
        }
        let joint = at * v(side, 1.0, 1.0);
        parts.push((Role::Wing(right), joint.as_dvec3(), m));
    }
    let (at, r, colour, webbed) = b.leg;
    for k in 2..4u8 {
        let side = if k == 2 { 1.0 } else { -1.0 };
        let mut m = Model::default();
        m.tube(
            &[(v(0.0, 0.4 * at.y, 0.0), r), (v(0.0, 0.3 - at.y, 0.0), r)],
            colour,
        );
        let y = 0.35 - at.y;
        let w = if webbed { 1.9 * r } else { 1.2 * r };
        m.hull(
            0.0,
            &[
                (1.5 * r, 0.7 * r, 0.35, y, 0.1),
                (-1.5 * r, w, 0.35, y, 0.1),
                (-3.6 * r, 1.25 * w, 0.35, y, 0.1),
            ],
            colour,
        );
        let joint = at * v(side, 1.0, 1.0);
        parts.push((Role::Leg(k), joint.as_dvec3(), m));
    }
    Shape {
        gait: Gait::Bird,
        parts,
        size: b.size,
        hips: (at.z as f64, at.z as f64),
        leg: at.y as f64,
        top: b.top,
    }
}

/// (One and a half times as large as life.) `variant` 0 a duck, 1 a drake,
/// 2 a duckling.
pub(super) fn duck(variant: u8) -> Shape {
    let (coat, chest, head, wing) = match variant {
        1 => (c::LIGHT_GREY, c::REDDISH_BROWN, c::DARK_GREEN, c::DARK_GREY),
        2 => (c::YELLOW, c::YELLOW, c::YELLOW, c::YELLOW),
        _ => (c::DARK_TAN, c::DARK_TAN, c::DARK_TAN, c::BROWN),
    };
    let beak = if variant == 1 { c::YELLOW } else { c::ORANGE };
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-9.5, 3.4, 3.2, 8.6, 1.3),
            (-6.5, 5.4, 4.6, 7.9, 2.0),
            (-3.0, 6.1, 4.9, 7.7, 2.2),
        ],
        chest,
    );
    b.hull(
        0.0,
        &[
            (-3.0, 6.1, 4.9, 7.7, 2.2),
            (4.0, 5.7, 4.6, 8.0, 2.2),
            (9.0, 3.8, 3.2, 9.3, 1.6),
            (12.0, 1.8, 1.6, 11.0, 0.8),
        ],
        coat,
    );
    if variant != 2 {
        b.studs(&[(0.0, 12.7)], 0.0, 2.2, coat);
    }
    if variant == 0 {
        for z in [-6.0f32, -2.5] {
            for side in [-1.0, 1.0] {
                b.cube(v(side * 5.6, 7.6, z), v(0.6, 0.9, 0.9), c::BROWN);
            }
        }
    }
    let mut h = Model::default();
    // Neck, a drake's white ring round it, and a round head.
    let (r, y) = if variant == 2 { (4.6, 4.6) } else { (3.9, 8.4) };
    h.turned(0.0, &[(-3.0, 2.9), (0.3 * y, 2.6)], chest);
    if variant == 1 {
        h.turned(0.0, &[(0.28 * y, 2.75), (0.42 * y, 2.75)], c::WHITE);
    }
    h.turned(0.0, &[(0.36 * y, 2.5), (y - r * 0.6, 2.6)], head);
    h.turned(
        -0.6,
        &[
            (y - 0.85 * r, 0.6 * r),
            (y - 0.4 * r, 0.95 * r),
            (y + 0.35 * r, r),
            (y + 0.85 * r, 0.62 * r),
        ],
        head,
    );
    h.hull(
        0.0,
        &[
            (-r, 1.7, 1.1, y - 0.4, 0.4),
            (-r - 2.4, 1.9, 0.6, y - 0.9, 0.25),
            (-r - 4.4, 1.7, 0.45, y - 1.0, 0.2),
        ],
        beak,
    );
    h.eyes(v(0.72 * r, y + 0.35 * r, -0.62 * r - 0.6), 0.8);
    let mut t = Model::default();
    t.hull(
        0.0,
        &[(-1.0, 2.0, 1.0, 0.0, 0.4), (4.0, 2.6, 0.5, 1.4, 0.2)],
        if variant == 1 { c::BLACK } else { coat },
    );
    let wing_long = if variant == 2 { 6.0 } else { 14.0 };
    let blue = if variant == 2 { c::YELLOW } else { c::BLUE };
    bird(Bird {
        body: b,
        head: (v(0.0, 9.5, -8.0), h),
        tail: (v(0.0, 10.8, 10.0), t),
        wing: (v(5.6, 10.4, -3.0), wing_long, 7.5, [wing, blue, wing]),
        leg: (v(2.7, 4.0, 1.0), 0.8, c::ORANGE, true),
        size: 0.7,
        top: 17.0,
    })
}

/// (Twice as large as life.)
pub(super) fn parrot(variant: u8) -> Shape {
    let (coat, wing, belly) = match variant {
        1 => (c::BLUE, [c::BLUE, c::MEDIUM_BLUE, c::DARK_BLUE], c::YELLOW),
        2 => (c::GREEN, [c::GREEN, c::LIME, c::BLUE], c::LIME),
        _ => (c::RED, [c::RED, c::YELLOW, c::BLUE], c::RED),
    };
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-7.5, 3.2, 3.0, 8.4, 1.3),
            (-4.0, 4.9, 4.6, 7.8, 2.0),
            (3.0, 4.7, 4.3, 7.6, 2.0),
            (8.0, 2.8, 2.6, 7.6, 1.2),
        ],
        coat,
    );
    b.hull(
        0.0,
        &[
            (-7.8, 2.2, 2.2, 7.4, 0.8),
            (-4.0, 3.6, 2.2, 5.0, 0.8),
            (3.0, 3.2, 2.0, 5.0, 0.8),
        ],
        belly,
    );
    b.studs(&[(0.0, 12.1)], 0.0, 1.8, coat);
    let mut h = Model::default();
    h.turned(
        0.0,
        &[(-2.5, 3.0), (0.6, 3.9), (4.6, 4.2), (6.8, 3.2), (7.4, 2.0)],
        coat,
    );
    // A bare white face, and a beak that comes round and down.
    for side in [-1.0, 1.0] {
        h.cube(v(side * 2.7, 3.2, -2.2), v(1.4, 1.8, 1.7), c::WHITE);
    }
    h.eyes(v(3.75, 3.9, -2.7), 0.8);
    let bill = if variant == 2 { c::ORANGE } else { c::BLACK };
    h.hull(
        0.0,
        &[
            (-3.0, 1.9, 2.3, 3.0, 0.8),
            (-5.6, 1.6, 1.9, 2.8, 0.7),
            (-7.2, 1.1, 1.8, 1.4, 0.5),
            (-7.7, 0.5, 1.0, 0.0, 0.3),
        ],
        bill,
    );
    let mut t = Model::default();
    let long = if variant == 2 { 9.0 } else { 20.0 };
    t.hull(
        0.0,
        &[(-1.5, 2.2, 1.0, 0.0, 0.4), (0.5 * long, 2.0, 0.7, 0.0, 0.3)],
        coat,
    );
    t.hull(
        0.0,
        &[
            (0.5 * long, 1.95, 0.65, 0.0, 0.3),
            (long, 0.7, 0.4, 0.0, 0.2),
        ],
        wing[2],
    );
    bird(Bird {
        body: b,
        head: (v(0.0, 10.4, -7.4), h),
        tail: (v(0.0, 7.6, 8.0), t),
        wing: (v(4.4, 9.8, -3.6), 17.0, 9.0, wing),
        leg: (v(2.0, 4.0, 0.0), 0.8, c::DARK_GREY, false),
        size: 0.62,
        top: 14.0,
    })
}

/// (Three times as large as life.)
pub(super) fn songbird(variant: u8) -> Shape {
    let (coat, breast, cap, wing) = match variant {
        1 => (c::MEDIUM_BLUE, c::YELLOW, c::BLUE, c::BLUE),
        2 => (c::YELLOW, c::YELLOW, c::BLACK, c::BLACK),
        _ => (c::BROWN, c::ORANGE, c::BROWN, c::BROWN),
    };
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-6.5, 3.6, 3.6, 8.2, 1.5),
            (-3.0, 5.6, 5.3, 7.8, 2.3),
            (3.0, 5.2, 4.7, 8.0, 2.2),
            (7.5, 2.6, 2.4, 8.8, 1.2),
        ],
        coat,
    );
    b.hull(
        0.0,
        &[
            (-7.2, 3.3, 3.4, 7.4, 1.2),
            (-3.2, 4.8, 3.4, 5.6, 1.4),
            (2.0, 4.0, 2.4, 4.9, 1.0),
        ],
        breast,
    );
    let mut h = Model::default();
    h.turned(
        0.0,
        &[(-2.0, 3.8), (0.8, 4.8), (4.2, 4.8), (6.4, 3.4), (6.8, 2.0)],
        cap,
    );
    if variant == 1 {
        h.turned(-0.25, &[(0.4, 4.85), (3.2, 5.0)], c::WHITE);
    } else {
        h.hull(
            0.0,
            &[(-2.0, 4.2, 2.6, 1.0, 1.2), (-5.0, 3.1, 2.3, 0.9, 1.0)],
            if variant == 2 { c::RED } else { breast },
        );
    }
    h.eyes(v(3.4, 2.9, -3.7), 0.95);
    h.cone(v(0.0, 1.4, -4.4), v(0.0, 1.0, -8.0), 1.2, c::DARK_GREY);
    let mut t = Model::default();
    t.hull(
        0.0,
        &[(-1.0, 1.8, 0.8, 0.0, 0.3), (8.5, 2.3, 0.45, 0.0, 0.2)],
        wing,
    );
    let mid = if variant == 2 { c::GOLD } else { wing };
    bird(Bird {
        body: b,
        head: (v(0.0, 11.0, -4.6), h),
        tail: (v(0.0, 9.2, 7.0), t),
        wing: (v(4.8, 9.6, -2.6), 13.0, 8.0, [coat, mid, wing]),
        leg: (v(2.0, 3.6, 0.5), 0.55, c::DARK_TAN, false),
        size: 0.42,
        top: 8.0,
    })
}

/// Black all over, with a big bill, and blue on its wings. (Modelled as
/// the songbirds are, only sleeker.)
pub(super) fn crow() -> Shape {
    // (Two blacks, or it's too flat to see its shape by.)
    let (coat, sheen) = (c::BLACK, c::OBSIDIAN);
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-8.0, 3.0, 3.2, 9.8, 1.3),
            (-4.5, 4.7, 4.8, 9.0, 2.0),
            (2.5, 4.7, 4.4, 8.6, 2.0),
            (8.0, 2.9, 2.7, 8.8, 1.2),
            (10.5, 1.9, 1.4, 9.2, 0.6),
        ],
        coat,
    );
    // Shaggy at the throat.
    b.hull(
        0.0,
        &[
            (-8.6, 2.3, 2.6, 9.0, 0.9),
            (-5.0, 3.5, 2.4, 6.4, 0.9),
            (0.0, 3.0, 1.6, 5.2, 0.7),
        ],
        sheen,
    );
    b.studs(&[(-1.5, 13.6)], 0.0, 1.7, sheen);
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            (3.0, 2.6, 2.8, 0.4, 1.1),
            (0.5, 3.9, 3.9, 2.0, 1.6),
            (-3.0, 3.9, 3.7, 2.4, 1.6),
            (-5.2, 2.8, 2.7, 2.0, 1.2),
        ],
        coat,
    );
    // Its bill: thick, and bent down at the end.
    h.hull(
        0.0,
        &[
            (-4.6, 1.7, 1.8, 1.7, 0.6),
            (-8.0, 1.25, 1.4, 1.5, 0.5),
            (-10.6, 0.5, 0.6, 0.7, 0.2),
        ],
        c::DARK_GREY,
    );
    // (Black on black: its eyes want a rim.)
    for side in [-1.0, 1.0] {
        h.cube(v(side * 3.45, 3.1, -3.2), v(0.6, 1.15, 1.15), c::LIGHT_GREY);
    }
    h.eyes(v(3.75, 3.1, -3.3), 0.85);
    let mut t = Model::default();
    t.hull(
        0.0,
        &[
            (-1.5, 1.8, 0.8, 0.0, 0.3),
            (5.0, 2.7, 0.55, 0.0, 0.25),
            (9.0, 2.3, 0.4, 0.0, 0.2),
        ],
        sheen,
    );
    bird(Bird {
        body: b,
        head: (v(0.0, 12.4, -7.0), h),
        tail: (v(0.0, 9.4, 9.5), t),
        wing: (v(4.3, 11.2, -4.0), 18.0, 9.5, [coat, c::DARK_BLUE, sheen]),
        leg: (v(1.9, 4.8, 0.0), 0.75, c::DARK_GREY, false),
        size: 0.62,
        top: 12.0,
    })
}

/// White, with long grey wings black at the tips; `variant` 1 a young one,
/// speckled brown all over.
pub(super) fn gull(variant: u8) -> Shape {
    let young = variant == 1;
    let (coat, back, tip) = if young {
        (c::TAN, c::DARK_TAN, c::BROWN)
    } else {
        (c::WHITE, c::LIGHT_GREY, c::BLACK)
    };
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-9.0, 3.2, 3.2, 10.0, 1.3),
            (-5.0, 4.9, 4.7, 9.2, 2.0),
            (2.0, 4.9, 4.4, 9.0, 2.0),
            (8.0, 3.1, 2.7, 9.8, 1.2),
            (11.0, 1.9, 1.4, 10.4, 0.6),
        ],
        coat,
    );
    // Grey between its wings.
    b.hull(
        0.0,
        &[
            (-4.5, 3.0, 0.9, 13.2, 0.4),
            (2.0, 3.3, 0.9, 12.9, 0.4),
            (7.5, 2.0, 0.8, 12.0, 0.4),
        ],
        back,
    );
    b.studs(&[(-1.0, 13.9)], 0.0, 1.7, back);
    if young {
        for (k, z) in [-7.0f32, -4.0, -1.0, 2.0, 5.0].into_iter().enumerate() {
            for side in [-1.0, 1.0] {
                let y = 7.6 + 1.5 * (k % 2) as f32;
                b.cube(v(side * 4.4, y, z), v(0.8, 0.8, 0.9), c::BROWN);
            }
        }
    }
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            (3.2, 2.6, 3.0, 0.2, 1.1),
            (0.5, 3.6, 3.9, 2.4, 1.6),
            (-3.0, 3.6, 3.5, 3.2, 1.6),
            (-5.4, 2.4, 2.4, 2.8, 1.1),
        ],
        coat,
    );
    // Its beak, hooked at the end, with a red spot under it.
    let beak = if young { c::DARK_GREY } else { c::YELLOW };
    h.hull(
        0.0,
        &[
            (-4.8, 1.3, 1.3, 2.4, 0.5),
            (-8.6, 1.05, 1.15, 2.2, 0.4),
            (-10.6, 0.5, 0.8, 1.4, 0.2),
        ],
        beak,
    );
    if young {
        for side in [-1.0, 1.0] {
            h.cube(v(side * 3.2, 1.6, -0.5), v(0.6, 0.8, 0.9), c::BROWN);
        }
    } else {
        h.cube(v(0.0, 1.2, -8.8), v(0.95, 0.5, 0.7), c::RED);
    }
    h.eyes(v(3.3, 4.1, -3.4), 0.8);
    let mut t = Model::default();
    t.hull(
        0.0,
        &[
            (-1.5, 1.8, 0.8, 0.0, 0.3),
            (4.0, 2.8, 0.55, 0.0, 0.25),
            (7.0, 2.6, 0.4, 0.0, 0.2),
        ],
        if young { c::BROWN } else { coat },
    );
    let legs = if young { c::DARK_TAN } else { c::YELLOW };
    bird(Bird {
        body: b,
        head: (v(0.0, 13.0, -7.6), h),
        tail: (v(0.0, 10.4, 10.0), t),
        wing: (v(4.5, 12.0, -4.5), 25.0, 9.0, [back, back, tip]),
        leg: (v(2.0, 5.4, 0.0), 0.7, legs, true),
        size: 0.72,
        top: 15.0,
    })
}
