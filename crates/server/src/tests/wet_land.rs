//! Where the land has water, of every kind there is, asked of worldgen: a list
//! of places to look at (`tools/wet.py`).

use std::collections::BTreeMap;

use super::*;
use brickstead_common::layer::{Layer, ROOMS_TO, SKY_FROM, SKY_TO};
use brickstead_common::water::{Fluid, Q};

/// A place with water in it, and which way one should look there (none: any).
type Place = (String, DVec3, Option<DVec3>);

/// How rivers run within `r` of the middle: the first of each kind.
fn rivers(wg: &WorldGen, r: i64) -> Vec<Place> {
    let seed = wg.seed();
    let mut found: BTreeMap<String, (DVec3, Option<DVec3>)> = BTreeMap::new();
    for (x, z) in (-r / 40..r / 40).flat_map(|j| (-r / 40..r / 40).map(move |i| (i * 40, j * 40))) {
        let Some(at) = wg.river(x, z).filter(|at| at.off < 12.0) else {
            continue;
        };
        let on = |far: f64| {
            let p = DVec2::new(x as f64, z as f64) + at.dir * far;
            wg.river(p.x as i64, p.y as i64).filter(|r| r.wet())
        };
        let biome = wg.biome(x, z).name();
        let mut note = |kind: String| {
            let p = DVec3::new(x as f64, at.level as f64, z as f64);
            let way = DVec3::new(at.dir.x, 0.0, at.dir.y);
            found.entry(kind).or_insert((p, Some(way)));
        };
        if at.spring > 0.9 {
            note("spring".into());
        }
        if roads::bridged(seed, x, z) {
            note("bridge".into());
        }
        if brickstead_worldgen::railways::covers(seed, (x, x + 10), (z, z + 10)) {
            note("railway".into());
        }
        let (Some(near), Some(far)) = (on(30.0), on(160.0)) else {
            continue;
        };
        match at.level - near.level {
            12..40 => note("fall-low".into()),
            40..120 => note("fall-middling".into()),
            120.. => note("fall-high".into()),
            _ => {}
        }
        if at.dir.dot(far.dir) < 0.2 {
            note("bend".into());
        }
        if far.width > at.width * 1.25 && at.width > 12.0 {
            note("joins".into());
        }
        if at.level > SEA_LEVEL && far.level == SEA_LEVEL {
            note("mouth".into());
        }
        match at.level - far.level {
            0 => note(format!("flat-{biome}")),
            24..80 => note(format!("steep-{biome}")),
            80.. => note(format!("torrent-{biome}")),
            _ => {}
        }
    }
    (found.into_iter())
        .map(|(k, (p, w))| (format!("river-{k}"), p, w))
        .collect()
}

/// The sea's shore in each biome.
fn shores(wg: &WorldGen, r: i64) -> Vec<Place> {
    let mut found: BTreeMap<String, DVec3> = BTreeMap::new();
    for (x, z) in (-r / 60..r / 60).flat_map(|j| (-r / 60..r / 60).map(move |i| (i * 60, j * 60))) {
        let wet = |x, z| wg.surface_height(x, z) < SEA_LEVEL;
        if !wet(x, z) || wet(x + 60, z) && wet(x, z + 60) {
            continue;
        }
        let p = DVec3::new(x as f64, SEA_LEVEL as f64, z as f64);
        let steep = wg
            .surface_height(x + 60, z)
            .max(wg.surface_height(x, z + 60));
        let kind = if steep > SEA_LEVEL + 60 {
            "cliff"
        } else {
            "shore"
        };
        found
            .entry(format!("{kind}-{}", wg.biome(x, z).name()))
            .or_insert(p);
    }
    (found.into_iter()).map(|(k, p)| (k, p, None)).collect()
}

/// The sections of `layer` round (x, z) that have the most of some fluid that
/// isn't the sea's, one a storey or so.
fn standing(
    wg: &WorldGen,
    (kind, layer): (&str, std::ops::RangeInclusive<i32>),
    (x, z): (f64, f64),
    r: i32,
) -> Vec<Place> {
    let reg = ShapeRegistry::builtin();
    let mid = SectionPos::containing(I64Vec3::new(x as i64, 0, z as i64)).0;
    let mut best: BTreeMap<(String, i32), (usize, DVec3)> = BTreeMap::new();
    for y in layer {
        for (dx, dz) in (-r..=r).flat_map(|k| (-r..=r).map(move |i| (i, k))) {
            let pos = SectionPos(IVec3::new(mid.x + dx, y, mid.z + dz));
            let section = wg.generate(&reg, pos);
            let (mut n, mut sum) = (BTreeMap::new(), BTreeMap::new());
            for (cx, cz, spans) in section.water().columns() {
                for s in spans {
                    let top = pos.origin().y + s.hi as i64 / Q;
                    if top == SEA_LEVEL || s.hi as i64 == 640 * Q {
                        continue;
                    }
                    *n.entry(format!("{:?}", s.fluid)).or_insert(0) += 1;
                    let p = pos.origin() + I64Vec3::new(cx as i64 * 10 + 5, 0, cz as i64 * 10 + 5);
                    *sum.entry(format!("{:?}", s.fluid)).or_insert(DVec3::ZERO) +=
                        p.with_y(top).as_dvec3();
                }
            }
            for (fluid, n) in n.into_iter().filter(|&(_, n)| n > 20) {
                let p = sum[&fluid] / n as f64;
                let one = best.entry((fluid, y.div_euclid(4))).or_insert((0, p));
                if n > one.0 {
                    *one = (n, p);
                }
            }
        }
    }
    let of = |((fluid, y), (_, p)): ((String, i32), (usize, DVec3))| {
        (format!("{kind}-{}{y}", fluid.to_lowercase()), p, None)
    };
    best.into_iter().map(of).collect()
}

