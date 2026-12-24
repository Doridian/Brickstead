//! The rock over one spot of hell, from the abyss to the crust: its slabs, and
//! what's burnt or molten of them.

use super::*;

/// The depths at (x, z).
pub fn hell_ground(seed: u64, x: i64, z: i64) -> Rock {
    rock_at(seed, x, z, 0, &Near::new(seed, (x, x + 1), (z, z + 1)))
}

/// The same with what's near given, and as seen from so far off that it's
/// drawn in cells `cell` big: without what's finer than those, which would
/// only be noise.
pub(super) fn rock_at(seed: u64, x: i64, z: i64, cell: i64, near: &Near) -> Rock {
    let spot = Spot {
        seed,
        s: seed ^ HELL_SALT,
        p: DVec2::new(x as f64, z as f64),
        cell,
        near,
        urban: city::ruins(seed, x as f64, z as f64),
    };
    let holes = spot.holes();
    let up = spot.height(&holes);
    let of = spot.kinds();
    let (land, roof, site) = spot.shape(up, &of);
    let (spout, falls) = spot.falls();
    let (land, roof) = spot.hang((land, roof), site, &of, spout, &holes);
    let layers = spot.caves(land, up, roof, &holes);
    let Layers {
        deep,
        lid,
        land,
        roof,
        loft,
        vault,
        crust,
        ..
    } = spot.broken(layers, &holes);

    let whole = |v: f64| (LAVA_LEVEL as f64 + v).floor() as i64;
    let deep = whole(deep);
    let lid = whole(lid).max(deep);
    let land = whole(land).max(lid);
    let roof = whole(roof).max(land);
    let loft = whole(loft).max(roof);
    let vault = whole(vault).max(loft);
    let shell_from = whole(crust);
    let crust = HELL_TOP.max(vault);
    let (roof, loft, vault) = if holes.hole < 0.0 {
        (crust, crust, crust)
    } else {
        (roof, loft, vault)
    };

    let (patch, [mut top, under, shell]) = spot.colours(&of, land - LAVA_LEVEL, spout, holes.hole);
    // What a city's made of the ground, where that's whole.
    let whole = holes.pit > 0.0 && holes.hole > 0.0;
    let city = (spot.urban > -0.05 && whole)
        .then(|| city::ruined_ground(seed, x, z, cell > 0))
        .flatten();
    let mut land = land;
    let ruin = city.map(|g| {
        (land, top) = (g.height.max(lid), g.top);
        Ruined {
            tile: g.tile,
            heap: g.heap,
        }
    });
    let fall = falls.and_then(|(high, low)| {
        let to = if low { UNDER_LEVEL } else { LAVA_LEVEL };
        let from = if high { roof } else { lid };
        (from > to).then_some((to, from))
    });
    Rock {
        deep,
        lid,
        land,
        roof,
        loft,
        vault,
        crust,
        shell_from,
        kind: of.kind,
        much: of.much,
        crimson: of.crimson,
        top,
        under,
        shell,
        edge: holes.pit.min(holes.hole),
        patch,
        fall,
        ruin,
    }
}

/// What the rock over one spot is worked out from.
struct Spot<'a> {
    seed: u64,
    /// Its noise's own.
    s: u64,
    p: DVec2,
    cell: i64,
    near: &'a Near,
    /// How far into a ruined city it is.
    urban: f64,
}

/// Where it's broken through.
struct Holes {
    /// How far it is to the edge of a hole in the land, of one in the roof,
    /// and of one right through that.
    pit: f64,
    split: f64,
    hole: f64,
    /// How much the first two are open, 0 at the edge to 1 in the middle.
    open: f64,
    up_open: f64,
}

/// How much of each kind of ground there is, and which it is.
struct Kinds {
    basalt: f64,
    crimson: f64,
    glass: f64,
    ash: f64,
    kind: Burnt,
    much: f64,
}

/// How high each layer is, over the lava's level: see [`Rock`].
struct Layers {
    deep: f64,
    lid: f64,
    land: f64,
    roof: f64,
    loft: f64,
    vault: f64,
    crust: f64,
    /// Where the middle of any loft is, and the level of what's molten under
    /// the land.
    mid: f64,
    under: f64,
}

/// How near an edge `off` away is, from 0 at `wide` to 1 at it.
fn lip(off: f64, wide: f64) -> f64 {
    let k = (1.0 - off.max(0.0) / wide).max(0.0);
    k * k
}

