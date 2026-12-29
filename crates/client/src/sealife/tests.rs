//! Of sea life as it's shown: from what the server says of it.

use brickstead_common::fauna::band::{Change, Lead, sea_variant};

use super::*;
use crate::camera::Camera;

fn now(eye: DVec3) -> Now {
    Now {
        day: 0.5,
        view: View::new(&Camera::new(eye), 1.78),
    }
}

/// `many` of `kind` at `at`, off along x for a minute.
fn band(kind: Kind, at: DVec3, many: usize) -> Band {
    let what = (Species::Sea, sea_variant(kind, 0));
    let mut b = Band::new(what, 7, at, many, 60.0);
    for k in 0..20 {
        let secs = k as f64 * 3.0;
        let lead = Lead {
            at: at + DVec3::X * 60.0 * secs,
            vel: DVec3::X * 60.0,
            clear: 400.0,
            down: 300.0,
            up: 300.0,
            alarm: 0.0,
        };
        b.change(Change::Knot(b.knot(100 + k * 90, &lead)));
    }
    b
}

fn come(tick: u32, all: Vec<(u16, Band)>) -> BandNews {
    BandNews {
        tick,
        come: all,
        ..BandNews::default()
    }
}

#[test]
fn a_shoal_is_drawn_where_the_server_has_it_and_faces_where_it_goes() {
    let (mut all, meshes) = SeaLife::new(3);
    let eye = DVec3::new(0.0, -500.0, 0.0);
    let b = band(Kind::Herring, eye - DVec3::Z * 300.0, 40);
    all.told(come(200, vec![(5, b.clone())]), eye);
    for _ in 0..90 {
        all.step(1.0 / 30.0, &now(eye), None, &[], std::iter::empty());
    }
    assert!((all.clock - 290.0).abs() < 1e-6);
    for (k, m) in all.groups[0].all.iter().enumerate().take(40) {
        assert_eq!(Some(m.at), b.place(k, all.clock));
        // To +X, that is.
        assert!(
            wrapped(m.yaw + TAU / 4.0).abs() < 0.6,
            "{k} faces {}",
            m.yaw
        );
    }
    all.pose(&now(eye).view);
    let parts = 3..3 + meshes.len();
    assert!(all.placed().count() >= 40);
    assert!(all.placed().all(|p| parts.contains(&p.0)));
    // It's what's aimed at, and its server's told which it was, and when.
    let at = all.groups[0].all[4].at;
    let hit = all
        .aimed((eye, (at - eye).normalize()), (480.0, 6.0), |_| true)
        .unwrap();
    assert!(matches!(hit.who, Who::Member { band: 5, when, .. } if when == all.clock));
    assert!(all.aimed((eye, DVec3::Z), (480.0, 6.0), |_| true).is_none());
    all.told(
        BandNews {
            tick: 291,
            gone: vec![5],
            ..BandNews::default()
        },
        eye,
    );
    assert!(all.groups.is_empty());
}

#[test]
fn the_clock_keeps_to_the_servers_without_a_jump() {
    let (mut all, _) = SeaLife::new(0);
    let eye = DVec3::ZERO;
    all.told(come(1000, Vec::new()), eye);
    let mut last = all.clock;
    for k in 0..200 {
        // (Word of it comes now sooner, now later.)
        let late = [0, 2, 1][k % 3];
        all.step(0.1, &now(eye), None, &[], std::iter::empty());
        all.told(come(1003 + 3 * k as u32 - late, Vec::new()), eye);
        let gone = all.clock - last;
        assert!((2.0..4.0).contains(&gone), "{gone}");
        last = all.clock;
    }
    assert!((all.clock - 1600.0).abs() < 3.0, "{}", all.clock);
}

#[test]
fn one_by_itself_is_drawn_like_the_rest() {
    let (mut all, _) = SeaLife::new(0);
    let eye = DVec3::ZERO;
    let stray = |x: f64| Stray {
        id: 9,
        variant: sea_variant(Kind::Clown, 0),
        at: DVec3::new(x, 0.0, -100.0),
        yaw: 0.0,
        flees: false,
    };
    for k in 0..30 {
        let s = stray(k as f64);
        all.step(1.0 / 30.0, &now(eye), None, &[], std::iter::once(s));
    }
    let (at, vel) = all.where_is(Who::One(9)).unwrap();
    assert!(at.x == 29.0 && (vel.x - 30.0).abs() < 1.0);
    all.pose(&now(eye).view);
    assert!(all.placed().count() == 2);
    all.step(0.1, &now(eye), None, &[], std::iter::empty());
    assert!(all.where_is(Who::One(9)).is_none());
}

/// Run with `cargo test --release -p brickstead-client --lib -- --ignored
/// --nocapture what_sealife_costs`.
#[test]
#[ignore = "a measurement"]
fn what_sealife_costs() {
    let eye = DVec3::new(0.0, -500.0, 0.0);
    let (mut all, _) = SeaLife::new(0);
    let kinds = [
        (Kind::Herring, 60),
        (Kind::Herring, 50),
        (Kind::Anthias, 30),
        (Kind::Minnow, 26),
        (Kind::Jelly, 12),
        (Kind::Lantern, 28),
        (Kind::Herring, 64),
        (Kind::Tuna, 11),
        (Kind::Tang, 10),
        (Kind::Manta, 3),
        (Kind::Shark, 1),
        (Kind::Anthias, 25),
    ];
    let bands = kinds.iter().enumerate().map(|(k, &(kind, many))| {
        let a = k as f64;
        let at = eye + DVec3::new(500.0 * a.sin(), 0.0, 500.0 * a.cos());
        (k as u16, band(kind, at, many))
    });
    all.told(come(100, bands.collect()), eye);
    let at = now(eye);
    let (mut step, mut pose, mut parts) = (Vec::new(), 0.0, 0);
    for _ in 0..3000 {
        let from = std::time::Instant::now();
        all.step(1.0 / 60.0, &at, None, &[eye], std::iter::empty());
        step.push(from.elapsed().as_secs_f64() * 1e6);
        let from = std::time::Instant::now();
        all.pose(&at.view);
        pose += from.elapsed().as_secs_f64() * 1e6 / 3000.0;
        parts = parts.max(all.placed().count());
    }
    let mean = step.iter().sum::<f64>() / step.len() as f64;
    step.sort_by(f64::total_cmp);
    let many: usize = all.groups.iter().map(|g| g.band.many()).sum();
    println!("in groups | step, µs (99%, most) | pose, µs | parts, most");
    println!(
        "{many} in {} | {mean:.0} ({:.0}, {:.0}) | {pose:.0} | {parts}",
        all.groups.len(),
        step[step.len() * 99 / 100],
        step[step.len() - 1]
    );
}
