//! Cats, small and big.

use super::*;

pub(super) fn cat(variant: u8) -> Shape {
    let (coat, marks, pale) = match variant {
        1 => (c::GOLD, c::BLACK, c::CREAM),
        2 => (c::SANDSTONE, c::DARK_TAN, c::CREAM),
        _ => (c::DARK_TAN, c::BROWN, c::TAN),
    };
    let coat = if variant == 1 { c::TAN } else { coat };
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-9.5, 2.8, 3.2, 11.0, 1.2),
            (-7.0, 3.8, 4.1, 10.8, 1.6),
            (0.0, 3.6, 3.8, 10.8, 1.6),
            (6.0, 3.8, 4.0, 10.8, 1.6),
            (9.0, 2.6, 2.9, 10.8, 1.2),
        ],
        coat,
    );
    b.hull(
        0.0,
        &[(-9.9, 2.0, 2.4, 10.2, 0.8), (-7.0, 2.8, 2.6, 8.7, 0.8)],
        pale,
    );
    if variant == 1 {
        // Spots, in rows down its sides and along its back.
        for z in [-6.0f32, -2.5, 1.0, 4.5] {
            for side in [-1.0, 1.0] {
                b.cube(v(side * 3.45, 12.4, z), v(0.45, 0.9, 1.0), marks);
                b.cube(v(side * 3.45, 9.6, z + 1.7), v(0.45, 0.8, 0.9), marks);
                b.cube(v(side * 1.3, 14.5, z + 1.6), v(0.6, 0.35, 0.9), marks);
            }
        }
    } else {
        for z in [-5.5f32, -1.8, 1.9, 5.6] {
            b.hull(
                0.0,
                &[
                    (z - 0.65, 4.05, 2.9, 12.2, 1.4),
                    (z + 0.65, 4.05, 2.9, 12.2, 1.4),
                ],
                marks,
            );
        }
    }
    b.studs(&[(-3.6, 14.7), (3.7, 14.7)], 0.0, 1.4, coat);
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            (2.5, 3.0, 3.2, -1.2, 1.2),
            (-0.5, 4.7, 4.2, 0.6, 1.7),
            (-5.0, 4.7, 4.0, 0.7, 1.7),
            (-6.8, 3.6, 3.0, 0.5, 1.4),
        ],
        coat,
    );
    h.hull(
        0.0,
        &[(-5.5, 2.5, 1.5, -1.3, 0.7), (-8.0, 1.9, 1.2, -1.2, 0.6)],
        pale,
    );
    h.cube(v(0.0, -0.3, -8.0), v(0.7, 0.5, 0.4), c::PINK);
    // Green eyes with a slit.
    for side in [-1.0, 1.0] {
        h.cube(v(side * 2.45, 1.3, -6.5), v(1.0, 0.95, 0.5), c::LIME);
        h.cube(v(side * 2.45, 1.3, -6.9), v(0.35, 0.85, 0.35), c::BLACK);
    }
    for x in [-1.4f32, 0.0, 1.4] {
        h.cube(v(x, 4.6, -3.4), v(0.4, 0.35, 1.7), marks);
    }
    h.ears(v(2.9, 4.6, -1.4), 1.7, 3.6, coat, c::PINK);
    let mut t = Model::default();
    let tip = 9.0;
    t.tube(
        &[
            (v(0.0, 0.0, -0.8), 1.0),
            (v(0.0, 0.2, 4.0), 1.15),
            (v(0.0, 1.2, tip), 1.15),
        ],
        coat,
    );
    t.tube(&[(v(0.0, 1.2, tip), 1.17), (v(0.0, 2.8, 12.0), 0.9)], marks);
    let l = Legs {
        x: 2.3,
        front: -6.6,
        back: 6.4,
        y: 8.6,
        w: 1.25,
        d: 1.4,
        coat,
        socks: coat,
        sock: 0.5,
        paw: 1.5,
    };
    beast(
        l,
        b,
        (v(0.0, 14.0, -8.6), h),
        (v(0.0, 13.0, 8.6), t),
        1.0,
        24.0,
    )
}

/// What's on a big cat's coat.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Marks {
    None,
    Stripes,
    /// Small, and all over.
    Spots,
    /// Rings with this colour in the middle.
    Rosettes(Colour),
}

/// A big cat's build and coat: all are one model, the size of a leopard.
pub(super) struct Cat {
    coat: Colour,
    pale: Colour,
    marks: Marks,
    dark: Colour,
    /// How stout its body and legs are, how long its legs, how large its
    /// head, all of a leopard's.
    stout: f32,
    legs: f32,
    head: f32,
    /// How long and how thick its tail is, and the end of it.
    tail: (f32, f32),
    tip: Colour,
    mane: Option<(Colour, Colour)>,
    /// Black from its eyes down to its mouth.
    tears: bool,
    /// How large it's drawn.
    size: f64,
}