impl Spot<'_> {
    /// Noise with waves this long, if they show.
    fn wave(&self, k: u64, long: f64) -> f64 {
        if long < 2.5 * self.cell as f64 {
            return 0.0;
        }
        gradient2(self.s ^ k, self.p.x / long, self.p.y / long)
    }

    fn holes(&self) -> Holes {
        let (p, near) = (self.p, self.near);
        let (mut pit, mut split, mut hole) = (REACH, REACH, REACH);
        let (mut open, mut up_open) = (0.0f64, 0.0f64);
        let into = |off: f64, wide: f64| (-off / wide).clamp(0.0, 1.0);
        for r in &near.rifts {
            let (off, wide) = r.off(p);
            pit = pit.min(off);
            open = open.max(into(off, wide));
            if r.up {
                // (Narrower up there, and gone where it's narrow.)
                let off = off + 30.0;
                split = split.min(off);
                up_open = up_open.max(into(off, 0.8 * wide));
            }
        }
        for d in &near.domes {
            let off = d.off(p);
            split = split.min(off);
            up_open = up_open.max(into(off, 0.75 * d.r));
        }
        for d in &near.shafts {
            hole = hole.min(d.off(p));
        }
        Holes {
            pit,
            split,
            hole,
            open,
            up_open,
        }
    }

    /// How high the land is over the lava, before what it's of shapes it.
    fn height(&self, &Holes { pit, hole, .. }: &Holes) -> f64 {
        let (seed, p) = (self.seed, self.p);
        let wave = |k, long| self.wave(k, long);
        // How high over the lava, about.
        let broad = broad(seed, p);
        // Smooth along the shore, so that's one line and not a lot of specks;
        // and there's a bank there, up out of the lava and down into it.
        let up = broad + 18.0 * wave(10, 150.0) * smooth(30.0, 180.0, broad.abs());
        // No lava by a hole in the land, to run into it; and under a way in
        // there's a mound to come down on.
        let dry = smooth(REACH - 20.0, 130.0, pit);
        let up = up + (up.max(170.0) - up) * dry;
        let mound = smooth(380.0, -120.0, hole);
        let up = up + (up.max(190.0) - up) * mound;
        let bank = |v: f64| 24.0 * smooth(3.0, 40.0, v);
        let up = up + bank(up) - bank(-up);
        // (A city was built on level ground.)
        let own = city::ruined_land(self.urban);
        let up = if own > 0.0 {
            up + (city::ruins_level(seed, p.x, p.y) - LAVA_LEVEL as f64 - up) * own
        } else {
            up
        };
        // (What's under the lava can't be seen: it's no deeper than it need be.)
        if up < 0.0 {
            260.0 * up / (260.0 - up)
        } else {
            up
        }
    }

    fn kinds(&self) -> Kinds {
        let wave = |k, long| self.wave(k, long);
        // Ragged where they meet, in bays, tongues and nooks.
        let rough = |k: u64| 0.1 * wave(k, 420.0) + 0.045 * wave(k ^ 16, 130.0);
        let a = wave(1, 3600.0) + rough(2);
        let b = wave(3, 3000.0) + rough(4);
        // How much of each there is; it's what there's most of.
        // (All a city left is ash.)
        let bare = 1.0 - city::ruined_land(self.urban);
        let basalt = smooth(0.0, 0.3, -a) * bare;
        let crimson = smooth(0.0, 0.3, a) * bare;
        let glass = smooth(0.0, 0.3, b) * (1.0 - basalt) * (1.0 - crimson) * bare;
        let ash = 1.0 - basalt.max(crimson).max(glass);
        let (kind, much) = if basalt > 0.5 {
            (Burnt::Basalt, basalt)
        } else if crimson > 0.5 {
            (Burnt::Crimson, crimson)
        } else if glass > 0.5 {
            (Burnt::Obsidian, glass)
        } else {
            (Burnt::Ash, ash)
        };
        Kinds {
            basalt,
            crimson,
            glass,
            ash,
            kind,
            much,
        }
    }

    /// The land, the roof, and the middle of the basalt column that's here,
    /// if one is: `up` with what each kind of ground makes of it.
    fn shape(&self, up: f64, of: &Kinds) -> (f64, f64, DVec2) {
        let (seed, s, p, cell) = (self.seed, self.s, self.p, self.cell);
        let &Kinds {
            basalt,
            crimson,
            glass,
            ..
        } = of;
        let wave = |k, long| self.wave(k, long);
        let mut land = up;

        // The roof hangs lower or higher by region, with folds in it.
        let folds = 1.0 - 2.4 * wave(21, 760.0).abs();
        let mut roof =
            ROOF + fbm2(
                seed ^ ROOF_SALT,
                p.x,
                p.y,
                &[(4400.0, 760.0), (1350.0, 420.0)],
            ) - 260.0 * folds.max(0.0) * folds.max(0.0)
                + 40.0 * wave(22, 170.0);

        // Where in a basalt column's cell it is, if in any: each is one height.
        let mut site = p;
        if basalt > 0.0 && cell < 80 {
            // The column it's in: the nearest of points strewn on a grid.
            const W: f64 = 46.0;
            let (gx, gz) = ((p.x / W).floor() as i64, (p.y / W).floor() as i64);
            let mut best = (f64::MAX, 0u64);
            for j in gz - 1..=gz + 1 {
                for i in gx - 1..=gx + 1 {
                    let k = hash2(s ^ 5, i, j);
                    let c = DVec2::new(
                        (i as f64 + pick(k, 1, 0.15, 0.85)) * W,
                        (j as f64 + pick(k, 2, 0.15, 0.85)) * W,
                    );
                    let d = c.distance_squared(p);
                    if d < best.0 {
                        best = (d, k);
                        site = c;
                    }
                }
            }
            // (Its steps keep to their side of the lava's level, and are lower
            // by the shore.)
            let step = ((up / 48.0).floor() + 0.5) * 48.0;
            let step = step + pick(best.1, 3, -50.0, 65.0) * smooth(40.0, 220.0, up.abs());
            land += (step - up) * basalt;
            // And they hang from the roof as they stand on the ground.
            let long = pick(best.1, 4, 0.0, 1.0);
            let hang = (roof / 90.0).floor() * 90.0 - long * long * long * 210.0;
            roof += (hang - roof) * basalt;
            site = if basalt > 0.5 { site } else { p };
        }
        if glass > 0.0 {
            // Ridges of it, sharp along the top, and as sharp hanging down.
            let blade = |k: u64| {
                let v = 1.0 - 2.4 * gradient2(s ^ k, p.x / 260.0, p.y / 260.0).abs();
                v.max(0.0) * v.max(0.0)
            };
            let where_ = smooth(-0.1, 0.35, gradient2(s ^ 7, p.x / 620.0, p.y / 620.0));
            land += blade(6) * 230.0 * where_ * glass * smooth(20.0, 160.0, up);
            roof -= blade(26) * 420.0 * where_ * glass;
        }
        if crimson > 0.0 {
            // Swollen masses.
            let swell = 0.5 - gradient2(s ^ 27, p.x / 330.0, p.y / 330.0).abs();
            roof -= 260.0 * swell.max(0.0) * crimson;
        }
        (land, roof, site)
    }

    /// Lava falling: how near the lip it comes from is, and the fall here,
    /// if one is (whether it's from the roof, and to the caves). All it needs
    /// is a smooth lip to come from.
    fn falls(&self) -> (f64, Option<(bool, bool)>) {
        let (p, near) = (self.p, self.near);
        let mut spout = 0.0f64;
        let mut falls = None;
        for f in near.falls.iter() {
            let off = f.off(p);
            if off < 1.0 {
                falls = Some((f.high, f.low));
            }
            if off < 4.0 && f.high {
                spout = spout.max(1.0 - off / 4.0);
            }
        }
        (spout, falls)
    }

    /// The land and the roof with what hangs from that, what's by a hole,
    /// and the pillars between them.
    fn hang(
        &self,
        (mut land, mut roof): (f64, f64),
        site: DVec2,
        of: &Kinds,
        spout: f64,
        &Holes {
            pit, split, hole, ..
        }: &Holes,
    ) -> (f64, f64) {
        let (s, p, cell, near) = (self.s, self.p, self.cell, self.near);
        let basalt = of.basalt;
        let wave = |k, long| self.wave(k, long);
        if cell < 60 {
            let where_ = smooth(-0.15, 0.4, wave(23, 900.0)) * smooth(0.25, 0.0, spout);
            if where_ > 0.0 {
                roof -= drips(s ^ DRIP_SALT, p, 330.0 * where_) * (1.0 - 0.7 * basalt);
            }
        }
        roof -= 90.0 * spout * spout;
        // Over a city it's high enough for all that stands there.
        roof += (city::ruins_roof() - roof).max(0.0) * smooth(-0.04, 0.05, self.urban);
        // The land falls away towards a hole in it, the roof rises to one.
        land -= 70.0 * lip(pit, 150.0);
        let rise = 170.0 * lip(split, 240.0) + 330.0 * lip(hole, 260.0);
        roof = roof.max(land + ROOM) + rise;

        // Pillars: the ground goes up and the roof comes down.
        let gap = roof - land;
        let (mut rises, mut sinks) = (0.0f64, 0.0f64);
        for g in &near.piers {
            let k = g.meet(site);
            rises = rises.max(k * g.share);
            sinks = sinks.max(k * (1.0 - g.share));
        }
        if rises > 0.0 {
            // (Its foot is out of the lava or well under it, as a shore is.)
            land += rises * gap;
            roof -= sinks * gap;
        }
        (land, roof)
    }

    /// The caves under the land, wide halls with pillars left standing, and
    /// those in the roof, smaller and dry.
    fn caves(&self, land: f64, up: f64, roof: f64, holes: &Holes) -> Layers {
        let (seed, p, cell, hole) = (self.seed, self.p, self.cell, holes.hole);
        let c = seed ^ CAVE_SALT;
        let cave = |k: u64, long: f64| gradient2(c ^ k, p.x / long, p.y / long);
        let halls = cave(1, 1700.0) + 0.55 * cave(2, 620.0) + 0.2 * cave(3, 210.0) + 0.2;
        let under = UNDER_LEVEL as f64 - LAVA_LEVEL as f64;
        let deep = under - 110.0
            + 300.0 * cave(4, 800.0)
            + 110.0 * cave(5, 260.0)
            + 260.0 * (0.12 - halls).max(0.0);
        let mut lid = under - 90.0 + 1050.0 * smooth(-0.05, 0.75, halls) + 90.0 * cave(6, 240.0);
        if cell < 60 {
            lid -= drips(c, p, 230.0);
        }
        let mut lid = lid.min(land.min(up) - THICK);
        let mut deep = deep.max((ABYSS - LAVA_LEVEL + 60) as f64);
        if lid < deep + 30.0 {
            // (Solid.)
            (deep, lid) = (deep.min(lid), deep.min(lid));
        }

        let lofts = cave(11, 1500.0) + 0.6 * cave(12, 560.0) + 0.2 * cave(13, 190.0) + 0.02;
        let mid = LOFTS + 260.0 * cave(14, 2300.0);
        let tall = smooth(0.0, 0.6, lofts);
        let mut loft = mid - 230.0 * tall + 55.0 * cave(15, 230.0);
        let mut vault = mid + 480.0 * tall + 60.0 * cave(16, 280.0);
        if cell < 60 {
            vault -= drips(c ^ 9, p, 170.0);
        }
        let crust = CRUST
            + 170.0 * cave(17, 2400.0)
            + 70.0 * cave(18, 520.0)
            // Higher round a way in.
            + 230.0 * lip(hole, 170.0);
        vault = vault.min(crust - THICK);
        loft = loft.max(roof + THICK);
        if lofts <= 0.0 || vault < loft + 40.0 {
            (loft, vault) = (mid.max(roof + THICK), mid.max(roof + THICK));
        }
        Layers {
            deep,
            lid,
            land,
            roof,
            loft,
            vault,
            crust,
            mid,
            under,
        }
    }

    /// The layers where they're broken through.
    fn broken(&self, of: Layers, holes: &Holes) -> Layers {
        let Layers {
            mut deep,
            mut lid,
            mut land,
            mut roof,
            mut loft,
            mut vault,
            crust,
            mid,
            under,
        } = of;
        let &Holes {
            pit,
            split,
            hole,
            open,
            up_open,
        } = holes;
        let wave = |k, long| self.wave(k, long);
        // Down a rift are the caves under it, with
        // the land's edge fallen in here and there for a way down.
        if pit < 0.0 {
            let fallen = smooth(-0.1, 0.25, wave(31, 700.0));
            let slope = fallen * (1.0 - open * 1.3).max(0.0);
            // (In ledges.)
            let ledge = slope * (land - deep) / 84.0;
            let ledge = ledge.floor() + smooth(0.25, 0.75, ledge - ledge.floor());
            deep = deep.min(under + 60.0).max(deep + ledge * 84.0);
            lid = deep.max(lid).max(land);
            land = lid;
        }
        if split < 0.0 && hole > 0.0 {
            let high = roof + (mid + 420.0 - roof) * (1.0 - (1.0 - up_open) * (1.0 - up_open));
            vault = vault.max(high).min(crust - THICK).max(roof);
            roof = vault;
            loft = vault;
        }
        if hole < 0.0 {
            roof = crust;
            loft = crust;
            vault = crust;
        }
        Layers {
            deep,
            lid,
            land,
            roof,
            loft,
            vault,
            crust,
            mid,
            under,
        }
    }

    /// How patchy it is, and the colours of the land's top (`over` the
    /// lava), the roof's underside and the crust.
    fn colours(&self, of: &Kinds, over: i64, spout: f64, hole: f64) -> (f64, [Colour; 3]) {
        let (s, p, cell) = (self.s, self.p, self.cell);
        let &Kinds {
            basalt,
            crimson,
            glass,
            ash,
            kind,
            ..
        } = of;
        let wave = |k, long| self.wave(k, long);
        // Its colour: from one kind's to the next by way of what's between,
        // each running into the other in patches.
        let patch = 0.2 * wave(11, 300.0) + 0.16 * wave(12, 85.0);
        let v = 1.0 - ash + patch;
        let ground = if v < 0.26 {
            // (Darker in places.)
            if wave(13, 900.0) + 1.5 * patch > 0.34 {
                colour::CINDER
            } else {
                colour::ASH
            }
        } else if crimson > basalt.max(glass) {
            if v < 0.6 {
                colour::SCORCHED
            } else {
                colour::DARK_RED
            }
        } else if v < 0.52 {
            colour::CINDER
        } else if basalt > glass || v < 0.72 {
            colour::BASALT
        } else {
            colour::OBSIDIAN
        };
        let shore = over as f64 + 40.0 * patch;
        let top = if over < 2 * PLATE || shore < 13.0 {
            colour::MAGMA
        } else if shore < 62.0 {
            colour::LAVA_CRUST
        } else if shore < 100.0 && ground != colour::OBSIDIAN {
            colour::BASALT
        } else if kind == Burnt::Basalt || cell > 20 {
            ground
        } else {
            // Fields of cracks with the glow coming through, down by the lava.
            let low = 1.0 - smooth(120.0, 420.0, over as f64);
            let wide = 0.07 * low * smooth(0.12, 0.4, wave(9, 1100.0));
            // (No hairlines: they'd be specks from further off.)
            if wide < 0.025 {
                ground
            } else {
                let crack = gradient2(s ^ 8, p.x / 420.0, p.y / 420.0).abs();
                if crack < wide {
                    colour::MAGMA
                } else if crack < 2.2 * wide + 0.03 * patch {
                    colour::LAVA_CRUST
                } else {
                    ground
                }
            }
        };
        // The roof's as the ground is, but for the ash, which doesn't stick to
        // it; and it glows where lava comes through.
        let under = if spout > 0.62 + 0.2 * patch {
            colour::MAGMA
        } else if spout > 0.4 + 0.3 * patch {
            colour::LAVA_CRUST
        } else {
            match ground {
                colour::ASH => colour::CINDER,
                colour::CINDER => colour::BASALT,
                c => c,
            }
        };
        // The crust's cracked, and glows round the ways in, to find them by.
        let wide = 0.055 * smooth(0.0, 0.35, wave(42, 1500.0));
        let seam = if wide < 0.02 {
            1.0
        } else {
            wave(41, 640.0).abs() / wide
        };
        let rim = hole + 90.0 * patch;
        let shell = if rim < 34.0 || seam < 1.0 {
            colour::MAGMA
        } else if rim < 90.0 || seam < 2.4 {
            colour::LAVA_CRUST
        } else if patch > 0.03 {
            colour::CINDER
        } else {
            colour::BASALT
        };
        (patch, [top, under, shell])
    }
}

