use super::*;

/// The shares of each kind of weather over a stretch of world and time.
fn shares() -> std::collections::HashMap<Weather, f64> {
    let mut count = std::collections::HashMap::new();
    let mut n = 0.0;
    for i in 0..60 {
        for j in 0..60 {
            let (x, z) = (i as f64 * 37_000.0, j as f64 * 41_000.0);
            for t in [0.0, 900.0, 4000.0, 47_000.0] {
                let kind = at(7, x, z, t, None).kind(0.0, sand(7, x, z, t, None));
                *count.entry(kind).or_insert(0.0) += 1.0;
                n += 1.0;
            }
        }
    }
    count.values_mut().for_each(|v| *v /= n);
    count
}

/// Over a stretch of world and time, the weather is mostly fair but all of
/// it comes, and it differs from place to place.
#[test]
fn weather_varies_over_place_and_time() {
    let count = shares();
    eprintln!("{count:?}");
    let share = |w| *count.get(&w).unwrap_or(&0.0);
    assert!(
        share(Weather::Clear) + share(Weather::Cloudy) > 0.6,
        "{count:?}"
    );
    assert!(share(Weather::Clear) > 0.2, "{count:?}");
    assert!(share(Weather::Rain) > 0.06, "{count:?}");
    assert!(share(Weather::Storm) > 0.015, "{count:?}");
    assert!(share(Weather::Sandstorm) > 0.004, "{count:?}");
}

/// A map of the weather, for looking at: `MAP=out.ppm SECS=.. AT=x,z`.
#[test]
#[ignore]
fn draw_a_map() {
    let var = |k: &str| std::env::var(k).ok();
    let secs: f64 = var("SECS").map_or(5000.0, |s| s.parse().unwrap());
    let seed: u64 = var("SEED").map_or(55, |s| s.parse().unwrap());
    let step: f64 = var("STEP").map_or(2000.0, |s| s.parse().unwrap());
    let at_: Vec<f64> = var("AT")
        .unwrap_or("0,0".into())
        .split(',')
        .map(|v| v.parse().unwrap())
        .collect();
    let n = 480;
    let mut out = format!("P6 {} {n} 255\n", 2 * n).into_bytes();
    for j in 0..n {
        for side in 0..2 {
            for i in 0..n {
                let x = at_[0] + (i - n / 2) as f64 * step;
                let z = at_[1] + (j - n / 2) as f64 * step;
                let l = at(seed, x, z, secs, None);
                let mix = |a: [f32; 3], b: [f32; 3], t: f32| {
                    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t.clamp(0.0, 1.0))
                };
                let c = if side == 0 {
                    let c = mix([0.2, 0.5, 0.25], [0.95; 3], l.cover);
                    let c = mix(c, [0.8, 0.8, 1.0], 0.5 * l.veil);
                    let c = mix(c, [0.1, 0.2, 0.9], 0.8 * l.rain);
                    mix(c, [0.9, 0.1, 0.1], 0.8 * l.storm)
                } else {
                    let [wx, wz] = l.wind.map(|v| 0.5 + v / 1600.0);
                    [wx, wz, l.tower]
                };
                out.extend(c.map(|v: f32| (v.clamp(0.0, 1.0) * 255.0) as u8));
            }
        }
    }
    std::fs::write(var("MAP").unwrap(), out).unwrap();
}

/// Where and when a front (or whatever `SEEK` says) comes over, for looking
/// at.
#[test]
#[ignore]
fn find_weather() {
    let seed: u64 = std::env::var("SEED").map_or(55, |s| s.parse().unwrap());
    let seek = std::env::var("SEEK").unwrap_or("squall".into());
    let mut found = 0;
    for k in 0..4000 {
        let secs = 40_000.0 + 45.0 * (k % 80) as f64;
        let (i, j) = (k / 80 % 10 - 5, k / 800 - 2);
        let (x, z) = (i as f64 * 30_000.0, j as f64 * 30_000.0);
        let ground = crate::biome::natural_height(seed, x, z);
        let l = at(seed, x, z, secs, None);
        let is = match seek.as_str() {
            "squall" => l.storm > 0.9 && l.blows() > 600.0,
            "veil" => l.veil > 0.9 && l.rain == 0.0 && l.cover > 0.6,
            "fog" => l.fog > 0.6,
            "twister" => whirl::twisters(seed, x, z, secs, None)
                .iter()
                .any(|t| t.down > 0.9),
            _ => whirl::hurricane(seed, x, z, secs, None).is_some(),
        };
        if is && (ground > 20.0) {
            eprintln!(
                "{seek}: {x},{ground:.0},{z} at {secs} ({})",
                at(seed, x, z, secs - 250.0, None).kind(0.0, 0.0).name()
            );
            found += 1;
            if found > 12 {
                break;
            }
        }
    }
}

