//! What stands on an island or on hell's ground, piece by piece.

use super::*;

/// Something standing in one of the realms.
#[derive(Clone, Copy, Debug)]
pub struct Feature {
    pub what: What,
    /// The middle of its foot, on the ground.
    pub at: DVec3,
    /// How tall, and how far across from its middle.
    pub tall: f64,
    pub wide: f64,
    pub colour: Colour,
    pub(super) seed: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Tree,
    Flower,
    Crystal,
    Pillar,
    Well,
    Fungus,
    Snag,
    Rib,
    /// An arch of rock (or crystal), worn through.
    Arch,
    /// A needle of rock.
    Needle,
}

impl Feature {
    /// Its rough shape from far off: boxes, and their colours; more of them
    /// if it's `fine`.
    pub fn boxes(&self, fine: bool) -> Vec<(DVec3, DVec3, Colour)> {
        let b = |from: f64, to: f64, wide: f64, c: Colour| {
            let side = DVec3::new(wide, 0.0, wide);
            (
                self.at - side + DVec3::Y * from,
                self.at + side + DVec3::Y * to,
                c,
            )
        };
        let (t, w) = (self.tall, self.wide);
        match self.what {
            What::Tree => {
                let tree = Tree::new(self);
                let mid = tree.lean / 4.0;
                let mut out = vec![b(0.0, t - w * 0.9, 9.0, tree.bark)];
                let mid = DVec3::new(mid.x, 0.0, mid.y);
                out[0].0 += mid;
                out[0].1 += mid;
                // Each blob: a cross of two broad boxes, and two narrower
                // and taller through its middle.
                let parts: &[[f64; 3]] = if fine {
                    &[
                        [0.95, 0.38, 0.6],
                        [0.6, 0.38, 0.95],
                        [0.68, 0.72, 0.68],
                        [0.38, 0.95, 0.38],
                    ]
                } else {
                    &[[0.8, 0.72, 0.8]]
                };
                for (at, r) in tree.blobs {
                    out.extend(parts.iter().map(|&p| {
                        let half = DVec3::from(p) * DVec3::new(r, r / SQUAT, r);
                        (at - half, at + half, self.colour)
                    }));
                }
                out
            }
            What::Crystal => {
                let cuts: &[f64] = if fine {
                    &[0.0, 0.25, 0.5, 0.72, 0.86, 1.0]
                } else {
                    &[0.0, 0.5, 1.0]
                };
                let mut out = Vec::new();
                for s in spikes(self) {
                    for c in cuts.windows(2) {
                        let (mid, r) = s.across((c[0] + c[1]) / 2.0);
                        let r = r.max(5.0) * 0.9;
                        out.push((
                            self.at + DVec3::new(mid.x - r, c[0] * s.tall, mid.y - r),
                            self.at + DVec3::new(mid.x + r, c[1] * s.tall, mid.y + r),
                            s.colour,
                        ));
                    }
                }
                out
            }
            What::Fungus => {
                let f = Fungus::new(self);
                let stems = f.stems.iter().flat_map(|s| {
                    // Two boxes a stem: up to its middle, and on.
                    let (a, m, b) = (s.at(0.0), s.at(0.5), s.at(1.0));
                    let r = DVec3::new(s.thick.0, 0.0, s.thick.0);
                    [(a, m), (m, b)]
                        .map(|(a, b)| (a.min(b) - r * 0.8, a.max(b) + r * 0.8, colour::CREAM))
                });
                let caps = f.caps.iter().map(|c| {
                    let r = c.wide * 0.85;
                    (
                        c.at + DVec3::new(-r, c.kind.rise() * c.wide * 0.1 - 8.0, -r),
                        c.at + DVec3::new(r, c.kind.rise() * c.wide * 0.8, r),
                        c.colour,
                    )
                });
                stems.chain(caps).collect()
            }
            What::Snag => vec![b(0.0, t * 0.75, w * 0.5, self.colour)],
            What::Pillar => vec![b(0.0, t, w, self.colour)],
            What::Needle => {
                let lean = self.lean();
                [0.0, 0.25, 0.5, 0.75, 1.0]
                    .windows(2)
                    .map(|k| {
                        let mid = lean * (k[0] + k[1]) / 2.0;
                        let mut b = b(
                            k[0] * t,
                            k[1] * t,
                            needle((k[0] + k[1]) / 2.0) * w,
                            self.colour,
                        );
                        b.0 += DVec3::new(mid.x, 0.0, mid.y);
                        b.1 += DVec3::new(mid.x, 0.0, mid.y);
                        b
                    })
                    .collect()
            }
            What::Arch => {
                // Its two legs, and stones from one up over to the other.
                let along = way(self.seed, 1);
                const RING: [(f64, f64); 7] = [
                    (-0.9, 0.0),
                    (-0.85, 0.35),
                    (-0.6, 0.65),
                    (0.0, 0.86),
                    (0.6, 0.65),
                    (0.85, 0.35),
                    (0.9, 0.0),
                ];
                RING.iter()
                    .map(|&(a, y)| {
                        let mid = self.at + DVec3::new(along.x * a * w, y * t, along.y * a * w);
                        let r = DVec3::new(0.2 * w + 6.0, 0.2 * t, 0.2 * w + 6.0);
                        (mid - r, mid + r, self.colour)
                    })
                    .collect()
            }
            What::Flower | What::Well | What::Rib => Vec::new(),
        }
    }

