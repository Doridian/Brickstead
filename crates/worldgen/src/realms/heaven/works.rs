//! The buildings of a city up there, each by the column: towers, homes, the
//! great hall, baths, a library, a theatre, a glasshouse and solar sails.

use super::super::*;
use super::stack::{Stack, Stuff, ball, off_nearest, turns};

/// From one floor of a home to the next.
const STOREY: i64 = 7 * COURSE;
/// How far a tower's stairs go up in a turn, and a home's; and how much of a
/// turn is left open over them where they come up through a floor.
const TOWER_TURN: f64 = 204.0;
const HOME_TURN: f64 = 2.0 * STOREY as f64;
/// How thick floors are: a brick and two plates, that hold each other.
const FLOOR: i64 = COURSE + 2 * PLATE;
/// How high (over its foot) the skywalk goes through the towers.
pub(super) const SKYWALK: i64 = 3 * TOWER_TURN as i64;
/// Inside a tower, and its stairs' inner edge.
const WITHIN: f64 = 82.0;
const STAIRS: f64 = 44.0;

/// The colours a city goes by.
#[derive(Clone, Copy, Debug)]
pub(super) struct Palette {
    /// Of domes and windows.
    pub glass: Colour,
    /// Besides white and gold.
    pub accent: Colour,
    pub crystal: Colour,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum What {
    Hall,
    Tower,
    Home,
    Baths,
    Library,
    Theatre,
    Glasshouse,
    Pavilion,
    Sail,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Work {
    pub what: What,
    /// The middle of its foot, from the city's middle, and its height.
    pub at: DVec2,
    pub y: i64,
    /// Which way its front is.
    pub front: DVec2,
    pub tall: i64,
    pub seed: u64,
}

/// One column of it, for the painting: from its middle, how far that is and
/// where round it (turns, from its front).
struct Here {
    /// Ahead (to its front), and across.
    a: f64,
    b: f64,
    rho: f64,
    turn: f64,
}

impl What {
    /// How far (units) it reaches from its middle.
    pub fn reach(self) -> f64 {
        match self {
            What::Hall => 296.0,
            What::Tower => 176.0,
            What::Home => 112.0,
            What::Baths => 196.0,
            What::Library => 186.0,
            What::Theatre => 196.0,
            What::Glasshouse => 190.0,
            What::Pavilion => 72.0,
            What::Sail => 170.0,
        }
    }
}

/// A flight of stairs winding up between two radii.
struct Winding {
    r: (f64, f64),
    /// Where they start, and how far up they go in a turn.
    from: f64,
    rise: f64,
    top: i64,
}

impl Winding {
    /// How high they are here in the first turn, if they're here.
    fn first(&self, h: &Here) -> Option<f64> {
        let here = (self.r.0..self.r.1).contains(&h.rho);
        here.then(|| (h.turn - self.from).rem_euclid(1.0) * self.rise)
    }

    fn paint(&self, h: &Here, y: i64, s: &mut Stack) {
        let Some(first) = self.first(h).filter(|_| !s.far) else {
            return;
        };
        let mut up = first;
        while up <= self.top as f64 {
            let top = y + plates(up);
            // (The first few steps are solid.)
            let under = if up < 40.0 { y } else { top - 5 * PLATE };
            s.fill(under, top, colour::WHITE);
            up += self.rise;
        }
    }

    /// Whether a floor `up` high has to be left open here, for the stairs
    /// coming up to it.
    fn opens(&self, h: &Here, up: i64) -> bool {
        self.first(h).is_some_and(|first| {
            let under = (up as f64 - first).rem_euclid(self.rise);
            under > 1.0 && under < 82.0
        })
    }
}

impl Work {
    pub(super) fn paint(&self, p: DVec2, look: &Palette, s: &mut Stack) {
        let v = p - self.at;
        let rho = v.length();
        if rho > self.what.reach() {
            return;
        }
        let (a, b) = (v.dot(self.front), self.front.perp_dot(v));
        let turn = turns(DVec2::new(a, b));
        let h = Here { a, b, rho, turn };
        match self.what {
            What::Hall => self.hall(&h, look, s),
            What::Tower => self.tower(&h, look, s),
            What::Home => self.home(&h, look, s),
            What::Baths => self.baths(&h, look, s),
            What::Library => self.library(&h, look, s),
            What::Theatre => self.theatre(&h, look, s),
            What::Glasshouse => self.glasshouse(&h, look, s),
            What::Pavilion => self.pavilion(&h, look, s),
            What::Sail => self.sail(&h, look, s),
        }
    }

    /// A doorway through what's `depth` in from its middle, `half` wide each
    /// way: a round arch.
    fn door(&self, a: f64, b: f64, (from, half): (f64, f64), y: i64, s: &mut Stack) {
        if a > from && b.abs() < half && !s.far {
            s.clear(y, y + 58 + ball(half, b) as i64);
        }
    }

    /// A dome of glass, `r` round over `y` and `squat` as high, with golden
    /// ribs. (They lie on it: the glass is one sheet, that holds itself.)
    fn dome(
        &self,
        h: &Here,
        (r, squat): (f64, f64),
        y: i64,
        (ribs, glass): (f64, Colour),
        s: &mut Stack,
    ) {
        let hi = y + (squat * ball(r, h.rho)) as i64;
        if hi <= y {
            return;
        }
        let lo = y + (squat * ball(r - 24.0, h.rho)) as i64;
        let solid = s.far && r > 130.0;
        s.fill(if solid { y } else { lo }, hi, glass);
        if off_nearest(h.turn, ribs, h.rho).abs() < 7.0 || h.rho < 26.0 {
            s.fill(hi - 2 * PLATE, hi, colour::GOLD);
        }
    }

    /// Slender and tapering, with stairs winding up inside round a pillar of
    /// light; the skywalk goes through it, and on top's a lookout under a
    /// halo.
    fn tower(&self, h: &Here, look: &Palette, s: &mut Stack) {
        let (y, tall) = (self.y, self.tall);
        // Widest at its foot, slimmest two thirds up, and out again.
        let round = |up: i64| {
            let t = up as f64 / tall as f64;
            let foot = (1.0 - 2.6 * t).max(0.0);
            100.0 + 44.0 * foot * foot + 52.0 * smooth(0.8, 1.0, t)
        };
        let slit = off_nearest(h.turn, 8.0, 100.0).abs() < 11.0;
        if h.rho >= WITHIN {
            s.by((y, y + tall), COURSE, |at| {
                let up = at - y;
                if h.rho >= round(up) {
                    return None;
                }
                let band = up.rem_euclid(TOWER_TURN as i64);
                Some(if band < COURSE && up > 0 {
                    colour::GOLD
                } else if slit && (48..168).contains(&band) && up < tall - 90 {
                    look.glass
                } else {
                    colour::WHITE
                })
            });
        }
        if s.far && h.rho < WITHIN {
            s.fill(y, y + tall, colour::WHITE);
        }
        let stairs = Winding {
            r: (STAIRS, WITHIN + 6.0),
            // (So that who comes along the skywalk steps onto the floor, not
            // into the hole in it.)
            from: 0.195,
            rise: TOWER_TURN,
            top: tall,
        };
        stairs.paint(h, y, s);
        for up in [0, SKYWALK, tall] {
            if s.far {
                break;
            }
            let edge = if up == tall { 150.0 } else { WITHIN + 6.0 };
            if h.rho < edge && !(up > 0 && stairs.opens(h, up)) {
                s.fill(
                    y + up - if up == 0 { PLATE } else { FLOOR },
                    y + up,
                    colour::CREAM,
                );
            }
        }
        if h.rho < 13.0 {
            s.fill(y, y + tall + 40, look.crystal);
        }
        self.door(h.a, h.b, (0.0, 24.0), y, s);
        if h.rho < 13.0 {
            s.fill(y, y + tall + 40, look.crystal);
        }
        // The way through for the skywalk, across.
        if h.a.abs() < 24.0 && h.rho > STAIRS && !s.far {
            s.clear(y + SKYWALK, y + SKYWALK + 76);
            stairs.paint_low(h, y + SKYWALK, s);
        }
        let top = y + tall;
        if (140.0..150.0).contains(&h.rho) {
            s.fill(top, top + COURSE, colour::WHITE);
            s.fill(top + COURSE, top + COURSE + PLATE, colour::GOLD);
        }
        // Pillars, and the halo on them.
        let post = off_nearest(h.turn, 6.0, 128.0).abs() < 7.0;
        if (120.0..136.0).contains(&h.rho) && post {
            s.fill(top, top + 100, colour::WHITE);
        }
        let ring = ball(20.0, h.rho - 128.0);
        if ring > 3.0 {
            s.fill(
                top + 104 - ring as i64,
                top + 104 + ring as i64,
                colour::GOLD,
            );
        }
        if self.seed & 1 == 0 && h.rho < 124.0 {
            self.dome(h, (124.0, 0.9), top + 100, (6.0, look.glass), s);
        }
        if h.rho < 14.0 {
            let up = 112 + 150 + 9 * (14.0 - h.rho) as i64;
            s.fill(top + 40, top + up, look.crystal);
        }
    }

    /// Where someone lives: round, of two or three storeys, a garden on its
    /// roof.
    fn home(&self, h: &Here, look: &Palette, s: &mut Stack) {
        let (y, tall) = (self.y, self.tall);
        const R: f64 = 100.0;
        let floors = tall / STOREY;
        let stairs = Winding {
            r: (48.0, R - 10.0),
            from: 0.3,
            rise: HOME_TURN,
            top: tall,
        };
        if h.rho < R {
            s.fill(y - PLATE, y, colour::CREAM);
        }
        if h.rho >= R - 14.0 {
            // (Widest halfway up, as if thrown on a wheel.)
            let round = |up: i64| {
                let t = up as f64 / tall as f64;
                R - 6.0 + 72.0 * t * (1.0 - t)
            };
            let window = off_nearest(h.turn, 10.0, R).abs() < 17.0;
            s.by((y, y + tall), COURSE, |at| {
                if h.rho >= round(at - y) {
                    return None;
                }
                let up = (at - y).rem_euclid(STOREY);
                Some(match up {
                    24..60 if window => look.glass,
                    72.. => look.accent,
                    _ => colour::WHITE,
                })
            });
        }
        for k in 1..=floors {
            let up = k * STOREY;
            let edge = if k == floors { R + 8.0 } else { R - 6.0 };
            if h.rho < edge && !stairs.opens(h, up) {
                s.fill(y + up - FLOOR, y + up, colour::WHITE);
            }
        }
        stairs.paint(h, y, s);
        self.door(h.a, h.b, (R - 24.0, 19.0), y, s);
        if s.far && h.rho < R - 14.0 {
            s.fill(y, y + tall, colour::WHITE);
        } else if h.rho < 16.0 {
            // Furnished: a round table and its lamp, a bed upstairs.
            s.fill(y, y + COURSE + PLATE, colour::PLANKS);
            if h.rho < 6.0 {
                s.fill(y + COURSE + PLATE, y + 2 * COURSE, colour::LAMP);
            }
            s.fill(y + STOREY, y + STOREY + 2 * PLATE, look.accent);
        }
        // Some have a dome over it all, others a garden that hangs over its
        // edge.
        let top = y + tall;
        if self.seed.is_multiple_of(3) {
            // (High enough over the stairs to stand up in.)
            let eaves = top + 4 * COURSE;
            if (R - 14.0..R).contains(&h.rho) {
                s.fill(top, eaves, colour::WHITE);
            }
            self.dome(h, (R + 4.0, 0.7), eaves, (6.0, look.glass), s);
            if h.rho < 8.0 {
                let up = eaves + (0.7 * (R + 4.0)) as i64;
                s.fill(up - 12, up + 36, colour::GOLD);
            }
            return;
        }
        if (R - 8.0..R + 8.0).contains(&h.rho) {
            let hedge = [colour::LEAF_PINK, colour::LEAF_LIGHT, colour::LEAF_WHITE];
            let of = hedge[(self.seed / 3 % 3) as usize];
            s.fill(top, top + COURSE, colour::WHITE);
            s.fill(top + COURSE, top + COURSE + 2 * PLATE, of);
            if h.rho >= R {
                let k = (h.turn * 40.0) as u64;
                let down = (rnd(self.seed, 60 + k) % 5) as i64 * COURSE;
                s.lay(top + COURSE - down, top + COURSE, of);
            }
        }
        if (R - 40.0..R - 8.0).contains(&h.rho)
            && !(0.05..0.62).contains(&h.turn)
            && !stairs.opens(h, tall)
        {
            s.lay(top, top + PLATE, colour::TURF);
        }
    }

    /// The house of everyone, in the middle: a round hall in a ring of
    /// pillars, a gallery round it inside, and a tree under its glass dome.
    fn hall(&self, h: &Here, look: &Palette, s: &mut Stack) {
        let y = self.y;
        const R: f64 = 214.0;
        const WALL: i64 = 17 * COURSE;
        // Steps all round, and its floor: rings of white, gold and more.
        let up = plates(((296.0 - h.rho) / 3.0).min(16.0));
        let ring = h.rho as i64 / 20;
        let of = match ring {
            3 | 9 => colour::GOLD,
            5 | 6 | 13 => look.accent,
            k if k % 2 == 0 => colour::WHITE,
            _ => colour::CREAM,
        };
        s.fill(y, y + up, of);
        let y = y + 16;
        let door = h.a.abs().min(h.b.abs()) < 30.0;
        if (R - 16.0..R).contains(&h.rho) {
            let window = off_nearest(h.turn, 32.0, R).abs() < 13.0;
            s.by((y, y + WALL), COURSE, |at| {
                Some(match at - y {
                    0..24 => look.accent,
                    108..180 if window => look.glass,
                    192.. => colour::GOLD,
                    _ => colour::WHITE,
                })
            });
            if door && !s.far {
                let half = h.a.abs().min(h.b.abs());
                s.clear(y, y + 52 + ball(30.0, half) as i64);
            }
        }
        // Pillars, and the roof on them.
        let post = off_nearest(h.turn + 1.0 / 48.0, 24.0, 262.0);
        if DVec2::new(post, h.rho - 262.0).length() < 11.0 {
            s.fill(y, y + 156, colour::WHITE);
            s.fill(y + 144, y + 156, colour::GOLD);
        }
        if (R - 16.0..284.0).contains(&h.rho) {
            s.fill(y + 156, y + 156 + FLOOR, colour::WHITE);
            if h.rho > 272.0 {
                s.fill(y + 156 + FLOOR, y + 188, colour::GOLD);
            } else if h.rho > R {
                s.lay(y + 156 + FLOOR, y + 156 + FLOOR + PLATE, colour::TURF);
            }
        }
        // The gallery, up a stair by one of the doors.
        if s.far && h.rho < R - 16.0 {
            s.fill(y, y + WALL, colour::WHITE);
        } else if (142.0..R - 6.0).contains(&h.rho) {
            const UP: f64 = 108.0;
            let t = ((h.turn - 0.035) / 0.18).min(1.0);
            if t > 0.0 {
                let top = y + plates(UP * t);
                let under = if t < 0.5 { y } else { top - FLOOR };
                s.fill(under, top, colour::CREAM);
                if h.rho < 152.0 && t >= 1.0 {
                    s.fill(top, top + COURSE, colour::WHITE);
                    s.fill(top + COURSE, top + COURSE + PLATE, colour::GOLD);
                }
            }
            // On pillars.
            let post = off_nearest(h.turn, 16.0, 150.0).abs() < 6.0;
            if post && h.rho < 153.0 && h.turn > 0.215 {
                s.fill(y, y + UP as i64 - FLOOR, colour::WHITE);
            }
        }
        // A bench round the tree's bed.
        if (44.0..64.0).contains(&h.rho) && !door {
            s.fill(y, y + 10, colour::PLANKS);
        } else if h.rho < 44.0 {
            s.lay(y - PLATE, y, colour::TURF);
            // The tree itself, as old as the city.
            let trunk = 11.0 + 10.0 * (1.0 - smooth(0.0, 40.0, h.rho));
            if h.rho < 13.0 {
                s.lay(y, y + 150, colour::BARK);
            } else if h.rho < trunk + 4.0 {
                s.lay(y, y + 16, colour::BARK);
            }
        }
        for (up, r) in [(150, 86.0), (196, 60.0)] {
            // (Leaves in two tiers, ragged at their edges.)
            let r = r * (0.88 + 0.12 * (off_nearest(h.turn, 7.0, 7.0).abs()));
            let half = (0.42 * ball(r, h.rho)) as i64;
            s.lay(
                y + up - half / 2,
                y + up + half,
                [colour::LEAF_LIGHT, colour::LEAF_PINK][(up > 160) as usize],
            );
        }
        self.dome(h, (R, 1.0), y + WALL, (16.0, look.glass), s);
        // Its spire, that's seen from far off.
        if h.rho < 26.0 {
            let k = 1.0 - h.rho / 26.0;
            let from = y + WALL + ball(R - 18.0, h.rho) as i64;
            let top = y + WALL + R as i64 + (560.0 * k * k) as i64;
            s.by((from, top.max(from)), COURSE, |at| {
                let light = (at - y).rem_euclid(144) < 36 && at > y + WALL + R as i64 + 40;
                Some(if light { look.crystal } else { colour::GOLD })
            });
        }
    }

    /// A round pool, warm, with a walk under arches round it.
    fn baths(&self, h: &Here, look: &Palette, s: &mut Stack) {
        let y = self.y;
        const WALL: i64 = 96;
        // Steps up to the walk, and down into the water.
        let up = plates((190.0 - h.rho).min(28.0));
        if h.rho < 190.0 {
            s.fill(y, y + up, colour::CREAM);
        }
        let y = y + 28;
        if h.rho < 118.0 {
            let down = plates(((118.0 - h.rho) / 2.2).min(24.0));
            s.clear(y - down, y);
            let tiles =
                [look.accent, colour::WHITE][(h.rho as usize / 20 + (h.turn * 24.0) as usize) % 2];
            s.fill(y - down - PLATE, y - down, tiles);
            if h.rho > 34.0 {
                s.put(y - down, y - PLATE, Stuff::Water);
            }
        }
        // A fountain in the middle: bowls one over another.
        if h.rho < 34.0 {
            s.fill(y - 24, y + 4, colour::WHITE);
            if h.rho < 9.0 {
                s.fill(y, y + 60, colour::GOLD);
                s.fill(y + 60, y + 72, look.crystal);
            }
            if h.rho < 24.0 {
                s.fill(y + 36, y + 44, colour::WHITE);
            }
        }
        if (138.0..172.0).contains(&h.rho) {
            let n = 18.0;
            for r in [143.0, 167.0] {
                let x = off_nearest(h.turn + 0.5 / n, n, r).abs();
                if (h.rho - r).abs() < 5.5 {
                    // Arches between its pillars.
                    let gap = std::f64::consts::PI * r / n;
                    let high = 40 + ball(gap - 6.0, gap - x) as i64;
                    let from = if x < 6.0 { y } else { y + high };
                    s.fill(from.min(y + WALL - FLOOR), y + WALL, colour::WHITE);
                }
            }
            s.fill(y + WALL - FLOOR, y + WALL, colour::WHITE);
            let edge = !(146.0..164.0).contains(&h.rho);
            if edge {
                s.fill(y + WALL, y + WALL + PLATE, colour::GOLD);
            } else {
                s.lay(y + WALL, y + WALL + 2 * PLATE, colour::LEAF_LIGHT);
            }
        }
    }

    /// Shelves of books in rings under a dome, tables to read at, light from
    /// tall windows.
    fn library(&self, h: &Here, look: &Palette, s: &mut Stack) {
        let y = self.y;
        const R: f64 = 172.0;
        const WALL: i64 = 13 * COURSE;
        if h.rho < R + 12.0 {
            s.fill(y, y + 2 * PLATE, colour::CREAM);
        }
        let y = y + 2 * PLATE;
        let door = h.b.abs() < 26.0;
        if (R - 16.0..R).contains(&h.rho) {
            let window = off_nearest(h.turn, 20.0, R).abs() < 13.0;
            s.by((y, y + WALL), COURSE, |at| {
                Some(match at - y {
                    24..132 if window => look.glass,
                    144.. => colour::GOLD,
                    _ => colour::WHITE,
                })
            });
            if door && !s.far {
                s.clear(y, y + 56 + ball(26.0, h.b) as i64);
            }
        }
        // (Not all of glass: books don't like the sun.)
        self.dome(h, (R, 0.8), y + WALL, (12.0, look.glass), s);
        if h.rho >= 80.0 && h.rho < R - 6.0 && off_nearest(h.turn, 12.0, h.rho).abs() >= 7.0 {
            let hi = y + WALL + (0.8 * ball(R, h.rho)) as i64;
            s.fill(hi - 2 * PLATE, hi, look.accent);
        }
        if s.far {
            if h.rho < R - 16.0 {
                s.fill(y, y + WALL, colour::WHITE);
            }
            return;
        }
        // The shelves, with ways through.
        let through = off_nearest(h.turn, 8.0, h.rho).abs() < 24.0;
        for (r, high) in [(130.0, 7), (90.0, 4)] {
            if (r - 8.0..r + 8.0).contains(&h.rho) && !through {
                let k = (h.turn * r * 0.63) as i64;
                s.by((y, y + high * COURSE), PLATE, |at| {
                    let up = (at - y).div_euclid(PLATE);
                    if up % 6 == 0 || up == 3 * high - 1 {
                        return Some(colour::PLANKS_DARK);
                    }
                    const BOOKS: [Colour; 6] = [
                        colour::DARK_RED,
                        colour::DARK_BLUE,
                        colour::DARK_GREEN,
                        colour::TAN,
                        colour::PURPLE,
                        colour::TEAL,
                    ];
                    Some(BOOKS[(hash2(self.seed, k, up / 6) % 6) as usize])
                });
            }
        }
        if (34.0..54.0).contains(&h.rho) && !through {
            s.fill(y + 8, y + 16, colour::PLANKS);
            if h.rho > 42.0 && h.rho < 50.0 {
                s.fill(y, y + 8, colour::PLANKS_DARK);
            }
        }
        if h.rho < 12.0 {
            s.fill(y, y + 40, colour::WHITE);
            s.fill(y + 40, y + 64, look.crystal);
        }
    }

    /// Rows of seats going up round a stage, a shell over that.
    fn theatre(&self, h: &Here, look: &Palette, s: &mut Stack) {
        let y = self.y;
        if h.rho >= 190.0 {
            return;
        }
        s.fill(y - PLATE, y, colour::CREAM);
        // The seats are to the front of it, looking back at the stage; one
        // comes in between the two, from either side.
        let aisle = off_nearest(h.turn + 1.0 / 16.0, 8.0, h.rho).abs() < 14.0;
        if h.rho > 78.0 && h.a > 14.0 {
            let row = ((h.rho - 78.0) / 20.0) as i64;
            let seat = (h.rho - 78.0).rem_euclid(20.0) >= 10.0;
            // (Two steps to a row in the aisles.)
            let up = if aisle {
                row * COURSE + if seat { COURSE } else { COURSE / 2 }
            } else {
                (row + 1) * COURSE
            };
            s.fill(y, y + up, colour::WHITE);
            if !aisle && seat {
                s.fill(y + up - PLATE, y + up, look.accent);
            }
        }
        if h.rho < 64.0 {
            s.fill(y, y + COURSE, colour::PLANKS);
        }
        // A quarter of a ball, open to them.
        let back = DVec2::new(h.a + 20.0, h.b).length();
        if h.a < -20.0 && back < 104.0 {
            let (lo, hi) = (ball(88.0, back), ball(104.0, back));
            let rib = off_nearest(h.turn, 18.0, back).abs() < 6.0;
            let c = if rib { colour::GOLD } else { colour::WHITE };
            s.fill(y + if lo > 0.0 { lo as i64 } else { 0 }, y + hi as i64, c);
        }
    }

    /// Glass from the ground up, over beds of flowers and a pond.
    fn glasshouse(&self, h: &Here, look: &Palette, s: &mut Stack) {
        let y = self.y;
        const R: f64 = 184.0;
        if h.rho < R {
            let path = h.b.abs() < 26.0 || (88.0..116.0).contains(&h.rho);
            let c = if path { colour::CREAM } else { colour::TURF };
            s.lay(y - PLATE, y, c);
        }
        self.dome(h, (R, 0.95), y, (14.0, look.glass), s);
        if s.far {
            return;
        }
        if h.b.abs() < 26.0 && h.rho > R - 40.0 {
            s.clear(y, y + 56 + ball(26.0, h.b) as i64);
        }
        // A pond in a rim, in the middle.
        if h.rho < 44.0 {
            s.fill(y, y + COURSE, colour::WHITE);
            if h.rho < 34.0 {
                s.clear(y + PLATE, y + COURSE);
                s.put(y + PLATE, y + 2 * PLATE, Stuff::Water);
            }
        }
    }

    /// A small dome on pillars, to sit under.
    fn pavilion(&self, h: &Here, look: &Palette, s: &mut Stack) {
        let y = self.y;
        if h.rho < 70.0 {
            s.fill(y, y + 2 * PLATE, colour::CREAM);
        }
        let y = y + 2 * PLATE;
        let post = off_nearest(h.turn + 1.0 / 16.0, 8.0, 52.0);
        if DVec2::new(post, h.rho - 52.0).length() < 7.5 {
            s.fill(y, y + 72, colour::WHITE);
        }
        if h.rho < 64.0 {
            let (lo, hi) = (0.7 * ball(48.0, h.rho), 0.7 * ball(64.0, h.rho));
            let top = y + 76 + hi as i64;
            s.fill(y + 72 + lo as i64, top.max(y + 80), look.accent);
            if h.rho < 8.0 {
                s.fill(top, top + 24, colour::GOLD);
            }
        }
        if (26.0..38.0).contains(&h.rho) && h.a < 14.0 {
            s.fill(y, y + 10, colour::PLANKS);
        } else if h.rho < 8.0 {
            s.fill(y, y + 18, look.crystal);
        }
    }

    /// A sail on a mast that drinks the light: like a leaf, swelling out.
    fn sail(&self, h: &Here, _: &Palette, s: &mut Stack) {
        let (y, tall) = (self.y, self.tall);
        if h.rho < 34.0 {
            s.fill(y, y + plates(34.0 - h.rho) / 2, colour::WHITE);
        }
        if h.rho < 11.0 {
            s.fill(y, y + tall, colour::WHITE);
            s.fill(y + tall, y + tall + 24, colour::GOLD);
        }
        let from = 0.14 * tall as f64;
        let high = tall as f64 - from;
        if !(-8.0..96.0).contains(&h.a) {
            return;
        }
        s.by((y + plates(from), y + tall), PLATE, |at| {
            let t = ((at - y) as f64 - from) / high;
            let leaf = 4.0 * t * (1.0 - t);
            let half = 160.0 * leaf.sqrt() * (1.12 - 0.4 * t);
            let across = h.b.abs() / half.max(1.0);
            if across >= 1.0 {
                return None;
            }
            let out = 74.0 * leaf * (1.0 - 0.5 * across * across);
            if (h.a - out).abs() > 8.0 {
                return None;
            }
            let rib = h.b.abs() < 6.0 || half - h.b.abs() < 14.0;
            let line = ((at - y) / PLATE) % 18 == 0;
            Some(if rib {
                colour::GOLD
            } else if line {
                colour::MEDIUM_BLUE
            } else {
                colour::DARK_BLUE
            })
        });
    }
}

impl Winding {
    /// The first steps on from a floor at `y` that's just been cleared over.
    fn paint_low(&self, h: &Here, y: i64, s: &mut Stack) {
        if let Some(up) = self.first(h)
            && up < 76.0
        {
            let top = y + plates(up);
            s.fill((top - 5 * PLATE).max(y), top, colour::WHITE);
        }
    }
}