/// Forced weather is what was asked for, everywhere but for what's in one
/// place; and every kind has its name.
#[test]
fn forced_weather_is_what_was_asked_for() {
    for w in Weather::ALL {
        assert_eq!(Weather::by_name(w.name()), Some(w));
        if w.is_local() {
            continue;
        }
        let forced = Some(Forced::from(w));
        assert_eq!(at(7, 0.0, 0.0, 5.0, forced), Look::forced(w));
        let (fire, ash) = depths(7, 0.0, 0.0, 0.0, forced);
        assert_eq!((fire > 0.5, ash), (w == Weather::Firestorm, 0.0));
        if w == Weather::Firestorm {
            continue;
        }
        let snow = snow(7, DVec3::ZERO, &Default::default(), forced);
        let sand = sand(7, 0.0, 0.0, 0.0, forced);
        assert_eq!(Look::forced(w).kind(snow, sand), w);
    }
}

/// The depths have both kinds of theirs, and quiet.
#[test]
fn the_depths_have_storms_ash_and_quiet() {
    let deep: Vec<_> = (0..3600)
        .map(|i| {
            let (x, z) = ((i % 60) as f64 * 9000.0, (i / 60) as f64 * 9000.0);
            depths(7, x, z, 50.0, None)
        })
        .collect();
    let part = |f: &dyn Fn(&(f32, f32)) -> bool| {
        deep.iter().filter(|d| f(d)).count() as f64 / deep.len() as f64
    };
    assert!((0.05..0.35).contains(&part(&|d| d.0 > 0.5)));
    assert!((0.1..0.6).contains(&part(&|d| d.1 > 0.5)));
}

fn most_apart(a: Look, b: Look) -> f32 {
    let d = |a: f32, b: f32| (a - b).abs();
    let wind = d(a.wind[0], b.wind[0]).max(d(a.wind[1], b.wind[1])) / 1000.0;
    d(a.cover, b.cover)
        .max(d(a.rain, b.rain))
        .max(d(a.storm, b.storm))
        .max(d(a.tower, b.tower))
        .max(d(a.veil, b.veil))
        .max(d(a.fog, b.fog))
        .max(wind)
}

/// Nowhere, and at no time, does the weather jump: neither from one step to
/// the next nor from one moment to the next.
#[test]
fn weather_goes_on_smoothly_over_place_and_time() {
    let mut worst = (0.0f32, 0.0f32);
    for k in 0..1500 {
        let h = mix(k);
        let x = (h % 3_000_000) as f64 - 1_500_000.0;
        let z = (mix(h) % 3_000_000) as f64 - 1_500_000.0;
        let secs = 40_000.0 + (mix(h ^ 5) % 200_000) as f64;
        let mut was = [at(7, x, z, secs, None); 2];
        for i in 1..400 {
            let i = i as f64;
            let there = at(7, x + 17.0 * i, z + 10.0 * i, secs, None);
            let then = at(7, x, z, secs + 0.07 * i, None);
            worst.0 = worst.0.max(most_apart(was[0], there));
            worst.1 = worst.1.max(most_apart(was[1], then));
            was = [there, then];
        }
    }

    assert!(worst.0 < 0.05 && worst.1 < 0.05, "{worst:?}");
}