pub(super) const LEOPARD: Cat = Cat {
    coat: c::TAN,
    pale: c::CREAM,
    marks: Marks::Rosettes(c::GOLD),
    dark: c::BLACK,
    stout: 1.0,
    legs: 1.0,
    head: 1.0,
    tail: (22.0, 1.5),
    tip: c::BLACK,
    mane: None,
    tears: false,
    size: 1.0,
};
/// Stockier than a leopard, with larger rosettes.
pub(super) const JAGUAR: Cat = Cat {
    coat: c::GOLD,
    marks: Marks::Rosettes(c::ORANGE),
    stout: 1.18,
    legs: 0.9,
    head: 1.12,
    tail: (17.0, 1.6),
    ..LEOPARD
};
/// One of those, black, and its rosettes only just there.
pub(super) const PANTHER: Cat = Cat {
    coat: c::BLACK,
    pale: c::BLACK,
    marks: Marks::Rosettes(c::BLACK),
    dark: c::OBSIDIAN,
    ..LEOPARD
};
pub(super) const COUGAR: Cat = Cat {
    coat: c::TAN,
    pale: c::CREAM,
    marks: Marks::None,
    dark: c::BROWN,
    head: 0.92,
    tail: (22.0, 1.7),
    tip: c::BROWN,
    ..LEOPARD
};
/// Short in the leg, and a tail as long as the rest of it.
pub(super) const SNOW_LEOPARD: Cat = Cat {
    coat: c::LIGHT_GREY,
    pale: c::WHITE,
    marks: Marks::Rosettes(c::LIGHT_GREY),
    dark: c::DARK_GREY,
    stout: 1.05,
    legs: 0.84,
    tail: (29.0, 2.7),
    tip: c::DARK_GREY,
    size: 0.95,
    ..LEOPARD
};
pub(super) const CHEETAH: Cat = Cat {
    coat: c::GOLD,
    marks: Marks::Spots,
    stout: 0.78,
    legs: 1.3,
    head: 0.78,
    tail: (21.0, 1.4),
    tears: true,
    ..LEOPARD
};
pub(super) const LIONESS: Cat = Cat {
    coat: c::TAN,
    pale: c::CREAM,
    marks: Marks::None,
    dark: c::BROWN,
    stout: 1.05,
    legs: 1.05,
    head: 1.08,
    tail: (19.0, 1.2),
    tip: c::BROWN,
    size: 1.2,
    ..LEOPARD
};
pub(super) const LION: Cat = Cat {
    stout: 1.12,
    mane: Some((c::REDDISH_BROWN, c::BROWN)),
    size: 1.25,
    ..LIONESS
};
pub(super) const TIGER: Cat = Cat {
    coat: c::ORANGE,
    pale: c::WHITE,
    marks: Marks::Stripes,
    stout: 1.14,
    head: 1.14,
    tail: (20.0, 1.8),
    size: 1.25,
    ..LEOPARD
};

/// A big cat's body: deep in the chest, slim behind it.
struct Trunk {
    /// How stout it is, and how high its middle.
    w: f32,
    mid: f32,
}

impl Trunk {
    fn ring(&self, z: f32, x: f32, h: f32, y: f32) -> Ring {
        let w = self.w;
        (z, x * w, h * w, self.mid + y, 0.42 * x * w)
    }

    /// How far out its side is at `z`.
    fn side(&self, z: f32) -> f32 {
        let (a, b) = if z < -4.0 { (5.7, 5.4) } else { (5.4, 4.9) };
        let t = if z < -4.0 {
            (z + 12.0) / 8.0
        } else {
            (z + 4.0) / 9.0
        };
        let end = if z > 5.0 {
            4.9 + 0.7 * ((z - 5.0) / 6.0).min(1.0)
        } else {
            a + (b - a) * t.clamp(0.0, 1.0)
        };
        end * self.w
    }

    /// And how high its back.
    fn back(&self, z: f32) -> f32 {
        self.mid + if z < 0.0 { 0.7 } else { 1.1 } + 1.02 * self.side(z)
    }
}

