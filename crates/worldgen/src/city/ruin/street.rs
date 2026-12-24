//! The streets and open ground of a ruined city: cracked, with the glow
//! coming through, ash blown over them, rubble off the houses, and wrecks of
//! cars.

use super::wreck::held;
use super::*;
use crate::city::{each_lamp, kerbed};
use crate::harbour::Frame;

/// What a stud column of a ruined city's ground is.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ground {
    pub height: i64,
    pub top: Colour,
    /// What it's still tiled with.
    pub tile: Option<Colour>,
    /// Up to where rubble lies on it.
    pub heap: i64,
}

/// There's a car, or room for one, every so many studs along a street.
const ROOM: i64 = 13;
/// How much of a car there is to each: width and length.
const CAR: (i64, i64) = (4, 8);

/// What's at (x, z) (units), if it's in a ruined city's streets or blocks.
/// From `far` off only what shows.
pub(crate) fn ground(seed: u64, x: i64, z: i64, far: bool) -> Option<Ground> {
    let site = site(seed);
    let p = DVec2::new(x as f64, z as f64);
    let (x, z) = (studs(x), studs(z));
    let d = district_at(site, x, z)?;
    let plain = |height: i64, top: Colour| Ground {
        height,
        top,
        tile: None,
        heap: height,
    };
    let heaped = |g: Ground, fate: &Fate| {
        let heap = g.height + to_plate(fate.rubble(p) as i64).max(0);
        Ground { heap, ..g }
    };
    match d.find(x, z)? {
        Found::Block(b) => match b.used {
            Use::Lots => {
                let lot = b.lots.iter().find(|l| l.at.holds(x, z))?;
                Some(heaped(plain(lot.y, colour::CINDER), &Fate::of(seed, lot)))
            }
            Use::Square(y) => Some(plain(y, colour::CINDER)),
            Use::Green | Use::Park(_) => {
                let top = to_plate(plan::level(site, x, z) as i64);
                Some(plain(top, colour::ASH))
            }
            Use::Wild | Use::Harbour => None,
        },
        Found::Street(s) => {
            let (t, a) = s.along(x, z);
            if !s.is_live(t) {
                return None;
            }
            let height = s.height(t);
            let paved = marking(site, s, x, z, t, a);
            if far {
                return Some(plain(height, paved.map_or(colour::ASH, worn)));
            }
            if let Some(car) = Car::by(s, t).filter(|c| c.at.holds(x, z)) {
                return Some(Ground {
                    tile: Some(colour::ASPHALT),
                    ..plain(car.y, colour::ASPHALT)
                });
            }
            let mut g = cracked(seed, p, height, paved);
            // What fell off the houses either side.
            let w = s.width();
            let beside = match a {
                a if a < 4 => -1,
                a if a >= w - 4 => w,
                _ => return Some(g),
            };
            let (hx, hz) = s.place(t, beside);
            if let Some(Found::Block(b)) = d.find_near(hx, hz)
                && let Some(lot) = b.lots.iter().find(|l| l.at.holds(hx, hz))
            {
                g = heaped(g, &Fate::of(seed, lot));
            }
            Some(g)
        }
        Found::Crossing(h) => {
            let (wx, wz) = d.widths();
            let (i, j) = (x - d.at.x, z - d.at.z);
            let c = kerbed(site, x, z, (i, wx), (j, wz));
            Some(if far {
                plain(h?, worn(c))
            } else {
                cracked(seed, p, h?, Some(c))
            })
        }
    }
}

/// What's left of a street's colours.
fn worn(c: Colour) -> Colour {
    match c {
        colour::LIGHT_GREY => colour::DARK_GREY,
        colour::WHITE => colour::LIGHT_GREY,
        colour::YELLOW => colour::DARK_TAN,
        c => c,
    }
}

/// A street's surface at `p`, once at `height` and `paved`.
fn cracked(seed: u64, p: DVec2, height: i64, paved: Option<Colour>) -> Ground {
    let s = seed ^ SALT;
    let wave = |k: u64, long: f64| gradient2(s ^ k, p.x / long, p.y / long);
    let whole = |top: Colour, tile: Option<Colour>, by: i64| Ground {
        height: height + by,
        top,
        tile,
        heap: height + by,
    };
    let Some(paved) = paved else {
        return whole(colour::ASH, None, 0);
    };
    // Cracks right across the street, wide and hot in some parts, and hardly
    // any in others.
    let part = wave(1, 1500.0);
    let wide = 0.012 + 0.075 * smoothstep(-0.1, 0.45, part);
    let crack = (wave(2, 270.0) + 0.16 * wave(3, 60.0)).abs();
    if crack < wide {
        let hot = part > 0.05 && crack < 0.55 * wide;
        return if hot {
            whole(colour::MAGMA, None, -COURSE)
        } else {
            whole(colour::LAVA_CRUST, None, -2 * PLATE)
        };
    }
    let drift = wave(4, 420.0) + 0.3 * wave(5, 90.0);
    if drift > 0.38 {
        return whole(colour::ASH, None, PLATE);
    }
    let paved = worn(paved);
    // Slabs four studs across: some gone, some sunk.
    let stud = |v: f64| (v as i64).div_euclid(4 * STUD);
    match hash2(s ^ 6, stud(p.x), stud(p.y)) % 24 {
        0..3 => whole(colour::CINDER, None, 0),
        3..5 => whole(paved, Some(paved), -PLATE),
        5..7 => whole(colour::ASPHALT, Some(colour::CINDER), 0),
        _ => whole(colour::ASPHALT, Some(paved), 0),
    }
}