/// A low's cold front comes along with it: under it are the squalls, behind
/// it it's clear, and a while later the same line is further on, by how far
/// the wind took it.
#[test]
fn a_front_moves_along_and_it_clears_behind_it() {
    let mut seen = 0;
    for cell in 0..60 {
        let secs = 30_000.0 + 977.0 * cell as f64;
        let near = air::near(7, cell as f64 * 230_000.0, 0.0, secs);
        for low in near.iter().flatten().filter(|s| s.deep > 0.75) {
            let later = air::near(7, low.x, low.z, secs + 60.0);
            let Some(then) = later.iter().flatten().find(|s| s.own == low.own) else {
                continue;
            };
            let r = 0.45 * low.reach;
            let (ax, az) = low.on_front(r, 0.0);
            let (bx, bz) = then.on_front(r, 0.0);
            let (g0, g1) = (air::gone(7, secs), air::gone(7, secs + 60.0));
            let went = ((bx + g1.0 - ax - g0.0).powi(2) + (bz + g1.1 - az - g0.1).powi(2)).sqrt();
            assert!((10_000.0..30_000.0).contains(&went), "{went}");
            // (Others may be about too: only where they aren't.)
            let on = low.on_front(r, -4000.0);
            let behind = low.on_front(r, -55_000.0);
            let on = air::at(7, on.0, on.1, secs);
            let behind = air::at(7, behind.0, behind.1, secs);
            if behind.behind > 0.5 && on.towers > 0.7 {
                assert!(behind.towers < 0.4 || near.iter().flatten().count() > 1);
                seen += 1;
            }
        }
    }
    assert!(seen > 5, "only {seen}");
}

/// Tornadoes and hurricanes come, but are rare, and none is near where
/// players start; and a tornado is told of well before it's down.
#[test]
fn what_turns_is_rare_and_away_from_the_start() {
    let (mut down, mut eyes, mut n) = (0, 0, 0);
    for k in 0..60_000u64 {
        let h = mix(k ^ 0x77);
        let x = (h % 6_000_000) as f64 - 3_000_000.0;
        let z = (mix(h) % 6_000_000) as f64 - 3_000_000.0;
        let secs = (mix(h ^ 5) % 400_000) as f64;
        let near = whirl::twisters(9, x, z, secs, None);
        let close = |t: &&whirl::Twister| (t.x - x).hypot(t.z - z) < 30_000.0;
        for t in near.iter().filter(close).filter(|t| t.down > 0.5) {
            down += 1;
            assert!(t.omen > 0.3 && t.x.hypot(t.z) > 25_000.0);
            let before = whirl::twisters(9, x, z, secs - 60.0, None);
            assert!(whirl::omen_at(&before, t.x, t.z) > 0.0 || t.down < 1.0 || before.is_empty());
        }
        eyes += whirl::hurricane(9, x, z, secs, None).is_some_and(|h| h.strong > 0.5) as u32;
        n += 1;
        let home = whirl::twisters(9, 0.0, 0.0, secs, None);
        assert!(home.iter().all(|t| t.x.hypot(t.z) > 25_000.0));
    }
    let share = |v: u32| v as f64 / n as f64;
    eprintln!("tornado near {}, hurricane {}", share(down), share(eyes));
    assert!(down > 0 && share(down) < 0.004, "{down}");
    assert!(eyes > 0 && share(eyes) < 0.03, "{eyes}");
}

/// Air goes up over an angry volcano, more than over a quiet one's; and up
/// the side of a hill the wind blows on.
#[test]
fn air_rises_over_volcanoes() {
    let v = crate::volcano::near(55, (-200_000, 200_000), (-200_000, 200_000), 0)
        .find(|v| !v.underwater)
        .unwrap();
    let secs = 500.0;
    let now = lift::Now {
        seed: 55,
        secs,
        forced: None,
        hour: 0.0,
        look: Look::default(),
    };
    let over = now.at(DVec3::new(v.x as f64, v.lava as f64 + 600.0, v.z as f64));
    let far = now.at(DVec3::new(v.x as f64 + 60_000.0, 9500.0, v.z as f64));
    assert!(over > 100.0 && far.abs() < 60.0, "{over} {far}");
}

/// How long it takes to look: `cargo test --release how_long -- --ignored`.
#[test]
#[ignore]
fn how_long_it_takes() {
    let n = 200_000;
    let t = std::time::Instant::now();
    let mut sum = 0.0;
    for k in 0..n {
        let (i, j) = (k % 64, k / 64 % 64);
        let secs = 50_000.0 + (k / 4096) as f64;
        sum += at(7, i as f64 * 4000.0, j as f64 * 4000.0, secs, None).cover;
    }
    eprintln!("{:?} each ({sum})", t.elapsed() / n as u32);
}
