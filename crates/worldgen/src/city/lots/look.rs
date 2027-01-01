//! What stands on a lot: its bodies, how high, and how it looks.

use super::*;

/// What a part of a building is made like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Make {
    Storeys(i64),
    /// Five courses of wall.
    Cottage,
    /// So many courses of wall, a gate and a band of windows under the roof.
    Hall(i64),
}

/// A part of a building, facing low z.
#[derive(Clone, Copy, Debug)]
pub(super) struct Body {
    pub(super) x: i64,
    pub(super) z: i64,
    pub(super) w: i64,
    pub(super) d: i64,
    /// Over the lot's ground.
    pub(super) up: i64,
    pub(super) make: Make,
    pub(super) look: Look,
    /// A pitched roof's colour; else it's flat.
    pub(super) gable: Option<Colour>,
    pub(super) door: Door,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Door {
    None,
    Plain,
    /// With a shop window either side and a striped awning over it.
    Shop(Colour),
    /// And balconies up the front.
    Balconies,
}

impl Body {
    /// How high its walls (with the deck over them) are.
    pub(super) fn walls(&self) -> i64 {
        match self.make {
            Make::Storeys(n) => n * STOREY,
            Make::Cottage => 5 * COURSE,
            Make::Hall(n) => n * COURSE + 2 * PLATE,
        }
    }