/// The columns of a section, and of all over and under it.
pub(super) struct Columns {
    pub(super) rocks: Vec<Rock>,
    /// What stands there, or reaches in.
    pub(super) features: Vec<Feature>,
    /// The iron that grows there.
    pub(super) limbs: Vec<city::Limb>,
}

impl Columns {
    /// Those at `origin`, kept a while: the sections over one another are
    /// mostly made together, by different threads.
    pub(super) fn at(seed: u64, origin: I64Vec3) -> Arc<OnceLock<Self>> {
        static KEPT: Kept<Arc<OnceLock<Columns>>> = Kept::new(64);
        let kept = KEPT.get((seed, origin.x, origin.z), Default::default);
        kept.get_or_init(|| {
            let near = Near::new(
                seed,
                (origin.x, origin.x + SIZE),
                (origin.z, origin.z + SIZE),
            );
            let at = |o: i64, i: i64| o + i * STUD + STUD / 2;
            let rocks = (0..N * N)
                .map(|k| rock_at(seed, at(origin.x, k % N), at(origin.z, k / N), 0, &near))
                .collect();
            let (x, z) = (origin.x, origin.z);
            let mut features = Vec::new();
            hell_features(seed, (x, x + SIZE), (z, z + SIZE), |f| features.push(f));
            let mut limbs = Vec::new();
            city::ruin_roots(seed, (x, x + SIZE), (z, z + SIZE), |l| limbs.push(*l));
            Self {
                rocks,
                features,
                limbs,
            }
        });
        kept
    }
}
