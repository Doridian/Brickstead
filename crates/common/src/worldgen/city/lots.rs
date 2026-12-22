//! What stands on a city's lots. A block of houses is two rows of lots back
//! to back, each facing its street. What a lot is for, how high it's built
//! and in which colours are settled when the block is planned (`divide`):
//! enough to draw it from far away (`Lot::masses`). Its bricks are laid when
//! it's come near (`build`), facing low z and then turned to the street.
//!
//! All in studs, but heights, which are in units.

use glam::I64Vec3;

use super::plan::{Rect, chance, pick, range, rnd};
use super::region;
use crate::colour;
use crate::shape::Colour;
use crate::worldgen::features::{Build, Piece};
use crate::worldgen::harbour::Frame;
use crate::worldgen::noise::hash2;
use crate::worldgen::towns::{self, STOREY, TILES};
use crate::worldgen::{COURSE, PLATE, STUD, WorldGen};

const LOOK_SALT: u64 = 0xc171_0000_0000_0096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Tower,
    /// Wall to wall with those beside it.
    Offices,
    Shop,
    /// One of a row of narrow houses.
    Terrace,
    /// In a garden of its own.
    House,
    /// A long block of flats on a lawn.
    Flats,
    /// A hall with chimneys or tanks.
    Works,
    /// Containers, and a crane where it's big enough.
    Yard,
    Church,
    Bank,
    Parking,
}

/// How a building's walls are glazed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    /// Windows two studs wide every four.
    Pairs,
    /// A band of glass right round each storey.
    Ribbon,
    /// Hardly anything but glass.
    Curtain,
    /// Windows three studs wide every six.
    Wide,
}

#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub wall: Colour,
    pub glass: Colour,
    pub trim: Colour,
    pub face: Face,
}

#[derive(Clone, Debug)]
pub struct Lot {
    pub at: Rect,
    /// Quarter turns from facing low z.
    pub turn: u8,
    /// The ground, all of it level.
    pub y: i64,
    pub what: What,
    storeys: i64,
    look: Look,
    hash: u64,
}

/// What a part of a building is made like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Make {
    Storeys(i64),
    /// Five courses of wall.
    Cottage,
    /// So many courses of wall, a gate and a band of windows under the roof.
    Hall(i64),
}