    /// How high it is with its roof.
    fn height(&self) -> i64 {
        self.walls()
            + match self.gable {
                Some(_) => (self.d - 2) / 2 * COURSE + PLATE,
                None if matches!(self.make, Make::Hall(_)) => 2 * COURSE,
                None => COURSE,
            }
    }
}

/// A box of a city as seen from afar, in units.
#[derive(Clone, Copy, Debug)]
pub struct Mass {
    pub min: I64Vec3,
    pub max: I64Vec3,
    pub wall: Colour,
    pub roof: Colour,
}

/// Cut a block into lots and settle what's on each. `u` is how far into the
/// city it is, `core` how much of a centre; `front` gives the ground's
/// height by side `k` of the block (low z, high z, low x, high x) at a place
/// along it.
pub fn divide(
    site: Site,
    at: Rect,
    u: f64,
    core: f64,
    coast: bool,
    h: u64,
    front: impl Fn(usize, i64) -> i64,
) -> Vec<Lot> {
    let seed = site.seed;
    let (cx, cz) = at.middle();
    let works = region::works(seed, (cx * STUD) as f64, (cz * STUD) as f64);
    // What there is, and how wide lots for it are.
    let harbour = coast && u > 0.03 && chance(h, 30, 60);
    let (kinds, wide): (&[What], (i64, i64)) = if harbour {
        (&[What::Yard, What::Yard, What::Works], (28, 45))
    } else if works && u > 0.02 && core < 0.3 {
        (
            &[
                What::Works,
                What::Works,
                What::Works,
                What::Yard,
                What::Parking,
            ],
            (26, 45),
        )
    } else if core > 0.5 {
        (&[What::Tower], (28, 46))
    } else if core > 0.3 {
        match rnd(h, 31) % 10 {
            0..3 => (&[What::Tower, What::Offices], (26, 38)),
            _ => (&[What::Offices], (20, 34)),
        }
    } else if u > 0.075 {
        match rnd(h, 31) % 100 {
            0..12 => (&[What::Flats], (36, 53)),
            12..45 => (&[What::Offices, What::Offices, What::Shop], (18, 30)),
            45..70 => (&[What::Shop, What::Shop, What::Offices], (14, 24)),
            70..92 => (&[What::Terrace], (10, 14)),
            _ => (&[What::Church, What::Parking, What::Offices], (22, 30)),
        }
    } else if u > 0.045 {
        match rnd(h, 31) % 100 {
            0..45 => (&[What::Terrace], (10, 14)),
            45..60 => (&[What::Shop, What::Shop, What::Parking], (16, 24)),
            60..68 => (&[What::Flats], (36, 53)),
            _ => (&[What::House], (20, 27)),
        }
    } else {
        (&[What::House], (21, 31))
    };
    let mut out = Vec::new();
    // Rows along the longer sides, or one if it's not deep enough for two.
    let along_x = at.w >= at.d;
    let deep = at.w.min(at.d);
    let rows: Vec<(usize, i64, i64)> = if deep >= 40 {
        let half = deep / 4 * 2;
        vec![(0, 0, half), (1, half, deep - half)]
    } else {
        vec![((rnd(h, 32) % 2) as usize, 0, deep)]
    };
    for (row, from, depth) in rows {
        let len = at.w.max(at.d);
        let hr = rnd(h, 33 + row as u64);
        let n = (len / range(hr, 0, wide.0, wide.1)).max(1);
        // Even widths, a little unlike each other.
        let cut = |k: i64| match k {
            0 => 0,
            k if k == n => len,
            k => {
                let by = if wide.0 >= 12 {
                    range(hr, k as u64, -1, 2) * 2
                } else {
                    0
                };
                len * k / n / 2 * 2 + by
            }
        };
        for k in 0..n {
            let (a, b) = (cut(k), cut(k + 1));
            let rect = if along_x {
                Rect {
                    x: at.x + a,
                    z: at.z + from,
                    w: b - a,
                    d: depth,
                }
            } else {
                Rect {
                    x: at.x + from,
                    z: at.z + a,
                    w: depth,
                    d: b - a,
                }
            };
            let side = row + if along_x { 0 } else { 2 };
            let mid = (a + b) / 2 + if along_x { at.x } else { at.z };
            let hl = rnd(hr, 100 + k as u64);
            let what = fit(pick(hl, 1, kinds), b - a, depth, side);
            // A bank here and there among the offices.
            let bank = !site.below && core > 0.2 && side == 0 && b - a >= 22 && depth >= 24;
            let what = if bank && chance(hl, 2, 3) {
                What::Bank
            } else {
                what
            };
            out.push(Lot {
                at: rect,
                turn: [0, 2, 1, 3][side],
                y: front(side, mid),
                what,
                storeys: if site.below {
                    // (There's a roof over it all.)
                    storeys(what, core, u, hl).min(below::STOREYS)
                } else {
                    storeys(what, core, u, hl)
                },
                look: look(seed, rect, what, hl),
                below: site.below,
                hash: hl,
            });
        }
    }
    out
}

/// What's to be built instead of `what` where there isn't the room.
fn fit(what: What, w: i64, d: i64, side: usize) -> What {
    match what {
        What::Tower if w < 18 || d < 18 => What::Offices,
        What::Flats if w < 24 || d < 20 => What::Offices,
        What::Works if w < 18 || d < 18 => What::Shop,
        What::Yard if w < 12 => What::Shop,
        What::House if w < 14 || d < 18 => What::Terrace,
        What::Church if w < 22 || d < 22 || side == 3 => What::Shop,
        What::Terrace if w > 18 => What::Shop,
        w => w,
    }
}

pub(super) fn storeys(what: What, core: f64, u: f64, h: u64) -> i64 {
    match what {
        What::Tower => {
            let most = (6.0 + 24.0 * (core - 0.25).max(0.0) / 0.75) as i64;
            range(h, 3, most / 2, most + 1).max(5)
        }
        What::Offices => range(h, 3, 2, 4) + (core * 8.0) as i64 + (u * 6.0) as i64,
        What::Flats => range(h, 3, 5, 9) + (core * 6.0) as i64,
        What::Shop => range(h, 3, 1, 4),
        What::Terrace => range(h, 3, 2, 4),
        What::House => range(h, 3, 1, 3),
        _ => 1,
    }
}

/// The colours of a building: each part of town has its own few.
pub(super) fn look(seed: u64, at: Rect, what: What, h: u64) -> Look {
    const BRICKS: &[Colour] = &[
        colour::RED,
        colour::DARK_RED,
        colour::REDDISH_BROWN,
        colour::TAN,
        colour::DARK_TAN,
        colour::CREAM,
    ];
    const PALE: &[Colour] = &[
        colour::WHITE,
        colour::CREAM,
        colour::LIGHT_GREY,
        colour::TAN,
        colour::SAND_GREEN,
        colour::MEDIUM_BLUE,
    ];
    const BRIGHT: &[Colour] = &[
        colour::CORAL,
        colour::YELLOW,
        colour::MEDIUM_BLUE,
        colour::CREAM,
        colour::SAND_GREEN,
        colour::ORANGE,
        colour::WHITE,
        colour::LAVENDER,
    ];
    const HIGH: &[Colour] = &[
        colour::WHITE,
        colour::LIGHT_GREY,
        colour::DARK_GREY,
        colour::TAN,
        colour::DARK_BLUE,
        colour::BLACK,
        colour::CREAM,
        colour::SAND_GREEN,
        colour::REDDISH_BROWN,
    ];
    let quarter = hash2(seed ^ LOOK_SALT, at.x.div_euclid(300), at.z.div_euclid(300));
    let walls = match (what, quarter % 3) {
        (What::Tower, _) => HIGH,
        (What::Works | What::Yard, _) => &[
            colour::LIGHT_GREY,
            colour::REDDISH_BROWN,
            colour::DARK_RED,
            colour::SAND_GREEN,
            colour::WHITE,
            colour::MEDIUM_BLUE,
        ],
        (_, 0) => BRICKS,
        (_, 1) => PALE,
        _ => BRIGHT,
    };
    let wall = pick(h, 4, walls);
    let face = match (what, rnd(h, 5) % 10) {
        (What::Tower, 0..4) => Face::Curtain,
        (What::Tower, 4..8) => Face::Ribbon,
        (What::Offices, 0..2) => Face::Curtain,
        (What::Offices, 2..5) => Face::Ribbon,
        (What::Offices, 5..7) | (What::Flats | What::Tower, _) => Face::Wide,
        _ => Face::Pairs,
    };
    let glass = match face {
        Face::Curtain => pick(
            h,
            6,
            &[
                colour::BLUE_GLASS,
                colour::TEAL_GLASS,
                colour::BLUE_GLASS,
                colour::GLASS,
            ],
        ),
        _ => pick(h, 6, &[colour::GLASS, colour::GLASS, colour::BLUE_GLASS]),
    };
    let trims = [
        colour::WHITE,
        colour::DARK_GREY,
        colour::BLACK,
        colour::DARK_BLUE,
    ];
    let trim = pick(h, 7, &trims);
    Look {
        wall,
        glass,
        // (Not all of one colour, or it's hard to make out.)
        trim: if trim == wall {
            colour::LIGHT_GREY
        } else {
            trim
        },
        face,
    }
}

/// Roofs of houses.
const ROOFS: &[Colour] = &[
    colour::RED,
    colour::DARK_RED,
    colour::DARK_GREY,
    colour::REDDISH_BROWN,
    colour::DARK_BLUE,
    colour::DARK_GREEN,
];

/// Colours of what's sold and shipped.
pub(super) const LOUD: &[Colour] = &[
    colour::RED,
    colour::BLUE,
    colour::ORANGE,
    colour::DARK_GREEN,
    colour::YELLOW,
    colour::TEAL,
    colour::WHITE,
    colour::DARK_BLUE,
];

impl Lot {
    /// Its width along the street and its depth.
    pub fn size(&self) -> (i64, i64) {
        if self.turn.is_multiple_of(2) {
            (self.at.w, self.at.d)
        } else {
            (self.at.d, self.at.w)
        }
    }