/// A car left standing on a street.
struct Car {
    at: Rect,
    turn: u8,
    y: i64,
    hash: u64,
}

impl Car {
    /// The one in the stretch of `s` that `t` is in, if there's one.
    fn by(s: &Street, t: i64) -> Option<Self> {
        let k = t.div_euclid(ROOM);
        let h = hash2(SALT, s.at.x * 8 + s.along_x as i64, s.at.z * 1024 + k);
        if !chance(h, 0, 26) || s.width() < 12 && chance(h, 1, 50) {
            return None;
        }
        // Mostly along the street, some skidded across it.
        let across = s.width() >= 12 && chance(h, 2, 22);
        let (long, wide) = if across { CAR } else { (CAR.1, CAR.0) };
        let t = k * ROOM + range(h, 3, 0, ROOM - long + 1);
        let a = range(h, 4, 1, s.width() - wide);
        if !s.is_live(t) || !s.is_live(t + long - 1) || t + long > s.len() {
            return None;
        }
        let (x, z) = s.place(t, a);
        let along_x = s.along_x != across;
        let (w, d) = if along_x { (CAR.1, CAR.0) } else { CAR };
        Some(Self {
            at: Rect { x, z, w, d },
            turn: along_x as u8 + 2 * (h >> 40 & 1) as u8,
            y: (t..t + long).map(|t| s.height(t)).max()?,
            hash: h,
        })
    }

    /// What's left of it.
    fn build(&self, wg: &WorldGen, reg: &ShapeRegistry) -> Vec<Piece> {
        let h = self.hash;
        let mut b = Build::new(&wg.structures);
        b.put("plate_2x8", STUD, self.y, 0, 0, colour::ASPHALT);
        let painted = pick(
            h,
            5,
            &[
                colour::RED,
                colour::DARK_BLUE,
                colour::WHITE,
                colour::RUST,
                colour::RUST,
                colour::YELLOW,
            ],
        );
        lots::car(&mut b, (0, self.y + PLATE, 0), h, painted);
        let char = 0.2 + 0.6 * (rnd(h, 6) & 0xff) as f64 / 255.0;
        let mut k = 0;
        b.out.retain_mut(|(p, _, _, c)| {
            k += 1;
            let own = rnd(h, 100 + k);
            // Windows burst, and here and there a panel's gone.
            if colour::is_glass(*c) || p.y > self.y + 4 * PLATE && chance(own, 0, 16) {
                return false;
            }
            *c = match *c {
                colour::RUST if own & 1 == 0 => colour::RUST_DARK,
                colour::RUST => colour::RUST,
                c => burnt(c, char, own),
            };
            true
        });
        if chance(h, 7, 28) {
            // Still burning, where the windscreen was.
            let y = self.y + PLATE + 2 * PLATE + COURSE + PLATE;
            for (k, (x, z)) in [(1, 1), (2, 2), (1, 5), (2, 4)].into_iter().enumerate() {
                if chance(h, 8 + k as u64, 70) {
                    b.put("cone_1x1", x * STUD, y, z * STUD, 0, colour::FLAME);
                }
            }
        }
        let Rect { x, z, .. } = self.at;
        let (w, d) = CAR;
        // (A turned frame's still given as it lies unturned.)
        Frame {
            x,
            z,
            w,
            d,
            turn: self.turn,
        }
        .turn(&mut b);
        held(reg, b.out, |at| at.y == self.y)
    }
}

/// All that's left on the streets of a district: cars, and the stumps of
/// street lamps.
pub(super) fn litter(wg: &WorldGen, reg: &ShapeRegistry, d: &District) -> Vec<Piece> {
    let seed = wg.seed;
    let mut out: Vec<Piece> = Vec::new();
    let mut taken: Vec<Rect> = Vec::new();
    for s in streets(d) {
        for k in 0..=s.len() / ROOM {
            let Some(car) = Car::by(s, k * ROOM) else {
                continue;
            };
            out.extend(car.build(wg, reg));
            taken.push(car.at);
        }
        let mut posts = Build::new(&wg.structures);
        each_lamp(site(seed), s, |x, z, _| {
            let h = hash2(SALT ^ 7, x, z);
            if taken.iter().any(|r| r.holds(x, z)) || chance(h, 0, 25) {
                return;
            }
            let Some(g) = ground(seed, x * STUD + STUD / 2, z * STUD + STUD / 2, false) else {
                return;
            };
            let n = range(h, 1, 1, 6);
            for k in 0..n {
                let c = if rnd(h, 2 + k as u64) & 3 == 0 {
                    colour::RUST
                } else {
                    colour::BASALT
                };
                posts.put(
                    "round_brick_1x1",
                    x * STUD,
                    g.height + k * COURSE,
                    z * STUD,
                    0,
                    c,
                );
            }
        });
        out.extend(posts.out);
    }
    out
}