    /// How far off its foot a needle's tip is.
    fn lean(&self) -> DVec2 {
        way(self.seed, 1) * pick(self.seed, 2, 0.0, 0.22) * self.tall
    }

    pub(super) fn draw(&self, c: &mut Canvas) {
        let (at, t, w, h) = (self.at, self.tall, self.wide, self.seed);
        let side = DVec3::new(w, 0.0, w);
        let flat = |p: DVec3| DVec2::new(p.x - at.x, p.z - at.z);
        match self.what {
            What::Flower => {
                let piece = match self.colour {
                    c if colour::is_crystal(c) && h >> 30 & 3 == 0 => "crystal_2x2",
                    c if colour::is_crystal(c) => "crystal_1x1",
                    // Its turf's colour: grass.
                    colour::TURF if h >> 30 & 3 == 0 => "grass_tall",
                    colour::TURF => "grass_short",
                    _ if h >> 31 & 1 == 0 => "flower_tall",
                    _ => "flower",
                };
                let corner = at.floor().as_i64vec3() - I64Vec3::new(STUD / 2, 0, STUD / 2);
                let colour = if self.colour == colour::TURF {
                    colour::GREEN
                } else {
                    self.colour
                };
                c.loose.push((piece, corner, colour));
            }
            What::Tree => self.draw_tree(c),
            What::Crystal => {
                for s in spikes(self) {
                    let (a, b) = (s.foot, s.foot + s.lean);
                    let r = DVec2::splat(s.thick * 1.6);
                    let (lo, hi) = (a.min(b) - r, a.max(b) + r);
                    c.draw(
                        at + DVec3::new(lo.x, -12.0, lo.y),
                        at + DVec3::new(hi.x, s.tall, hi.y),
                        |p| {
                            let (mid, r) = s.across(((p.y - at.y) / s.tall).clamp(0.0, 1.0));
                            let v = flat(p) - mid;
                            // Six-sided.
                            let (x, y) = (v.dot(s.turn).abs(), v.perp_dot(s.turn).abs());
                            (x.max(x * 0.5 + y * 0.866) < r).then_some(s.colour)
                        },
                    );
                }
            }
            What::Pillar => {
                // Standing whole, with a golden capital, or broken off.
                let broken = h % 3 == 0;
                let reach = side + 10.0;
                c.draw(at - reach.with_y(8.0), at + reach.with_y(t), |p| {
                    let v = flat(p).abs();
                    let y = p.y - at.y;
                    let cap = !broken && y > t - 16.0;
                    let foot = y < 12.0;
                    if cap || foot {
                        return (v.max_element() < w + 5.0).then_some(if cap {
                            colour::GOLD
                        } else {
                            colour::LIGHT_GREY
                        });
                    }
                    let jag = if broken {
                        ((v.x * 3.0 + v.y * 5.0) % 24.0) - 4.0
                    } else {
                        0.0
                    };
                    (v.length() < w && y < t - jag).then_some(colour::WHITE)
                });
            }
            What::Well => self.draw_well(c),
            What::Fungus => {
                let f = Fungus::new(self);
                f.stems.iter().for_each(|s| s.draw(c));
                // (No cap stands on the ground.)
                c.foot = None;
                f.caps.iter().for_each(|cap| cap.draw(c, h));
            }
            What::Snag => {
                // A burnt tree: a trunk and a few bare limbs.
                let limb = |c: &mut Canvas, a: DVec3, b: DVec3, r: f64| {
                    let grow = DVec3::splat(r + 5.0);
                    c.draw(a.min(b) - grow, a.max(b) + grow, |p| {
                        let ab = b - a;
                        let k = ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
                        let r = r * (1.0 - 0.6 * k);
                        ((a + ab * k - p).length() < r).then_some(self.colour)
                    });
                };
                let tip = at + DVec3::new(way(h, 1).x * w * 0.3, t, way(h, 1).y * w * 0.3);
                limb(c, at - DVec3::Y * 6.0, tip, 13.0);
                for k in 0..3 + h % 3 {
                    let from = at.lerp(tip, pick(h, 20 + k, 0.35, 0.85));
                    let d = way(h, 30 + k) * pick(h, 40 + k, 0.5, 1.0) * w;
                    limb(c, from, from + DVec3::new(d.x, d.length() * 0.8, d.y), 8.0);
                }
            }
            What::Needle => {
                let lean = self.lean();
                let reach = side * 1.4 + DVec3::new(lean.x.abs(), 0.0, lean.y.abs());
                c.draw(
                    at - reach - DVec3::Y * 40.0,
                    at + reach + DVec3::Y * t,
                    |p| {
                        let k = ((p.y - at.y) / t).max(0.0);
                        let rough =
                            1.0 + 0.45 * gradient2(h, (p.x + p.y) / 42.0, (p.z - p.y) / 42.0);
                        ((flat(p) - lean * k).length() < needle(k) * w * rough)
                            .then_some(self.colour)
                    },
                );
            }
            What::Arch => {
                let along = way(h, 1);
                let thick = pick(h, 3, 0.2, 0.32);
                let reach = side * 1.15;
                c.draw(
                    at - reach - DVec3::Y * 60.0,
                    at + reach + DVec3::Y * t,
                    |p| {
                        let v = flat(p);
                        let (a, b) = (v.dot(along) / w, v.perp_dot(along) / w);
                        let y = ((p.y - at.y) / t).max(0.0);
                        let worn = 0.09 * gradient2(h, (p.x + p.y) / 48.0, (p.z - p.y) / 48.0);
                        let ring = (a * a + y * y).sqrt() + worn;
                        // Thinnest at the top, and spreading at its feet.
                        let hole = 0.62 + 0.14 * y;
                        (ring < 0.98 && ring > hole && b.abs() + worn < thick * (1.0 - 0.45 * y))
                            .then_some(self.colour)
                    },
                );
            }
            What::Rib => {
                // Ribs of something huge, in pairs along its spine.
                let along = way(h, 1);
                let across = along.perp();
                for k in 0..7 {
                    let s = (k as f64 - 3.0) * 34.0;
                    let size = 1.0 - (k as f64 - 3.0).abs() * 0.12;
                    let mid = at + DVec3::new(along.x * s, 0.0, along.y * s);
                    let reach = DVec3::new(w, 0.0, w) * 1.1;
                    c.draw(
                        mid - reach - DVec3::Y * 20.0,
                        mid + reach + DVec3::Y * t,
                        |p| {
                            let v = DVec2::new(p.x - mid.x, p.z - mid.z);
                            let (a, b) = (v.dot(along), v.dot(across));
                            let q = DVec2::new(b / (w * size), (p.y - at.y) / (t * size));
                            let ring = q.length();
                            (a.abs() < 6.5
                                && ring < 1.0
                                && ring > 0.84
                                && q.y > -0.1
                                && b.abs() > 9.0)
                                .then_some(colour::CREAM)
                        },
                    );
                }
            }
        }
    }