    /// Where a box at (x, z) on it, `w` by `d`, lies in the world.
    pub(super) fn placed(&self, (x, z): (i64, i64), (w, d): (i64, i64)) -> Rect {
        let (lw, ld) = self.size();
        let (x, z, w, d) = match self.turn {
            0 => (x, z, w, d),
            1 => (z, lw - x - w, d, w),
            2 => (lw - x - w, ld - z - d, w, d),
            _ => (ld - z - d, x, d, w),
        };
        Rect {
            x: self.at.x + x,
            z: self.at.z + z,
            w,
            d,
        }
    }

    /// What its bare ground is seen as from afar.
    pub fn floor(&self) -> Colour {
        match self.what {
            What::House | What::Terrace | What::Flats | What::Church => colour::TURF,
            What::Parking => colour::ASPHALT,
            _ => colour::LIGHT_GREY,
        }
    }

    /// The parts of what's built on it.
    pub(super) fn bodies(&self) -> Vec<Body> {
        let (w, d) = self.size();
        let h = self.hash;
        let plain = Body {
            x: 0,
            z: 0,
            w,
            d,
            up: 0,
            make: Make::Storeys(self.storeys),
            look: self.look,
            gable: None,
            door: Door::Plain,
        };
        match self.what {
            What::Tower => self.tower(plain),
            What::Offices => {
                let deep = (d - range(h, 10, 2, 7)).clamp(10, 28);
                let shop = self.storeys > 1 && chance(h, 11, 45);
                let mut front = Body { d: deep, ..plain };
                if shop {
                    front.z = 2;
                    front.d = (deep - 2).max(10);
                    front.door = Door::Shop(pick(h, 12, LOUD));
                }
                let mut out = vec![front];
                // The top storey set back, now and then.
                if self.storeys >= 4 && w >= 14 && front.d >= 14 && chance(h, 13, 35) {
                    out[0].make = Make::Storeys(self.storeys - 1);
                    out.push(Body {
                        x: 2,
                        z: front.z + 2,
                        w: w - 4,
                        d: front.d - 4,
                        up: (self.storeys - 1) * STOREY,
                        make: Make::Storeys(1),
                        door: Door::None,
                        ..front
                    });
                }
                out
            }
            What::Shop => vec![Body {
                z: 2,
                d: (d - 2 - range(h, 10, 1, 6)).clamp(8, 20),
                door: Door::Shop(pick(h, 12, LOUD)),
                ..plain
            }],
            What::Terrace => vec![Body {
                z: 3,
                d: (d - 8).clamp(8, 14) / 2 * 2,
                gable: Some(pick(h, 14, ROOFS)),
                ..plain
            }],
            What::House => {
                let bw = pick(h, 10, &[12, 14, 16]).min(w - 4);
                let bd = pick(h, 11, &[10, 12]);
                let free = w - bw;
                vec![Body {
                    // To one side, if there's room for a drive by it.
                    x: if free >= 8 { 2 } else { free / 2 },
                    z: range(h, 13, 4, 8).min(d - bd - 2),
                    w: bw,
                    d: bd,
                    make: if self.storeys > 1 {
                        Make::Storeys(2)
                    } else {
                        Make::Cottage
                    },
                    gable: Some(pick(h, 14, ROOFS)),
                    ..plain
                }]
            }
            What::Flats => vec![Body {
                x: 3,
                z: 5,
                w: (w - 6) / 2 * 2,
                d: (d - 8).clamp(12, 16),
                door: Door::Balconies,
                ..plain
            }],
            What::Works => {
                let bw = if w >= 26 { w - 7 } else { w - 2 };
                vec![Body {
                    x: 1,
                    z: 3,
                    w: bw,
                    d: (d - 4).min(30),
                    make: Make::Hall(range(h, 10, 9, 14)),
                    ..plain
                }]
            }
            What::Church => vec![Body {
                x: 10,
                z: 6,
                w: (w - 11).min(18),
                d: 12,
                make: Make::Hall(8),
                look: Look {
                    wall: pick(h, 10, &[colour::WHITE, colour::LIGHT_GREY, colour::TAN]),
                    ..self.look
                },
                gable: Some(pick(h, 14, ROOFS)),
                ..plain
            }],
            // (Drawn from afar; its bricks are the town's bank's.)
            What::Bank => vec![Body {
                x: (w - 20) / 2,
                z: 2,
                w: 20,
                d: 20,
                make: Make::Storeys(2),
                look: Look {
                    wall: colour::WHITE,
                    glass: colour::GLASS,
                    trim: colour::GOLD,
                    face: Face::Pairs,
                },
                ..plain
            }],
            What::Yard | What::Parking => Vec::new(),
        }
    }