/// From where that's seen well: the camera's place, and its yaw and pitch.
fn seen_from(server: &mut Server, p: DVec3, way: Option<DVec3>) -> Option<(DVec3, f64, f64)> {
    let near = p.as_i64vec3();
    server.load_around(WorldBox {
        min: near - 260,
        max: near + 260,
    });
    // (What's the middle of several pools may be rock: the nearest surface to it
    // with air over it, then.)
    let mut solid = Default::default();
    let mut open: Vec<(i64, I64Vec3)> = Vec::new();
    for (dx, dz) in (-24..=24).flat_map(|x| (-24..=24).map(move |z| (x, z))) {
        let (x, z) = (near.x.div_euclid(10) + dx, near.z.div_euclid(10) + dz);
        let (lo, hi) = ((near.y - 200) * Q, (near.y + 200) * Q);
        for s in server.world.fluid_spans(x, z, lo, hi) {
            let top = s.1 / Q;
            let over = (top + 3).div_euclid(4);
            if s.3 != Fluid::Aether && !server.blocked(&mut solid, (x, over, z)) {
                let to = I64Vec3::new(x * 10 + 5, top, z * 10 + 5);
                open.push(((to - near).length_squared(), to));
            }
        }
    }
    let nearest = open.iter().min_by_key(|o| o.0).map(|o| o.1);
    let (p, near) = match nearest {
        Some(to) if way.is_none() => (to.as_dvec3(), to),
        _ => (p, near),
    };
    // (Onto the water's own surface, if it's near.)
    let (x, z) = (near.x.div_euclid(10), near.z.div_euclid(10));
    let all = server
        .world
        .fluid_spans(x, z, (near.y - 80) * Q, (near.y + 80) * Q);
    let top = all
        .iter()
        .filter(|s| s.3 != Fluid::Aether)
        .map(|s| s.1 / Q)
        .max();
    let aim = p.with_y(top.unwrap_or(near.y) as f64 + 3.0);
    let along = way.unwrap_or(DVec3::X).normalize();
    let mut best: Option<(f64, DVec3)> = None;
    for turn in [0.4f64, -0.4, 2.7, -2.7, 1.3, -1.3, 2.0, -2.0] {
        let side = glam::DQuat::from_rotation_y(turn) * -along;
        for (far, up) in [(170.0, 110.0), (110.0, 75.0), (70.0, 40.0), (40.0, 25.0)] {
            let eye = aim + side * far + DVec3::Y * up;
            let (to, long) = ((eye - aim).normalize(), (eye - aim).length());
            let hit = server.world.raycast(&server.reg, aim, to, long + 15.0);
            let free = hit.map_or(long, |h| h.t.min(long) - 20.0);
            if free >= best.map_or(20.0, |b| b.0) + 1.0 {
                best = Some((free, aim + to * free));
            }
        }
    }
    let (_, eye) = best?;
    let to = (aim - eye).normalize();
    Some((
        eye,
        (-to.x).atan2(-to.z).to_degrees(),
        to.y.asin().to_degrees(),
    ))
}

/// List places with water in the worlds of some seeds (`BRICKSTEAD_DEMO`: where
/// to, as `places.txt`; `BRICKSTEAD_SEEDS`).
#[test]
#[ignore = "a list of places to look at (tools/wet.py)"]
fn wet_places() {
    let root = std::path::PathBuf::from(std::env::var("BRICKSTEAD_DEMO").unwrap());
    let seeds = std::env::var("BRICKSTEAD_SEEDS").unwrap_or("1,4,55,154415763".into());
    let seeds: Vec<u64> = seeds.split(',').map(|s| s.parse().unwrap()).collect();
    let list = |seed: u64| {
        let mut server = Server::new(seed, None);
        let wg = WorldGen::new(seed, &ShapeRegistry::builtin());
        let mut all = rivers(&wg, 14_000);
        all.extend(shores(&wg, 9_000));
        if let Some(at) = realms::nearest_city(seed, 0.0, 0.0) {
            all.extend(standing(&wg, ("heaven", SKY_FROM..=SKY_TO), at, 5));
        }
        if let Some(at) = biome::nearest(seed, 0.0, 0.0, Biome::City) {
            all.extend(standing(&wg, ("city", -2..=3), at, 7));
        }
        // (The backrooms' first floors, and hell's lakes.)
        all.extend(standing(
            &wg,
            ("rooms", ROOMS_TO - 14..=ROOMS_TO),
            (0.0, 0.0),
            4,
        ));
        let (lo, hi) = Layer::Hell.span();
        all.extend(standing(&wg, ("hell", lo..=hi), (0.0, 0.0), 3));
        let (lo, hi) = Layer::Ground.span();
        all.extend(standing(&wg, ("cave", lo..=hi.min(-1)), (0.0, 0.0), 6));
        let mut out = String::new();
        for (name, p, way) in all {
            if let Some((eye, yaw, pitch)) = seen_from(&mut server, p, way) {
                out += &format!(
                    "s{seed}-{name} {:.0} {:.0} {:.0} 100 {seed} {yaw:.0} {pitch:.0}\n",
                    eye.x, eye.y, eye.z
                );
            }
        }
        out
    };
    let lists: Vec<String> = std::thread::scope(|s| {
        let all: Vec<_> = seeds
            .iter()
            .map(|&seed| s.spawn(move || list(seed)))
            .collect();
        all.into_iter().map(|t| t.join().unwrap()).collect()
    });
    std::fs::write(root.join("places.txt"), lists.concat()).unwrap();
}