/// A part of a building, facing low z.
#[derive(Clone, Copy, Debug)]
struct Body {
    x: i64,
    z: i64,
    w: i64,
    d: i64,
    /// Over the lot's ground.
    up: i64,
    make: Make,
    look: Look,
    /// A pitched roof's colour; else it's flat.
    gable: Option<Colour>,
    door: Door,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Door {
    None,
    Plain,
    /// With a shop window either side and a striped awning over it.
    Shop(Colour),
    /// And balconies up the front.
    Balconies,
}

impl Body {
    /// How high its walls (with the deck over them) are.
    fn walls(&self) -> i64 {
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
    seed: u64,
    at: Rect,
    u: f64,
    core: f64,
    coast: bool,
    h: u64,
    front: impl Fn(usize, i64) -> i64,
) -> Vec<Lot> {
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
        (&[What::Tower], (24, 38))
    } else if core > 0.3 {
        match rnd(h, 31) % 10 {
            0..3 => (&[What::Tower, What::Offices], (22, 30)),
            _ => (&[What::Offices], (14, 28)),
        }
    } else if u > 0.075 {
        match rnd(h, 31) % 100 {
            0..12 => (&[What::Flats], (36, 53)),
            12..45 => (&[What::Offices, What::Offices, What::Shop], (12, 24)),
            45..70 => (&[What::Shop, What::Shop, What::Offices], (10, 17)),
            70..92 => (&[What::Terrace], (8, 11)),
            _ => (&[What::Church, What::Parking, What::Offices], (22, 30)),
        }
    } else if u > 0.045 {
        match rnd(h, 31) % 100 {
            0..45 => (&[What::Terrace], (8, 11)),
            45..60 => (&[What::Shop, What::Shop, What::Parking], (12, 20)),
            60..68 => (&[What::Flats], (36, 53)),
            _ => (&[What::House], (16, 23)),
        }
    } else {
        (&[What::House], (17, 27))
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
            let bank = core > 0.2 && side == 0 && b - a >= 22 && depth >= 24;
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
                storeys: storeys(what, core, u, hl),
                look: look(seed, rect, what, hl),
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
        What::Terrace if w > 14 => What::Shop,
        w => w,
    }
}

fn storeys(what: What, core: f64, u: f64, h: u64) -> i64 {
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
fn look(seed: u64, at: Rect, what: What, h: u64) -> Look {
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
const LOUD: &[Colour] = &[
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
    fn placed(&self, (x, z): (i64, i64), (w, d): (i64, i64)) -> Rect {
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
    fn bodies(&self) -> Vec<Body> {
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
                let deep = (d - range(h, 10, 2, 7)).clamp(10, 22);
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
                d: (d - 2 - range(h, 10, 1, 6)).clamp(8, 16),
                door: Door::Shop(pick(h, 12, LOUD)),
                ..plain
            }],
            What::Terrace => vec![Body {
                z: 3,
                d: (d - 8).clamp(8, 12) / 2 * 2,
                gable: Some(pick(h, 14, ROOFS)),
                ..plain
            }],
            What::House => {
                let bw = pick(h, 10, &[10, 12, 12]).min(w - 4);
                let bd = pick(h, 11, &[8, 10]);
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
                d: 12,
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
                ..slim(inset(plain, 2, 0, n), 24)
            }],
            // Stepping in as it goes up.
            1 | 2 if n >= 6 && w.min(d) >= 22 => {
                let foot = Body {
                    door: Door::Plain,
                    ..slim(inset(plain, 1, 0, 0), 28)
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
                let mut shaft = slim(inset(foot, 2, 2 * STOREY, (n - 2).max(2)), 22);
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
    fn stacks(&self) -> Vec<(i64, i64, Vec<Colour>)> {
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

    fn crane(&self) -> Option<(i64, i64, Colour)> {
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
    fn chimney(&self) -> Option<(i64, i64, i64)> {
        let (w, _) = self.size();
        let there = self.what == What::Works && w >= 26 && chance(self.hash, 20, 65);
        there.then(|| (w - 4, 6, range(self.hash, 21, 18, 31)))
    }
}

/// How many courses high a container is, how high up a crane's beams are,
/// and how many courses a church's tower has.
const CRATE: i64 = 3;
const CRANE: i64 = 14 * COURSE;
const STEEPLE: i64 = 18;

/// A lot being built on: its pieces and what its ground is paved with.
struct Ground<'a, 'b> {
    b: &'a mut Build<'b>,
    w: i64,
    d: i64,
    y: i64,
    paint: Vec<Option<Colour>>,
}

impl Ground<'_, '_> {
    fn paint(&mut self, x: i64, z: i64, w: i64, d: i64, c: Option<Colour>) {
        for j in z.max(0)..(z + d).min(self.d) {
            for i in x.max(0)..(x + w).min(self.w) {
                self.paint[(j * self.w + i) as usize] = c;
            }
        }
    }

    fn put(&mut self, name: &str, x: i64, up: i64, z: i64, yaw: u8, c: Colour) {
        self.b.put(name, x * STUD, self.y + up, z * STUD, yaw, c);
    }

    fn fill(&mut self, at: (i64, i64, i64), (w, d): (i64, i64), plate: bool, c: Colour) {
        let (x, up, z) = at;
        self.b.fill(x * STUD, self.y + up, z * STUD, w, d, plate, c);
    }

    /// A tree on a 4 × 4 spot, if that's all on the lot.
    fn tree(&mut self, x: i64, z: i64, leaves: Colour) {
        if x >= 0 && z >= 0 && x + 4 <= self.w && z + 4 <= self.d {
            self.paint(x, z, 4, 4, None);
            towns::park_tree(self.b, x * STUD, self.y, z * STUD, leaves);
        }
    }

    /// A car, four studs wide and eight long, nose to the street, on tiles
    /// but for what holds it.
    fn car(&mut self, x: i64, z: i64, h: u64, c: Colour) {
        let ground = self.paint[(z * self.w + x) as usize].unwrap_or(colour::ASPHALT);
        self.paint(x + 1, z, 2, 8, None);
        self.put("plate_2x8", x + 1, 0, z, 0, ground);
        car(self.b, (x * STUD, self.y + PLATE, z * STUD), h, c);
    }

    /// Tile all that's painted.
    fn tile(&mut self) {
        let mut colours: Vec<Colour> = self.paint.iter().flatten().copied().collect();
        colours.sort_unstable_by_key(|c| c.0);
        colours.dedup();
        for c in colours {
            let mut mask: Vec<bool> = self.paint.iter().map(|&k| k == Some(c)).collect();
            self.b
                .cover(0, self.y, 0, self.w, self.d, &mut mask, "tile", TILES, c);
        }
    }
}

/// A parked car at a corner, eight studs long along z, its nose at the low
/// end: a saloon, a van or a pickup, by `h`. (A stand under it holds it.)
fn car(b: &mut Build, (x, y, z): (i64, i64, i64), h: u64, c: Colour) {
    let mut put = |name: &str, dx: i64, up: i64, dz: i64, yaw: u8, colour| {
        b.put(name, x + dx * STUD, y + up, z + dz * STUD, yaw, colour);
    };
    let (low, mid) = (PLATE, 2 * PLATE);
    put("plate_2x6", 1, 0, 1, 0, colour::BLACK);
    for dz in [1, 5] {
        put("small_wheels", 0, 0, dz, 0, colour::BLACK);
    }
    // Between them the doors, and at the ends bumpers with lights.
    put("plate_2x4", 0, low, 3, 1, colour::DARK_GREY);
    put("brick_2x4", 0, mid, 3, 1, c);
    for (dz, light) in [(0, colour::CREAM), (7, colour::DARK_RED)] {
        put("plate_1x4", 0, low, dz, 1, colour::DARK_GREY);
        put("plate_1x4", 0, mid, dz, 1, c);
        put("plate_1x1", 0, mid + PLATE, dz, 0, light);
        put("plate_1x2", 1, mid + PLATE, dz, 1, c);
        put("plate_1x1", 3, mid + PLATE, dz, 0, light);
        put("plate_1x4", 0, mid + 2 * PLATE, dz, 1, c);
    }
    // Over the wheels, the body; then the bonnet, and what's behind it.
    let deck = mid + COURSE;
    put("plate_4x8", 0, deck, 0, 0, c);
    let top = deck + PLATE;
    let roof = top + COURSE;
    let pane = colour::BLUE_GLASS;
    put("tile_1x2", 0, top, 0, 1, c);
    put("tile_1x2", 2, top, 0, 1, c);
    put("slope_4x2", 0, top, 1, 2, pane);
    put("brick_1x4", 0, top, 3, 1, pane);
    match rnd(h, 70) % 4 {
        // A van.
        0 => {
            put("brick_4x4", 0, top, 4, 0, c);
            put("plate_4x6", 0, roof, 2, 0, c);
        }
        // A pickup, its bed open.
        1 => {
            put("tile_2x4", 0, roof, 2, 1, c);
            put("plate_1x4", 0, top, 4, 0, c);
            put("plate_1x4", 3, top, 4, 0, c);
            put("plate_1x2", 1, top, 7, 1, c);
        }
        _ => {
            put("slope_4x2", 0, top, 4, 0, pane);
            put("tile_2x4", 0, top, 6, 1, c);
            put("tile_2x4", 0, roof, 2, 1, c);
            put("tile_1x2", 0, roof, 4, 1, c);
            put("tile_1x2", 2, roof, 4, 1, c);
        }
    }
}

/// Every piece of what's on `lot`, where it stands in the world.
pub fn build(wg: &WorldGen, lot: &Lot) -> Vec<Piece> {
    let mut b = Build::new(&wg.structures);
    let (w, d) = lot.size();
    let h = lot.hash;
    let mut g = Ground {
        b: &mut b,
        w,
        d,
        y: lot.y,
        paint: vec![None; (w * d) as usize],
    };
    let paved = match lot.what {
        What::Tower => Some(pick(
            h,
            40,
            &[colour::LIGHT_GREY, colour::TAN, colour::WHITE],
        )),
        What::Offices | What::Shop => Some(colour::LIGHT_GREY),
        What::Works | What::Yard | What::Bank => Some(colour::LIGHT_GREY),
        What::Parking => Some(colour::ASPHALT),
        _ => None,
    };
    g.paint(0, 0, w, d, paved);
    let bodies = lot.bodies();
    for b in &bodies {
        if b.up == 0 {
            g.paint(b.x, b.z, b.w, b.d, None);
        }
    }
    let own = bodies.first().copied();
    match (lot.what, own) {
        (What::House, Some(own)) => garden(&mut g, own, h),
        (What::Terrace, Some(own)) => {
            let door = own.x + own.w / 2 - 1;
            g.paint(door, 0, 2, own.z, Some(colour::LIGHT_GREY));
            // Hedges or flowers by the door.
            if chance(h, 41, 50) {
                g.fill((0, 0, 0), (door, 1), false, colour::LEAF_DARK);
                g.fill(
                    (door + 2, 0, 0),
                    (w - door - 2, 1),
                    false,
                    colour::LEAF_DARK,
                );
            } else {
                for x in (0..w).filter(|x| !(door..door + 2).contains(x)) {
                    let c = pick(h, 42 + x as u64 % 3, FLOWERS);
                    g.put("flower", x, 0, 1, 0, c);
                }
            }
            let back = own.z + own.d;
            if d - back >= 6 {
                g.fill((0, 0, d - 1), (w, 1), false, colour::LEAF_DARK);
                if chance(h, 43, 40) {
                    g.tree(range(h, 44, 0, w - 3), back + 1, leaves(h));
                }
            }
        }
        (What::Flats, Some(own)) => {
            let door = own.x + own.w / 2 - 1;
            g.paint(door, 0, 2, own.z, Some(colour::LIGHT_GREY));
            for x in (1..w - 4).step_by(10) {
                if d - own.z - own.d >= 6 && chance(h, 50 + x as u64, 60) {
                    g.tree(x, own.z + own.d + 1, leaves(rnd(h, x as u64)));
                }
            }
        }
        (What::Works, Some(_)) => works(&mut g, lot),
        (What::Yard, _) => yard(&mut g, lot),
        (What::Parking, _) => {
            for z in (1..d - 8).step_by(12) {
                for (k, x) in (1..w - 5).step_by(5).enumerate() {
                    g.paint(x - 1, z, 1, 8, Some(colour::WHITE));
                    let hc = rnd(h, 60 + (z * 16) as u64 + k as u64);
                    if chance(hc, 0, 55) {
                        g.car(x, z, hc, pick(hc, 1, LOUD));
                    }
                }
            }
        }
        (What::Church, Some(own)) => {
            let door = own.x + own.w / 2 - 1;
            g.paint(door, 0, 2, own.z, Some(colour::TAN));
            let stone = own.look.wall;
            let (x, z) = (STUD, 7 * STUD);
            let roof = own.gable.unwrap_or(colour::DARK_GREY);
            towns::tower(g.b, x, g.y, z, 8, STEEPLE - 5, stone, roof, h);
            if d - own.z - own.d >= 5 {
                g.tree(2, d - 5, leaves(h));
                g.tree(w - 6, d - 5, leaves(rnd(h, 9)));
            }
        }
        (What::Bank, Some(own)) => {
            for k in 0..4 {
                let x = own.x + 1 + 5 * k - (k == 3) as i64;
                g.paint(x, own.z - 1, 1, 1, None);
            }
        }
        _ => {
            // Something green in the yard behind.
            let back = own.map_or(0, |b| b.z + b.d);
            if d - back >= 6 && lot.what == What::Offices {
                g.paint(0, back + 1, w, d - back - 1, None);
                g.tree(range(h, 44, 0, w - 3), back + 1, leaves(h));
            }
        }
    }
    g.tile();
    if lot.what == What::Bank {
        // (The way down to its vault goes by the world's x, as does it all.)
        let at = lot.vault().expect("it's a bank");
        turn(&mut b, lot);
        towns::bank(wg, &mut b, at.y, at.x, at.z);
        return b.out;
    }
    for body in &bodies {
        raise(&mut b, lot.y, body);
    }
    if let (What::Tower | What::Offices, Some(top)) = (lot.what, bodies.last()) {
        roof(&mut b, lot.y, top, lot.what == What::Tower, h);
    }
    turn(&mut b, lot);
    b.out
}

/// A paved square: a fountain or a clock tower in the middle, trees in the
/// corners, and stalls with bright roofs.
pub fn square(wg: &WorldGen, at: Rect, y: i64, h: u64) -> Vec<Piece> {
    let mut b = Build::new(&wg.structures);
    let (w, d) = (at.w, at.d);
    let mut g = Ground {
        b: &mut b,
        w,
        d,
        y,
        paint: vec![None; (w * d) as usize],
    };
    let two = pick(
        h,
        1,
        &[
            [colour::LIGHT_GREY, colour::TAN],
            [colour::LIGHT_GREY, colour::WHITE],
            [colour::TAN, colour::DARK_TAN],
        ],
    );
    for j in 0..d / 4 {
        for i in 0..w / 4 {
            let c = two[((i + j) % 2) as usize];
            g.paint(4 * i, 4 * j, 4, 4, Some(c));
        }
    }
    for (x, z) in [(2, 2), (w - 6, 2), (2, d - 6), (w - 6, d - 6)] {
        g.tree(x, z, leaves(h));
    }
    let (cx, cz) = (w / 2 - 4, d / 2 - 4);
    g.paint(cx, cz, 8, 8, None);
    if chance(h, 2, 70) {
        towns::fountain(g.b, cx * STUD, y, cz * STUD);
    } else {
        let stone = pick(h, 3, &[colour::TAN, colour::WHITE, colour::DARK_RED]);
        towns::tower(
            g.b,
            cx * STUD,
            y,
            cz * STUD,
            8,
            14,
            stone,
            colour::DARK_GREEN,
            h,
        );
    }
    // Stalls down two sides, clear of the trees and the middle.
    for x in (8..=w - 12).step_by(8) {
        for z in [3, d - 7] {
            if z + 5 > cz && z < cz + 9 || !chance(h, (10 + x * 2 + (z > 3) as i64) as u64, 60) {
                continue;
            }
            for (i, j) in [(0, 0), (3, 0), (0, 3), (3, 3)] {
                g.paint(x + i, z + j, 1, 1, None);
                for k in 0..4 {
                    g.put(
                        "round_brick_1x1",
                        x + i,
                        k * COURSE,
                        z + j,
                        0,
                        colour::WHITE,
                    );
                }
            }
            let c = pick(h, (40 + x + z) as u64, LOUD);
            g.put("plate_4x4", x, 4 * COURSE, z, 0, c);
            g.put("plate_2x4", x + 1, 4 * COURSE + PLATE, z, 0, colour::WHITE);
        }
    }
    g.tile();
    let to = I64Vec3::new(at.x * STUD, 0, at.z * STUD);
    b.out.iter_mut().for_each(|p| p.0 += to);
    b.out
}

const FLOWERS: &[Colour] = &[colour::RED, colour::YELLOW, colour::WHITE, colour::PINK];

fn leaves(h: u64) -> Colour {
    pick(
        h,
        90,
        &[
            colour::LEAF,
            colour::LEAF_DARK,
            colour::LEAF,
            colour::LEAF_LIGHT,
        ],
    )
}

/// Turn all in `b`, built facing low z, to face its street, and put it
/// there.
fn turn(b: &mut Build, lot: &Lot) {
    let (w, d) = lot.size();
    let (x, z, turn) = (lot.at.x, lot.at.z, lot.turn);
    Frame { x, z, w, d, turn }.turn(b);
}

/// A house's garden: a path to the door, a hedge or a fence, a tree and
/// flowers, a drive with a car, or a pool behind.
fn garden(g: &mut Ground, own: Body, h: u64) {
    let (w, d) = (g.w, g.d);
    let door = own.x + own.w / 2 - 1;
    g.paint(door, 0, 2, own.z, Some(colour::TAN));
    let drive = own.x + own.w + 1;
    let has_drive = drive + 4 <= w && chance(h, 45, 75);
    if has_drive {
        g.paint(drive, 0, 4, own.z + 8, Some(colour::DARK_GREY));
        if chance(h, 46, 65) {
            g.car(drive, own.z - 2, h, pick(h, 47, LOUD));
        }
    }
    let gap =
        |x: i64| (door..door + 2).contains(&x) || has_drive && (drive..drive + 4).contains(&x);
    match rnd(h, 48) % 3 {
        0 => {
            let mut x = 0;
            while x < w {
                let n = (x..w).take_while(|&x| !gap(x)).count() as i64;
                g.fill((x, 0, 0), (n, 1), false, colour::LEAF_DARK);
                x += n + 1;
            }
        }
        1 => {
            for x in (0..=w - 4).step_by(4).filter(|&x| !(x..x + 4).any(gap)) {
                g.put("fence_1x4", x, 0, 0, 0, colour::WHITE);
            }
        }
        _ => {
            for x in (0..w).filter(|&x| !gap(x) && rnd(h, 100 + x as u64).is_multiple_of(3)) {
                g.put("flower", x, 0, 1, 0, pick(h, 49 + x as u64 % 2, FLOWERS));
            }
        }
    }
    let back = own.z + own.d;
    if d - back >= 12 && w >= 14 && chance(h, 51, 22) {
        // A pool.
        let (x, z) = (range(h, 52, 1, w - 11), back + 2);
        g.b.ring(x * STUD, g.y, z * STUD, 10, 8, 1, 0, colour::WHITE);
        g.fill((x + 1, 0, z + 1), (8, 6), false, colour::WATER);
    } else if d - back >= 5 {
        g.tree(
            range(h, 53, 0, w - 3),
            range(h, 54, back + 1, d - 3),
            leaves(h),
        );
    }
}

/// What's beside a works' hall.
fn works(g: &mut Ground, lot: &Lot) {
    if let Some((x, z, n)) = lot.chimney() {
        g.paint(x, z, 2, 2, None);
        for k in 0..n {
            let c = if k >= n - 6 && (n - k) % 4 < 2 {
                colour::WHITE
            } else {
                colour::REDDISH_BROWN
            };
            g.put("round_brick_2x2", x, k * COURSE, z, 0, c);
        }
    }
    if g.w >= 26 {
        for (k, z) in (12..g.d - 3).step_by(4).enumerate().take(3) {
            let x = g.w - 4;
            g.paint(x, z, 2, 2, None);
            for c in 0..4 {
                let tint = if (c + k as i64) % 2 == 0 {
                    colour::ORANGE
                } else {
                    colour::WHITE
                };
                g.put("round_brick_2x2", x, c * COURSE, z, 0, tint);
            }
        }
    }
}

/// Containers, and the crane over the road between them.
fn yard(g: &mut Ground, lot: &Lot) {
    for (x, z, colours) in lot.stacks() {
        g.paint(x, z, 4, 8, None);
        for (n, c) in colours.into_iter().enumerate() {
            for k in 0..CRATE {
                g.put("brick_4x8", x, (n as i64 * CRATE + k) * COURSE, z, 0, c);
            }
        }
    }
    let Some((x, z, c)) = lot.crane() else {
        return;
    };
    // Four legs, two long beams on them, and the cabin across.
    for (i, j) in [(0, 2), (10, 2), (0, 16), (10, 16)] {
        g.paint(x + i, z + j, 2, 2, None);
        for k in 0..CRANE / COURSE {
            g.put("brick_2x2", x + i, k * COURSE, z + j, 0, c);
        }
    }
    for i in [0, 10] {
        for j in 0..3 {
            g.put("brick_2x8", x + i, CRANE, z + 8 * j, 0, c);
        }
        // (Its joints covered.)
        g.put("brick_2x4", x + i, CRANE + COURSE, z, 0, c);
        for j in 0..2 {
            g.put("brick_2x8", x + i, CRANE + COURSE, z + 4 + 8 * j, 0, c);
        }
        g.put("brick_2x4", x + i, CRANE + COURSE, z + 20, 0, c);
    }
    let up = CRANE + 2 * COURSE;
    for i in [0, 6] {
        g.put("plate_4x6", x + i, up, z + 8, 1, colour::DARK_GREY);
    }
    // (Held together from over the joint.)
    g.put("brick_4x4", x + 4, up + PLATE, z + 8, 0, colour::WHITE);
    g.put("plate_4x4", x + 4, up + PLATE + COURSE, z + 8, 0, c);
}

/// A storey's walls: glass as the look has it, a door in the front of the
/// lowest.
struct Wall {
    look: Look,
    door: bool,
    /// Under an awning (on the last course) or over balconies (on the
    /// first): where the front leaves out a course for them.
    awning: bool,
    balconies: bool,
}

impl Wall {
    fn course(&self, c: i64, side: usize, i: i64, len: i64) -> Option<Colour> {
        let Look {
            wall, glass, face, ..
        } = self.look;
        let front = side == 0;
        let mid = len / 2;
        if front && self.door && c < 5 && (mid - 1..mid + 1).contains(&i) {
            return None;
        }
        // The front and back have the corners.
        let corner = side < 2 && (i == 0 || i == len - 1);
        if front && self.awning {
            if c == 5 && !corner && i < 1 + (len - 2) / 2 * 2 {
                return None;
            }
            let framed = (mid - 2..mid + 2).contains(&i);
            let shown = c < 4 && !corner && !(self.door && framed);
            return Some(if shown { glass } else { wall });
        }
        if front && self.balconies && c == 0 && balcony(i, len) {
            return None;
        }
        if front && self.door && (mid - 2..mid + 2).contains(&i) {
            return Some(wall);
        }
        let shown = match face {
            Face::Pairs => {
                (1..=4).contains(&c) && i >= 2 && i < len - 2 && (i % 4 == 1 || i % 4 == 2)
            }
            Face::Wide => {
                (1..=4).contains(&c) && i >= 1 && i < len - 1 && (1..=3).contains(&(i % 6))
            }
            Face::Ribbon => (2..=4).contains(&c) && !corner,
            Face::Curtain => c <= 4 && !corner,
        };
        Some(if shown { glass } else { wall })
    }
}

/// Whether there's a balcony at stud `i` of a front `len` long: four studs
/// of every eight.
fn balcony(i: i64, len: i64) -> bool {
    i >= 2 && (i - 2) % 8 < 4 && i - (i - 2) % 8 + 4 <= len - 2
}

/// A row of plates that stick out `out` studs from the front of a wall
/// (whose outside is at `z`) in place of a course of it: two studs wide
/// each, of these colours in turn. They're on top of the course's three
/// plates if `high`, else at the bottom.
fn ledge(
    b: &mut Build,
    (x, y, z): (i64, i64, i64),
    n: i64,
    out: i64,
    c: [Colour; 2],
    wall: Colour,
    high: bool,
) {
    let own = if high { 2 * PLATE } else { 0 };
    for k in 0..n / 2 {
        let c = c[(k % 2) as usize];
        b.fill(
            x + 2 * k * STUD,
            y + own,
            z - out * STUD,
            2,
            out + 1,
            true,
            c,
        );
    }
    for up in [0, PLATE, 2 * PLATE].into_iter().filter(|&up| up != own) {
        b.fill(x, y + up, z, n, 1, true, wall);
    }
}

/// Build a part of a building, standing on `ground`.
fn raise(b: &mut Build, ground: i64, body: &Body) {
    let (x, y, z) = (body.x * STUD, ground + body.up, body.z * STUD);
    let (w, d) = (body.w, body.d);
    let look = body.look;
    if body.up == 0 {
        let floor = if body.gable.is_some() {
            colour::PLANKS_DARK
        } else {
            colour::LIGHT_GREY
        };
        let mut mask = vec![true; ((w - 2) * (d - 2)) as usize];
        b.cover(
            x + STUD,
            y,
            z + STUD,
            w - 2,
            d - 2,
            &mut mask,
            "tile",
            TILES,
            floor,
        );
        let gate = match body.make {
            Make::Hall(_) if body.gable.is_none() => 6,
            Make::Storeys(_) if body.door == Door::None => 0,
            _ => 2,
        };
        if gate > 0 {
            towns::sill(b, (x, y, z), w, gate, floor);
        }
    }
    match body.make {
        Make::Cottage => {
            let roof = body.gable;
            for c in 0..5 {
                let window = (c == 2 || c == 3).then_some(look.glass);
                towns::wall_course(b, (x, y + c * COURSE, z), (w, d), look.wall, window, true);
            }
            let top = y + 5 * COURSE;
            towns::gable_roof(b, x, top, z, w, d, roof.unwrap_or(look.trim), look.wall);
            return;
        }
        Make::Hall(n) => {
            let gate = if body.gable.is_some() { 2 } else { 6 };
            let tall = if body.gable.is_some() { 5 } else { 7 };
            for c in 0..n {
                let band = if body.gable.is_some() {
                    (2..=5).contains(&c)
                } else {
                    c == n - 3 || c == n - 2
                };
                towns::wall_ring(b, (x, y + c * COURSE, z), (w, d), &|side, i, len| {
                    let mid = (len - gate) / 2;
                    if side == 0 && c < tall && (mid..mid + gate).contains(&i) {
                        None
                    } else if band
                        && i >= 1
                        && i < len - 1
                        && i % 4 != 0
                        && !(side == 0 && (mid - 1..=mid + gate).contains(&i))
                    {
                        Some(look.glass)
                    } else {
                        Some(look.wall)
                    }
                });
            }
            let top = y + n * COURSE;
            match body.gable {
                Some(roof) => {
                    towns::deck(b, x, top, z, w, d, look.wall);
                    towns::gable_roof(b, x, top + 2 * PLATE, z, w, d, roof, look.wall);
                }
                None => {
                    towns::deck(b, x, top, z, w, d, look.trim);
                    // A roof like a saw: slopes with glass behind.
                    let top = top + 2 * PLATE;
                    for j in (0..=d - 4).step_by(4) {
                        let z = z + j * STUD;
                        towns::slope_row(b, x, top, z, w, 2, look.trim);
                        b.fill(x, top, z + 2 * STUD, w, 1, false, look.glass);
                    }
                }
            }
            return;
        }
        Make::Storeys(_) => {}
    }
    let Make::Storeys(n) = body.make else {
        return;
    };
    let shop = matches!(body.door, Door::Shop(_));
    let storey = |b: &mut Build, y: i64, wall: &Wall, over: Colour| {
        for c in 0..6 {
            towns::wall_ring(b, (x, y + c * COURSE, z), (w, d), &|side, i, len| {
                wall.course(c, side, i, len)
            });
        }
        towns::deck(b, x, y + 6 * COURSE, z, w, d, over);
    };
    let wall = |ground: bool| Wall {
        look,
        door: ground && body.door != Door::None,
        awning: ground && shop,
        balconies: !ground && body.door == Door::Balconies,
    };
    let over = |s: i64| if s + 1 == n { look.trim } else { look.wall };
    storey(b, y, &wall(true), over(0));
    if let Door::Shop(c) = body.door {
        let at = (x + STUD, y + 5 * COURSE, z);
        // (High, for people to walk under.)
        ledge(
            b,
            at,
            (w - 2) / 2 * 2,
            2,
            [c, colour::WHITE],
            look.wall,
            true,
        );
    }
    // The storeys over it are all alike but for the last one's roof.
    if n > 1 {
        let from = b.out.len();
        let wall = wall(false);
        storey(b, y + STOREY, &wall, over(1));
        if wall.balconies {
            for i in (0..w).filter(|&i| balcony(i, w) && (i - 2) % 8 == 0) {
                let at = (x + i * STUD, y + STOREY, z);
                ledge(b, at, 4, 2, [look.trim; 2], look.wall, false);
                let (fx, fy) = (x + i * STUD, y + STOREY + PLATE);
                b.put("fence_1x4", fx, fy, z - 2 * STUD, 0, look.trim);
            }
        }
        let same: Vec<Piece> = b.out[from..].to_vec();
        // (The one built has its deck in the colour of the second's.)
        for s in 2..n {
            let deck = STOREY + 6 * COURSE + y;
            b.out.extend(same.iter().map(|&(p, shape, o, c)| {
                let c = if p.y >= deck { over(s) } else { c };
                (p + I64Vec3::Y * ((s - 1) * STOREY), shape, o, c)
            }));
        }
    }
    let top = y + n * STOREY;
    match body.gable {
        Some(roof) => towns::gable_roof(b, x, top, z, w, d, roof, look.wall),
        None => towns::wall_course(b, (x, top, z), (w, d), look.trim, None, false),
    }
}

/// What's on a flat roof: a lift house, and on a tower a mast with a light;
/// on others tanks, or a garden.
fn roof(b: &mut Build, ground: i64, top: &Body, tower: bool, h: u64) {
    let y = ground + top.up + top.walls();
    let (w, d) = (top.w, top.d);
    if w < 10 || d < 10 {
        return;
    }
    let at = |i: i64, j: i64| ((top.x + i) * STUD, (top.z + j) * STUD);
    let (i, j) = (w / 2 - 2, d / 2 - 2);
    let (x, z) = at(i, j);
    for k in 0..2 {
        b.put("brick_4x4", x, y + k * COURSE, z, 0, colour::LIGHT_GREY);
    }
    if tower && chance(h, 70, 45) {
        let n = range(h, 71, 6, 15);
        let (x, z) = at(i + 1, j + 1);
        for k in 0..n {
            let c = if k % 4 < 2 {
                colour::WHITE
            } else {
                colour::RED
            };
            b.put("round_brick_1x1", x, y + (2 + k) * COURSE, z, 0, c);
        }
        towns::solar_lamp(b, x, y + (2 + n) * COURSE, z);
    } else if chance(h, 72, 50) {
        // Boxes and pipes for the air.
        for (i, j) in [(2, 2), (w - 4, 2), (2, d - 4), (w - 4, d - 4)] {
            if chance(h, (73 + i + j) as u64, 60) {
                let (x, z) = at(i, j);
                b.put("brick_2x2", x, y, z, 0, colour::WHITE);
                b.put("round_plate_2x2", x, y + COURSE, z, 0, colour::DARK_GREY);
            }
        }
    } else if !tower {
        for (i, j) in [(1, 1), (w - 3, 1), (1, d - 3), (w - 3, d - 3)] {
            let (x, z) = at(i, j);
            b.put("brick_2x2", x, y, z, 0, colour::SOIL);
            b.put("brick_2x2", x, y + COURSE, z, 0, leaves(h));
        }
    }
}