    fn tower(&self, plain: Body) -> Vec<Body> {
        let (w, d) = self.size();
        let h = self.hash;
        let n = self.storeys;
        let inset = |b: Body, by: i64, up: i64, n: i64| Body {
            x: b.x + by,
            z: b.z + by,
            w: b.w - 2 * by,
            d: b.d - 2 * by,
            up,
            make: Make::Storeys(n),
            door: Door::None,
            ..b
        };
        // No thicker than this, or its floors are a waste of bricks.
        let slim = |mut b: Body, most: i64| {
            let (ew, ed) = ((b.w - most).max(0), (b.d - most).max(0));
            (b.x, b.w) = (b.x + ew / 2, b.w - ew);
            (b.z, b.d) = (b.z + ed / 2, b.d - ed);
            b
        };
        match rnd(h, 10) % 4 {
            // Straight up from a paved forecourt.
            0 => vec![Body {
                door: Door::Plain,
                ..slim(inset(plain, 2, 0, n), 30)
            }],
            // Stepping in as it goes up.
            1 | 2 if n >= 6 && w.min(d) >= 22 => {
                let foot = Body {
                    door: Door::Plain,
                    ..slim(inset(plain, 1, 0, 0), 36)
                };
                let (a, b) = ((n * 2 / 5).max(1), (n * 7 / 10).max(2));
                let mut out = vec![Body {
                    make: Make::Storeys(a),
                    ..foot
                }];
                out.push(inset(foot, 2, a * STOREY, b - a));
                let mid = out[1];
                out.push(inset(mid, 2, b * STOREY, n - b));
                out
            }
            // A slab on two storeys of shops.
            _ => {
                let foot = Body {
                    z: 2,
                    d: (d - 3).min(34),
                    make: Make::Storeys(2),
                    door: Door::Shop(pick(h, 12, LOUD)),
                    look: Look {
                        face: Face::Pairs,
                        wall: pick(h, 15, &[colour::LIGHT_GREY, colour::TAN, colour::WHITE]),
                        ..plain.look
                    },
                    ..plain
                };
                let mut shaft = slim(inset(foot, 2, 2 * STOREY, (n - 2).max(2)), 28);
                shaft.look = plain.look;
                vec![foot, shaft]
            }
        }
    }