fn body(cat: &Cat, trunk: &Trunk) -> Model {
    let (coat, pale) = (cat.coat, cat.pale);
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            trunk.ring(-16.0, 4.0, 4.4, 1.2),
            trunk.ring(-12.0, 5.7, 6.1, 0.7),
            trunk.ring(-4.0, 5.4, 5.5, 0.6),
            trunk.ring(5.0, 4.9, 4.9, 1.2),
            trunk.ring(11.0, 5.6, 5.6, 1.0),
            trunk.ring(15.5, 3.7, 4.0, 1.0),
        ],
        coat,
    );
    b.hull(
        0.0,
        &[
            trunk.ring(-16.6, 2.8, 3.2, 0.4),
            trunk.ring(-12.0, 4.0, 2.2, -4.1),
            trunk.ring(-3.0, 3.8, 1.6, -3.6),
            trunk.ring(8.0, 3.2, 1.6, -2.8),
        ],
        pale,
    );
    mark(&mut b, cat, trunk);
    b.studs(
        &[
            (-8.0, trunk.back(-8.0) + 0.6),
            (0.0, trunk.back(0.0) + 0.6),
            (8.0, trunk.back(8.0) + 0.6),
        ],
        0.0,
        1.9,
        coat,
    );
    b
}

/// Its stripes, spots or rosettes.
fn mark(b: &mut Model, cat: &Cat, trunk: &Trunk) {
    let dark = cat.dark;
    match cat.marks {
        Marks::None => {}
        Marks::Stripes => {
            // Over its back and down its sides, thinner lower down.
            for (k, z) in [-12.0f32, -8.0, -4.0, 0.0, 4.0, 8.0, 12.0]
                .into_iter()
                .enumerate()
            {
                let (x, y) = (trunk.side(z), trunk.back(z));
                b.cube(v(0.0, y - 0.1, z), v(0.55 * x, 0.45, 0.85), dark);
                for s in [-1.0, 1.0] {
                    let low = if k % 2 == 0 { 3.4 } else { 2.3 } * trunk.w;
                    b.hull(
                        s * x,
                        &[
                            (
                                z - 0.8,
                                0.35,
                                low,
                                trunk.mid + 2.4 * trunk.w - 0.5 * low + 0.6,
                                0.15,
                            ),
                            (
                                z + 0.8,
                                0.35,
                                low,
                                trunk.mid + 2.4 * trunk.w - 0.5 * low + 0.6,
                                0.15,
                            ),
                        ],
                        dark,
                    );
                }
            }
        }
        Marks::Spots | Marks::Rosettes(_) => {
            // In rows, each half a step on from the one over it.
            let (step, r) = match cat.marks {
                Marks::Spots => (3.0, 0.62),
                _ => (4.6, 1.25),
            };
            // (Flat on it, each as wide as its body is there: as blocks
            // they'd be more than all the rest of it.)
            let mut spot = |s: f32, y: f32, z: f32, r: f32, out: f32, colour: Colour| {
                let p = |y: f32, z: f32| v(s * (trunk.side(z) + out), y, z);
                let mut q = [
                    p(y - r, z + r),
                    p(y - r, z - r),
                    p(y + r, z - r),
                    p(y + r, z + r),
                ];
                if s < 0.0 {
                    q.reverse();
                }
                b.quad(q, colour);
            };
            for k in 0..(25.5 / step) as usize {
                let z = -12.0 + step * k as f32;
                for (row, up) in [2.4f32, -0.4, -2.8].into_iter().enumerate() {
                    let z = z + if row % 2 == 1 { 0.5 * step } else { 0.0 };
                    for s in [-1.0, 1.0] {
                        let y = trunk.mid + 0.8 + up * trunk.w;
                        spot(s, y, z, r, 0.2, dark);
                        if let Marks::Rosettes(inside) = cat.marks {
                            spot(s, y, z, 0.5 * r, 0.32, inside);
                        }
                    }
                }
            }
            for k in 0..(25.5 / step) as usize {
                for s in [-1.0, 1.0] {
                    let z = -12.0 + step * (k as f32 + 0.2 + 0.2 * s);
                    b.cube(
                        v(s * 0.36 * trunk.side(z), trunk.back(z) - 0.15, z),
                        v(0.8 * r, 0.4, 0.8 * r),
                        dark,
                    );
                }
            }
        }
    }
}

