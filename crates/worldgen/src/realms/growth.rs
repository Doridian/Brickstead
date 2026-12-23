//! What grows as a shape rather than of pieces: fungi, trees, spikes.

use super::*;

/// How thick a needle of rock is `k` of the way up, of its foot.
pub(super) fn needle(k: f64) -> f64 {
    (1.0 - k) * (1.0 - 0.45 * k) * (1.0 - 0.3 * smooth(0.0, 0.25, k)) + 0.1
}

/// How a fungus's caps are shaped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CapKind {
    Dome,
    /// Wide and flat.
    Parasol,
    /// Tall and pointed.
    Bell,
    /// Turned up, its rim the highest.
    Funnel,
}

impl CapKind {
    /// How high it goes over the top of its stem, in its radius.
    pub(super) fn rise(self) -> f64 {
        match self {
            CapKind::Dome => 0.42,
            CapKind::Parasol => 0.18,
            CapKind::Bell => 0.8,
            CapKind::Funnel => 0.4,
        }
    }
}

pub(super) struct Cap {
    pub(super) kind: CapKind,
    /// The top of its stem.
    pub(super) at: DVec3,
    pub(super) wide: f64,
    pub(super) colour: Colour,
}

impl Cap {
    /// Hollow under, with glowing spots by `seed`.
    pub(super) fn draw(&self, c: &mut Canvas, seed: u64) {
        let w = self.wide;
        let rise = self.kind.rise() * w;
        let reach = DVec3::new(w, 0.0, w);
        let (lo, hi) = (
            self.at - reach - DVec3::Y * (w * 0.4 + 12.0),
            self.at + reach + DVec3::Y * (rise + 24.0),
        );
        c.draw(lo, hi, |p| {
            let v = p - self.at;
            let d = DVec2::new(v.x, v.z).length() / w;
            let over = 1.0 - d * d;
            if over <= 0.0 {
                return None;
            }
            // From where to where it's cap here, and how much of that is
            // its underside (never spotted).
            let (lo, hi, under) = match self.kind {
                CapKind::Dome => {
                    let lip = if d > 0.8 { w * 0.1 } else { 0.0 };
                    let lo = over * rise - 2.0 - w * 0.12 - lip;
                    (lo - w * 0.1, over * rise + 8.0, w * 0.1)
                }
                CapKind::Parasol => {
                    let lo = over * rise - 2.0 - w * 0.06;
                    (lo - 4.0, over * rise + 8.0, 4.0)
                }
                CapKind::Bell => {
                    let top = (1.0 - d) * (1.0 + 0.6 * d) * rise + 8.0;
                    (top - 14.0 - w * 0.3, top, w * 0.12)
                }
                CapKind::Funnel => {
                    let top = d * d * rise + 8.0;
                    (top - 10.0 - w * 0.1, top, 4.0)
                }
            };
            let spot = gradient2(seed, p.x / 26.0, p.z / 26.0) > 0.36;
            (v.y > lo && v.y < hi).then_some(if spot && v.y > lo + under {
                colour::FLAME
            } else {
                self.colour
            })
        });
    }
}

/// A stem: a curve from its foot to its tip by way of a point it bends
/// towards, and how thick it is at either end.
pub(super) struct Stem {
    pub(super) foot: DVec3,
    bend: DVec3,
    tip: DVec3,
    pub(super) thick: (f64, f64),
}

impl Stem {
    pub(super) fn at(&self, k: f64) -> DVec3 {
        self.foot
            .lerp(self.bend, k)
            .lerp(self.bend.lerp(self.tip, k), k)
    }

    pub(super) fn draw(&self, c: &mut Canvas) {
        const PARTS: usize = 6;
        let k = |i: usize| i as f64 / PARTS as f64;
        let thick = |k: f64| self.thick.0 + (self.thick.1 - self.thick.0) * k;
        for i in 0..PARTS {
            let (a, b) = (self.at(k(i)), self.at(k(i + 1)));
            let (ra, rb) = (thick(k(i)), thick(k(i + 1)));
            let grow = DVec3::splat(ra.max(rb));
            let ab = b - a;
            c.draw(a.min(b) - grow, a.max(b) + grow, |p| {
                let k = ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
                ((a + ab * k - p).length() < ra + (rb - ra) * k).then_some(colour::CREAM)
            });
        }
    }
}

/// A giant fungus: a stem, others growing out of it on a slant (and now
/// and then more out of those), little ones round its foot, and a cap on
/// each.
pub(super) struct Fungus {
    pub(super) stems: Vec<Stem>,
    pub(super) caps: Vec<Cap>,
}