    /// The boxes it's seen as from afar.
    pub fn masses(&self, mut f: impl FnMut(Mass)) {
        let mut put = |x: i64, z: i64, w: i64, d: i64, up: (i64, i64), wall, roof| {
            let r = self.placed((x, z), (w, d));
            f(Mass {
                min: I64Vec3::new(r.x * STUD, self.y + up.0, r.z * STUD),
                max: I64Vec3::new((r.x + r.w) * STUD, self.y + up.1, (r.z + r.d) * STUD),
                wall,
                roof,
            });
        };
        for b in self.bodies() {
            let wall = match b.look.face {
                Face::Curtain => b.look.glass,
                _ => b.look.wall,
            };
            let top = b.up + b.walls();
            let Some(roof) = b.gable else {
                put(
                    b.x,
                    b.z,
                    b.w,
                    b.d,
                    (b.up, b.up + b.height()),
                    wall,
                    b.look.trim,
                );
                continue;
            };
            // Half way up the slopes, and the ridge.
            let rise = b.height() - b.walls();
            put(b.x, b.z, b.w, b.d, (b.up, top + rise / 3), wall, roof);
            let q = b.d / 4;
            put(
                b.x,
                b.z + q,
                b.w,
                b.d - 2 * q,
                (top, top + rise * 4 / 5),
                roof,
                roof,
            );
        }
        match self.what {
            What::Yard => {
                for (x, z, colours) in self.stacks() {
                    let top = colours.len() as i64 * CRATE * COURSE;
                    let c = *colours.last().expect("one at least");
                    put(x, z, 4, 8, (0, top), colours[0], c);
                }
                if let Some((x, z, c)) = self.crane() {
                    put(x, z, 12, 24, (CRANE, CRANE + 2 * COURSE), c, c);
                }
            }
            What::Works => {
                if let Some((x, z, n)) = self.chimney() {
                    put(
                        x,
                        z,
                        2,
                        2,
                        (0, n * COURSE),
                        colour::REDDISH_BROWN,
                        colour::WHITE,
                    );
                }
            }
            What::Church => {
                let c = self.bodies()[0].look.wall;
                put(1, 7, 8, 8, (0, STEEPLE * COURSE), c, colour::DARK_GREY);
            }
            _ => {}
        }
    }