/// Its head: round, with a short broad muzzle.
fn head(cat: &Cat) -> Model {
    let (coat, pale, dark) = (cat.coat, cat.pale, cat.dark);
    let q = cat.head;
    let ring = |z: f32, x: f32, h: f32, y: f32| (z * q, x * q, h * q, y * q, 0.4 * x * q);
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            ring(5.0, 4.2, 4.6, -2.0),
            ring(0.0, 5.4, 5.2, 0.2),
            ring(-5.0, 5.3, 4.8, 0.9),
            ring(-8.0, 4.2, 3.8, 0.6),
        ],
        coat,
    );
    h.hull(
        0.0,
        &[
            ring(-6.5, 3.4, 2.3, -1.7),
            ring(-11.0, 2.7, 1.9, -1.6),
            ring(-11.8, 2.0, 1.3, -1.6),
        ],
        pale,
    );
    h.hull(
        0.0,
        &[ring(-7.0, 1.7, 1.3, 0.9), ring(-11.4, 1.2, 0.8, 0.1)],
        coat,
    );
    let nose = if pale == c::BLACK {
        c::DARK_GREY
    } else {
        c::PINK
    };
    h.cube(v(0.0, -0.3, -11.8) * q, v(1.2, 0.75, 0.5) * q, nose);
    for s in [-1.0, 1.0] {
        let eye = v(s * 2.7, 1.9, -7.9) * q;
        h.cube(eye, v(1.05, 0.95, 0.5) * q, c::YELLOW);
        h.cube(eye - v(0.0, 0.0, 0.45) * q, v(0.45, 0.7, 0.3) * q, c::BLACK);
        if cat.tears {
            h.cube(v(s * 2.0, -0.4, -8.5) * q, v(0.35, 1.9, 0.9) * q, c::BLACK);
        }
        match cat.marks {
            Marks::Stripes => {
                for (y, z) in [(3.2f32, -2.0f32), (0.4, -3.0)] {
                    h.cube(v(s * 5.25, y, z) * q, v(0.35, 0.6, 2.0) * q, dark);
                }
                h.cube(v(s * 1.5, 5.3, -4.5) * q, v(0.45, 0.45, 2.0) * q, dark);
            }
            Marks::Spots | Marks::Rosettes(_) => {
                for (x, z) in [(1.2f32, -6.0f32), (2.4, -3.6)] {
                    h.cube(v(s * x, 5.2, z) * q, v(0.5, 0.5, 0.5) * q, dark);
                }
            }
            Marks::None => {}
        }
    }
    if let Some((fur, deep)) = cat.mane {
        mane(&mut h, fur, deep);
        h.round_ears(v(5.0, 7.0, -3.0), 1.9, coat, pale);
    } else {
        h.round_ears(v(3.9, 5.3, -2.0) * q, 2.0 * q, coat, pale);
    }
    h
}

/// A great ruff round its face, darker behind and below.
fn mane(h: &mut Model, fur: Colour, deep: Colour) {
    let ring = |z: f32, r: f32, y: f32| (z, r, r, y, 0.42 * r);
    h.hull(
        0.0,
        &[
            ring(-3.4, 6.9, 0.3),
            ring(-1.2, 8.8, 0.0),
            ring(2.0, 9.0, -0.6),
        ],
        fur,
    );
    h.hull(
        0.0,
        &[
            ring(1.8, 9.2, -1.3),
            ring(6.0, 8.2, -2.4),
            ring(9.5, 5.6, -3.0),
        ],
        deep,
    );
    h.hull(
        0.0,
        &[(-4.0, 3.4, 3.2, -6.6, 1.2), (3.0, 4.4, 4.2, -8.4, 1.6)],
        deep,
    );
}

/// Its tail curls up at the end.
fn tail(cat: &Cat) -> Model {
    let (coat, dark) = (cat.coat, cat.dark);
    let (long, thick) = cat.tail;
    let at = |t: f32| {
        v(
            0.0,
            7.5 * (t - 0.45).max(0.0).powi(2) * 0.3 * long / 6.0,
            long * t,
        )
    };
    let mut t = Model::default();
    t.tube(
        &[
            (at(-0.05), 0.9 * thick),
            (at(0.3), thick),
            (at(0.6), 1.05 * thick),
            (at(0.85), thick),
        ],
        coat,
    );
    let tuft = if cat.size > 1.1 && cat.marks == Marks::None {
        2.0
    } else {
        1.02
    };
    t.tube(
        &[(at(0.84), tuft * thick), (at(1.0), 0.6 * tuft * thick)],
        cat.tip,
    );
    if cat.marks != Marks::None {
        for k in 1..5 {
            let p = 0.17 * k as f32;
            t.tube(&[(at(p), 1.12 * thick), (at(p + 0.05), 1.12 * thick)], dark);
        }
    }
    t
}

pub(super) fn big_cat(cat: &Cat) -> Shape {
    let leg = 13.0 * cat.legs;
    let (w, mid) = (cat.stout, leg + 3.0);
    let trunk = Trunk { w, mid };
    let l = Legs {
        x: 3.4 * w,
        front: -10.5,
        back: 10.5,
        y: leg,
        w: 1.95 * w.max(0.85),
        d: 2.3 * w.max(0.85),
        coat: cat.coat,
        socks: if cat.marks == Marks::Stripes {
            cat.coat
        } else {
            cat.pale
        },
        sock: 0.55,
        paw: 1.4,
    };
    beast(
        l,
        body(cat, &trunk),
        (v(0.0, mid + 5.4 * w.max(0.9), -14.5), head(cat)),
        (v(0.0, mid + 2.6, 14.5), tail(cat)),
        cat.size,
        (mid + 5.4 + 9.0 * cat.head) as f64 * cat.size,
    )
}