    /// A trunk that leans as it goes up, and a crown of a few blobs.
    fn draw_tree(&self, c: &mut Canvas) {
        let (at, t, w) = (self.at, self.tall, self.wide);
        let flat = |p: DVec3| DVec2::new(p.x - at.x, p.z - at.z);
        let Tree { lean, bark, blobs } = Tree::new(self);
        let trunk = t - w * 0.9;
        let lo = at - DVec3::new(FEATURE_REACH as f64, 8.0, FEATURE_REACH as f64);
        let hi = at + DVec3::new(FEATURE_REACH as f64, trunk, FEATURE_REACH as f64);
        c.draw(lo, hi, |p| {
            let k = ((p.y - at.y) / t).max(0.0);
            let r = 11.0 - 4.0 * k + 9.0 * (1.0 - k * 7.0).max(0.0);
            (flat(p) - lean * k * k).length().lt(&r).then_some(bark)
        });
        let crown = at + DVec3::new(lean.x, t - w * 0.75, lean.y);
        let reach = DVec3::splat(w * 1.4);
        c.draw(crown - reach, crown + reach, |p| {
            let inside = blobs.iter().any(|&(b, r)| {
                let v = (p - b) * DVec3::new(1.0, SQUAT, 1.0);
                v.length_squared() < r * r
            });
            inside.then_some(self.colour)
        });
    }