impl Fungus {
    pub(super) fn new(f: &Feature) -> Self {
        let (at, t, w, h) = (f.at, f.tall, f.wide, f.seed);
        let kind = match rnd(h, 60) % 10 {
            0..=4 => CapKind::Dome,
            5..=6 => CapKind::Parasol,
            7..=8 => CapKind::Bell,
            _ => CapKind::Funnel,
        };
        // (No taller, cap and all, than a feature may be.)
        let t = t.min(FEATURE_TALL as f64 - 30.0 - kind.rise() * w);
        let lean = way(h, 1) * pick(h, 2, 0.0, 0.22) * t;
        let r = 9.0 + w * 0.09;
        let main = Stem {
            foot: at - DVec3::Y * 8.0,
            bend: at + DVec3::Y * t * 0.5,
            tip: at + DVec3::new(lean.x, t, lean.y),
            thick: (r + 4.0, r),
        };
        let mut out = Self {
            caps: vec![Cap {
                kind,
                at: main.tip,
                wide: w,
                colour: f.colour,
            }],
            stems: vec![main],
        };
        // Where a flared foot meets the ground.
        out.stems.push(Stem {
            foot: at - DVec3::Y * 8.0,
            bend: at + DVec3::Y * 6.0,
            tip: at + DVec3::Y * t * 0.2,
            thick: (r + 10.0, r),
        });
        // Under the rim of the cap over them.
        let under = at.y + t
            - if kind == CapKind::Funnel {
                0.0
            } else {
                w * 0.3
            };
        let branches = [0, 1, 1, 2, 2, 3, 4][(rnd(h, 61) % 7) as usize];
        for k in 0..branches {
            let h = rnd(h, 70 + k);
            let from = out.stems[0].at(pick(h, 1, 0.12, 0.6));
            if let Some((tip, wide)) = out.branch(h, at, from, r * 0.75, w, under) {
                // Another out of its side.
                if rnd(h, 2) % 5 < 2 {
                    let from = out.stems.last().unwrap().at(pick(h, 3, 0.35, 0.65));
                    out.branch(rnd(h, 4), at, from, r * 0.6, wide, tip.y - wide * 0.3);
                }
            }
        }
        // Little ones round its foot.
        for k in 0..rnd(h, 62) % 4 {
            let h = rnd(h, 80 + k);
            let d = way(h, 1) * (r + pick(h, 2, 22.0, 60.0));
            let foot = at + DVec3::new(d.x, -24.0, d.y);
            let tall = pick(h, 3, 20.0, 56.0);
            let tip = at + DVec3::new(d.x * 1.15, tall, d.y * 1.15);
            out.stems.push(Stem {
                foot,
                bend: foot.lerp(tip, 0.5),
                tip,
                thick: (8.0, 7.5),
            });
            out.caps.push(Cap {
                kind,
                at: tip,
                wide: pick(h, 4, 16.0, 28.0),
                colour: f.colour,
            });
        }
        out
    }

    /// Grow a stem out of another at `from`, on a slant and then up, with
    /// a cap a share of `wide` across, its top no higher than `under`, on a
    /// fungus standing at `at`. Its tip and cap's size; none if there's no
    /// room for it.
    fn branch(
        &mut self,
        h: u64,
        at: DVec3,
        from: DVec3,
        thick: f64,
        wide: f64,
        under: f64,
    ) -> Option<(DVec3, f64)> {
        let main = &self.caps[0];
        let kind = main.kind;
        let w = (wide * pick(h, 10, 0.3, 0.62)).max(20.0);
        let highest = under - kind.rise() * w - 16.0;
        let rise = pick(h, 11, 0.7, 1.5) * (w + 30.0);
        let y = (from.y + rise).min(highest);
        if y < from.y + 24.0 {
            return None;
        }
        // Out past the stem it's on, no further than a feature reaches.
        let d = way(h, 12);
        let away = w * 0.8 + thick + pick(h, 13, 6.0, 60.0);
        let most = FEATURE_REACH as f64 - 4.0 - w;
        let tip = DVec2::new(from.x - at.x, from.z - at.z) + d * away;
        if tip.length() > most {
            return None;
        }
        let tip = DVec3::new(at.x + tip.x, y, at.z + tip.y);
        let up = tip.y - from.y;
        // Now and then of another colour.
        let colour = match rnd(h, 14) % 6 {
            0 => colour::PURPLE,
            1 => colour::ORANGE,
            _ => main.colour,
        };
        self.stems.push(Stem {
            foot: from,
            bend: DVec3::new(
                from.x + (tip.x - from.x) * 0.85,
                from.y + up * 0.4,
                from.z + (tip.z - from.z) * 0.85,
            ),
            tip,
            thick: (thick.max(8.0), (thick * 0.8).max(7.5)),
        });
        self.caps.push(Cap {
            kind,
            at: tip,
            wide: w,
            colour,
        });
        Some((tip, w))
    }
}

/// How much flatter than round a tree's blobs are.
pub(super) const SQUAT: f64 = 1.45;

/// An island's tree: which way its trunk has bent by the top, and the blobs
/// (middle, radius) of its crown.
pub(super) struct Tree {
    pub(super) lean: DVec2,
    pub(super) bark: Colour,
    pub(super) blobs: [(DVec3, f64); 5],
}