    /// How high anything on it reaches, at most.
    pub fn top(&self) -> i64 {
        let mut top = self.y + 10 * COURSE;
        self.masses(|m| top = top.max(m.max.y));
        // What's on the roofs, a mast at most.
        top + if self.what == What::Tower {
            26 * COURSE
        } else {
            10 * COURSE
        }
    }

    /// The bank's corner, as the digs under it go by.
    pub fn vault(&self) -> Option<I64Vec3> {
        (self.what == What::Bank).then(|| {
            let b = self.bodies()[0];
            I64Vec3::new((self.at.x + b.x) * STUD, self.y, (self.at.z + b.z) * STUD)
        })
    }

    /// Where stacks of containers stand, each four studs by eight, and their
    /// colours from the ground up.
    pub(super) fn stacks(&self) -> Vec<(i64, i64, Vec<Colour>)> {
        let (w, d) = self.size();
        let crane = self.crane();
        let mut out = Vec::new();
        // In twos, with room to drive between.
        for j in 0..(d - 1) / 10 {
            for i in 0..(w - 1) / 10 {
                for k in 0..2 {
                    let (x, z) = (1 + 10 * i + 4 * k, 1 + 10 * j);
                    let h = rnd(self.hash, (400 + 40 * j + 2 * i + k) as u64);
                    let under = crane.is_some_and(|(cx, cz, _)| {
                        x + 4 > cx && x < cx + 12 && z + 8 > cz && z < cz + 24
                    });
                    if x + 4 > w || z + 8 > d || under || chance(h, 0, 30) {
                        continue;
                    }
                    let n = range(h, 1, 1, 4);
                    out.push((x, z, (0..n).map(|n| pick(h, 2 + n as u64, LOUD)).collect()));
                }
            }
        }
        out
    }

    pub(super) fn crane(&self) -> Option<(i64, i64, Colour)> {
        let (w, d) = self.size();
        (self.what == What::Yard && w >= 26 && d >= 26 && chance(self.hash, 20, 70)).then(|| {
            let c = pick(
                self.hash,
                21,
                &[colour::YELLOW, colour::RED, colour::ORANGE],
            );
            (w - 13, 1, c)
        })
    }

    /// Where the works' chimney stands and how many courses high.
    pub(super) fn chimney(&self) -> Option<(i64, i64, i64)> {
        let (w, _) = self.size();
        let there = self.what == What::Works && w >= 26 && chance(self.hash, 20, 65);
        there.then(|| (w - 4, 6, range(self.hash, 21, 18, 31)))
    }
}