    /// A kerb round a pool the aether wells up out of.
    fn draw_well(&self, c: &mut Canvas) {
        let (at, w) = (self.at, self.wide);
        let flat = |p: DVec3| DVec2::new(p.x - at.x, p.z - at.z);
        let r = w + 14.0;
        let reach = DVec3::new(r, 0.0, r);
        let rim = if self.colour == colour::CREAM {
            colour::GOLD
        } else {
            colour::WHITE
        };
        c.draw(
            at - reach - DVec3::Y * 40.0,
            at + reach + DVec3::Y * 12.0,
            |p| {
                let d = flat(p).length();
                (d < r && (p.y < at.y - 4.0 || d >= w)).then_some(rim)
            },
        );
        let n = (w / STUD as f64).ceil() as i64 + 1;
        let (sx, sz) = (
            (at.x / STUD as f64).floor() as i64,
            (at.z / STUD as f64).floor() as i64,
        );
        for z in sz - n..=sz + n {
            for x in sx - n..=sx + n {
                let mid = DVec2::new((x * STUD) as f64 + 5.0, (z * STUD) as f64 + 5.0);
                let d = mid.distance(DVec2::new(at.x, at.z));
                if d < w {
                    let y = at.y as i64 - PLATE;
                    c.pour(x, z, y, y + RISE, Fluid::Aether);
                }
            }
        }
    }
}