impl Tree {
    pub(super) fn new(f: &Feature) -> Self {
        let (t, w, h) = (f.tall, f.wide, f.seed);
        let lean = way(h, 1) * pick(h, 2, 0.0, 0.18) * t;
        let crown = f.at + DVec3::new(lean.x, t - w * 0.75, lean.y);
        let blobs = std::array::from_fn(|k| {
            let k = k as u64;
            let d = way(h, 10 + k) * w * if k == 0 { 0.0 } else { 0.55 };
            let y = pick(h, 20 + k, -0.25, 0.35) * w;
            (
                crown + DVec3::new(d.x, y, d.y),
                w * pick(h, 30 + k, 0.5, 0.72),
            )
        });
        let bark = if f.colour == colour::LEAF_PINK || f.colour == colour::LEAF_WHITE {
            colour::BIRCH
        } else {
            colour::BARK_DARK
        };
        Self { lean, bark, blobs }
    }
}

/// One crystal of a cluster: six-sided, widening a little up to its
/// shoulder, and from there to a point that's off to one side.
pub(super) struct Spike {
    /// From the middle of the cluster's foot.
    pub(super) foot: DVec2,
    pub(super) lean: DVec2,
    pub(super) tall: f64,
    pub(super) thick: f64,
    /// The way one of its sides faces, and how far off its point is.
    pub(super) turn: DVec2,
    tip: DVec2,
    pub(super) colour: Colour,
}

impl Spike {
    /// Its middle, and how far that is from its sides, `u` of the way up.
    pub(super) fn across(&self, u: f64) -> (DVec2, f64) {
        const SHOULDER: f64 = 0.72;
        let mid = self.foot + self.lean * u;
        if u < SHOULDER {
            (mid, self.thick * (0.8 + 0.2 * u / SHOULDER))
        } else {
            let k = (u - SHOULDER) / (1.0 - SHOULDER);
            (mid + self.tip * k, self.thick * (1.0 - k))
        }
    }
}

/// The crystals of a cluster: bursting out from one place, one great spire
/// with little ones round it, a row like a comb, or two crossed.
pub(super) fn spikes(f: &Feature) -> Vec<Spike> {
    let (t, w, h) = (f.tall, f.wide, f.seed);
    let other = companion(f.colour);
    // Some have a few of another colour among them.
    let mixed = rnd(h, 40).is_multiple_of(6);
    let along = way(h, 41);
    let form = rnd(h, 42) % 100;
    let n = 4 + rnd(h, 43) % 4;
    (0..n)
        .map(|k| {
            let s = rnd(h, 50 + k);
            let d = way(s, 2);
            let small = pick(s, 1, 0.25, 0.7);
            // Where, leaning how (of its height), how tall and how thick.
            let (foot, lean, tall, thick) = match (form, k) {
                (0..=44, 0) => (DVec2::ZERO, d * pick(s, 4, 0.02, 0.2), 1.0, 0.45),
                (0..=44, _) => (
                    d * w * pick(s, 3, 0.35, 0.7),
                    d * pick(s, 4, 0.25, 0.75),
                    small,
                    pick(s, 5, 0.24, 0.42),
                ),
                (45..=69, 0) => (DVec2::ZERO, d * 0.05, 1.25, 0.6),
                (45..=69, _) => (
                    d * w * pick(s, 3, 0.65, 1.0),
                    d * pick(s, 4, 0.1, 0.5),
                    small * 0.5,
                    pick(s, 5, 0.2, 0.34),
                ),
                (70..=87, _) => {
                    let off = k as f64 - (n - 1) as f64 / 2.0;
                    let fall = 1.0 - 0.7 * off.abs() / n as f64 * 2.0;
                    (
                        along * off * w * 0.6 + d * w * 0.12,
                        along * off * 0.12 + d * 0.06,
                        fall * pick(s, 1, 0.75, 1.0),
                        pick(s, 5, 0.3, 0.42),
                    )
                }
                (_, 0 | 1) => {
                    let side = along * if k == 0 { 1.0 } else { -1.0 };
                    let up = if k == 0 { 1.0 } else { pick(s, 1, 0.7, 0.95) };
                    (side * w * 0.3, side * pick(s, 4, 0.3, 0.5), up, 0.42)
                }
                _ => (
                    d * w * pick(s, 3, 0.4, 0.9),
                    d * pick(s, 4, 0.1, 0.4),
                    small * 0.6,
                    pick(s, 5, 0.2, 0.32),
                ),
            };
            let (tall, thick) = ((tall * t).max(24.0), (thick * w).max(8.0));
            let most = FEATURE_REACH as f64 - 10.0 - foot.length() - 2.0 * thick;
            Spike {
                foot,
                lean: (lean * tall).clamp_length_max(most),
                tall,
                thick,
                turn: way(s, 6),
                tip: way(s, 7) * thick * 0.5,
                colour: if mixed && k % 3 == 1 { other } else { f.colour },
            }
        })
        .collect()
}