/// Everything that stands on the islands within a box (or reaches in).
pub fn sky_features(seed: u64, x: (i64, i64), z: (i64, i64), mut f: impl FnMut(Feature)) {
    const GRID: i64 = 110;
    let reach = FEATURE_REACH;
    let isles = Isles::near(seed, (x.0 - reach, x.1 + reach), (z.0 - reach, z.1 + reach));
    if isles.0.is_empty() {
        return;
    }
    // (Nothing stands in the way onto a bridge.)
    let bridges = bridges(
        seed,
        (x.0 - 2 * reach, x.1 + 2 * reach),
        (z.0 - 2 * reach, z.1 + 2 * reach),
    );
    let mut f = |feature: Feature| {
        if !bridges.iter().any(|b| b.blocked_by(&feature)) {
            f(feature);
        }
    };
    for gz in (z.0 - reach).div_euclid(GRID)..=(z.1 + reach).div_euclid(GRID) {
        for gx in (x.0 - reach).div_euclid(GRID)..=(x.1 + reach).div_euclid(GRID) {
            let h = hash2(seed ^ SKY_SALT, gx, gz);
            let stud = |g: i64, k: u64| {
                let v = g * GRID + (rnd(h, k) % GRID as u64) as i64;
                v.div_euclid(STUD) * STUD + STUD / 2
            };
            let (px, pz) = (stud(gx, 1), stud(gz, 2));
            for s in isles.at(px, pz) {
                let i = &isles.0[s.of];
                // (By the island's own seed: its place in the list depends
                // on the area asked about.)
                let h = rnd(h, i.seed);
                let edge = i.out(DVec2::new(px as f64, pz as f64));
                if edge > 0.93 {
                    continue;
                }
                let foot = (s.top + PLATE / 2).div_euclid(PLATE) * PLATE;
                let at = DVec3::new(px as f64, foot as f64, pz as f64);
                let one = |what, tall, wide, colour| Feature {
                    what,
                    at,
                    tall,
                    wide,
                    colour,
                    seed: h,
                };
                let flower = [
                    colour::YELLOW,
                    colour::WHITE,
                    colour::MAGENTA,
                    colour::MEDIUM_BLUE,
                ][((h >> 20) % 4) as usize];
                let roll = h % 100;
                if let Some(city) = City::of(i) {
                    // Gardens and orchards; and round it, a meadow.
                    if let Some((tall, wide, leaves)) = city.tree(px, pz, h) {
                        f(one(What::Tree, tall, wide, leaves));
                    } else if city.is_garden(px, pz, 6.0) && roll < 88 {
                        let c = if roll.is_multiple_of(3) {
                            flower
                        } else {
                            colour::TURF
                        };
                        f(one(What::Flower, 8.0, 5.0, c));
                    }
                    continue;
                }
                if s.cave {
                    // Only small ones, on the floors of caves.
                    if roll < 30 {
                        f(one(What::Flower, 8.0, 5.0, i.crystal(h)));
                    }
                    continue;
                }
                // Arches and needles of its rock, or of crystal.
                if (97..=98).contains(&roll) && edge < 0.8 && i.r > 280.0 {
                    let c = if i.kind == Isle::Crystal && h >> 24 & 1 == 0 {
                        i.crystal(h)
                    } else {
                        i.kind.ground().2
                    };
                    let size = pick(h, 9, 0.0, 1.0);
                    f(if roll == 97 {
                        let w = 70.0 + 85.0 * size;
                        one(What::Arch, w * pick(h, 10, 0.9, 1.6), w, c)
                    } else {
                        one(
                            What::Needle,
                            110.0 + 260.0 * size * size,
                            24.0 + 40.0 * size,
                            c,
                        )
                    });
                    continue;
                }
                if roll == 99 && edge < 0.75 && i.r > 300.0 {
                    f(one(
                        What::Well,
                        RISE as f64,
                        if i.great.is_some() {
                            pick(h, 9, 22.0, 56.0)
                        } else {
                            pick(h, 9, 14.0, 26.0)
                        },
                        i.kind.ground().0,
                    ));
                    continue;
                }
                match i.kind {
                    Isle::Meadow => match roll {
                        0..=17 => {
                            let c = [
                                colour::LEAF_PINK,
                                colour::LEAF_PINK,
                                colour::LEAF_WHITE,
                                colour::LEAF_LIGHT,
                            ];
                            let w = pick(h, 9, 45.0, 95.0);
                            let c = c[((h >> 24) % 4) as usize];
                            f(one(What::Tree, w * 1.5 + pick(h, 10, 60.0, 130.0), w, c));
                        }
                        18..=45 => f(one(What::Flower, 8.0, 5.0, flower)),
                        46..=98 => f(one(What::Flower, 8.0, 5.0, colour::TURF)),
                        _ => {}
                    },
                    Isle::Autumn => match roll {
                        0..=27 => {
                            let c = [
                                colour::LEAF_ORANGE,
                                colour::LEAF_RED,
                                colour::LEAF_YELLOW,
                                colour::LEAF_CORAL,
                            ];
                            let w = pick(h, 9, 45.0, 90.0);
                            let c = c[((h >> 24) % 4) as usize];
                            f(one(What::Tree, w * 1.5 + pick(h, 10, 80.0, 170.0), w, c));
                        }
                        28..=36 => f(one(What::Flower, 8.0, 5.0, colour::RED)),
                        _ => {}
                    },
                    Isle::Crystal => match roll {
                        0..=11 => {
                            let c = i.crystal(h);
                            let tall = pick(h, 9, 0.0, 1.0);
                            f(one(
                                What::Crystal,
                                60.0 + 260.0 * tall * tall,
                                22.0 + 34.0 * tall,
                                c,
                            ));
                        }
                        12..=44 => {
                            f(one(What::Flower, 8.0, 5.0, i.crystal(h)));
                        }
                        _ => {}
                    },
                    // (Done above.)
                    Isle::City => {}
                    Isle::Ruins => match roll {
                        0..=11 => f(one(
                            What::Pillar,
                            pick(h, 9, 70.0, 230.0),
                            pick(h, 10, 11.0, 18.0),
                            colour::WHITE,
                        )),
                        12..=15 => {
                            let w = pick(h, 9, 40.0, 60.0);
                            f(one(What::Tree, w * 1.4 + 70.0, w, colour::LEAF_PALE));
                        }
                        16..=24 => f(one(What::Flower, 8.0, 5.0, colour::WHITE)),
                        _ => {}
                    },
                }
            }
        }
    }
}
