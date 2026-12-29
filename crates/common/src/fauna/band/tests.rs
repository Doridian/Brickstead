use super::*;

fn herring(many: usize) -> Band {
    let what = (Species::Sea, sea_variant(Kind::Herring, 0));
    let mut b = Band::new(what, 77, DVec3::new(9000.0, -400.0, -50_000.0), many, 60.0);
    for k in 0..12u32 {
        let turn = k as f64 / 12.0;
        let at = b.home() + 400.0 * DVec3::new(wave(turn), 0.0, wave(turn + 0.25));
        let vel = 80.0 * DVec3::new(wave(turn + 0.25), 0.0, -wave(turn));
        let lead = Lead {
            at,
            vel,
            clear: 400.0,
            down: 200.0,
            up: 200.0,
            alarm: 0.0,
        };
        b.change(Change::Knot(b.knot(1000 + 45 * k, &lead)));
    }
    b
}

fn frightened(b: &mut Band, at: DVec3) {
    for (tick, hard) in [(1200, 0.0), (1210, 1.0), (1290, 1.0), (1330, 0.0)] {
        b.change(Change::Fear(0, b.fear(tick, at, hard)));
    }
}

#[test]
fn waves_go_up_and_down_as_a_sine_does() {
    for k in -40..80 {
        let t = k as f64 / 23.0;
        let sine = (t * std::f64::consts::TAU).sin();
        assert!((wave(t) - sine).abs() < 0.002, "{t}: {} {sine}", wave(t));
    }
}

/// Told of it over the wire, a client has each where the server does, to the
/// last bit, however late it's told and whatever it's forgotten since.
#[test]
fn whoever_is_told_of_a_band_has_each_of_them_in_the_same_place() {
    let mut mine = herring(48);
    let mid = mine.lead(1240.0).unwrap().at;
    frightened(&mut mine, mid);
    let said = crate::protocol::to_wire(&mine);
    let mut theirs: Band = crate::protocol::from_wire(&said).unwrap();
    mine.forget(1300);
    for t in [1215.0, 1235.25, 1290.0, 1300.0, 1333.3] {
        for k in 0..48 {
            assert_eq!(mine.place(k, t), theirs.place(k, t));
        }
    }
    // Taking one from among them moves none of the others.
    let was: Vec<_> = (0..48).map(|k| theirs.place(k, 1300.0)).collect();
    theirs.change(Change::Here(theirs.here() & !(1 << 7)));
    assert!(!theirs.has(7) && theirs.many() == 47);
    let now: Vec<_> = (0..48).map(|k| theirs.place(k, 1300.0)).collect();
    assert_eq!(was, now);
}

/// Another machine's numbers: if this changes, so does what a browser and a
/// server make of the same band.
#[test]
fn places_are_the_same_on_every_machine() {
    let mut b = herring(48);
    let at = b.lead(1240.0).unwrap().at;
    frightened(&mut b, at);
    let mut sum = 0u64;
    for k in 0..48 {
        let p = b.place(k, 1251.5).unwrap();
        for v in p.to_array() {
            sum = sum.rotate_left(7) ^ v.to_bits();
        }
    }
    assert_eq!(sum, 0x9a7d_7a5b_c2a5_df89, "{sum:#x}");
}

#[test]
fn they_scatter_from_a_swimmer_and_close_up_again() {
    let mut b = herring(48);
    let at = b.lead(1250.0).unwrap().at;
    let wide = |b: &Band, t: f64| {
        let all: Vec<DVec3> = (0..48).map(|k| b.place(k, t).unwrap()).collect();
        let mid = all.iter().sum::<DVec3>() / 48.0;
        all.iter().map(|p| p.distance(mid)).sum::<f64>() / 48.0
    };
    let calm = [1150.0, 1250.0, 1400.0].map(|t| wide(&b, t));
    frightened(&mut b, at);
    assert!(wide(&b, 1250.0) > 1.25 * calm[1]);
    assert_eq!([wide(&b, 1150.0), wide(&b, 1400.0)], [calm[0], calm[2]]);
    let nearest = (0..48).map(|k| b.place(k, 1250.0).unwrap().distance(at));
    let nearest = nearest.fold(f64::MAX, f64::min);
    assert!(nearest > 35.0, "one's {nearest} off");
}

#[test]
fn they_swim_smoothly_and_apart_and_turn_together() {
    let mut b = herring(48);
    let at = b.lead(1250.0).unwrap().at;
    frightened(&mut b, at);
    let (mut along, mut n) = (0.0, 0.0);
    let mut was: Option<Vec<(DVec3, DVec3)>> = None;
    for k in 0..400 {
        let t = 1050.0 + k as f64;
        let all: Vec<DVec3> = (0..48).map(|k| b.place(k, t).unwrap()).collect();
        let vel = match &was {
            Some(was) => (all.iter().zip(was))
                .map(|(p, w)| (*p - w.0) * 30.0)
                .collect(),
            None => vec![DVec3::ZERO; 48],
        };
        if let Some(was) = &was {
            for (v, w) in vel.iter().zip(was) {
                // (It's a dart: their own way, and flung aside in a third of
                // a second.)
                assert!(v.length() < 550.0, "{} at {t}", v.length());
                let turn = (*v - w.1).length();
                assert!(w.1 == DVec3::ZERO || turn < 260.0, "{turn} at {t}");
            }
        }
        if !(1200.0..1340.0).contains(&t) && k > 0 {
            let ways = vel.iter().map(|v| v.normalize_or_zero());
            along += ways.sum::<DVec3>().length() / 48.0;
            n += 1.0;
            for i in 0..48 {
                for j in 0..i {
                    let d = all[i].distance(all[j]);
                    assert!(d > 1.0, "{i} and {j} are {d} apart at {t}");
                }
            }
        }
        was = Some(all.into_iter().zip(vel).collect());
    }
    assert!(along / n > 0.85, "{}", along / n);
}

#[test]
fn they_keep_to_the_room_there_is() {
    let mut b = herring(48);
    let narrow = Lead {
        vel: DVec3::ZERO,
        clear: 30.0,
        down: 12.0,
        up: 5.0,
        ..b.lead(1530.0).unwrap()
    };
    b.change(Change::Knot(b.knot(1600, &narrow)));
    b.change(Change::Knot(b.knot(1700, &narrow)));
    b.change(Change::Fear(0, b.fear(1500, narrow.at, 1.0)));
    for k in 0..48 {
        let off = b.place(k, 1690.0).unwrap() - narrow.at;
        assert!(
            off.with_y(0.0).length() < 31.0 && off.y > -12.6 && off.y < 5.6,
            "{off}"
        );
    }
}

#[test]
fn one_on_the_bottom_goes_from_seat_to_seat() {
    let what = (Species::Sea, sea_variant(Kind::Octopus, 0));
    let mut b = Band::new(what, 5, DVec3::splat(100.0), 1, 0.0);
    let (a, z) = (DVec3::splat(100.0), DVec3::new(180.0, 90.0, 100.0));
    b.change(Change::Seat(0, b.trip(500, a, z, 60, 40.0)));
    assert_eq!(b.place(0, 400.0), Some(a));
    assert_eq!(b.place(0, 530.0), Some(DVec3::new(140.0, 135.0, 100.0)));
    assert_eq!(b.place(0, 900.0), Some(z));
}

#[test]
fn a_sea_kind_and_its_look_go_in_one_number() {
    for kind in Kind::ALL {
        for look in 0..kind.looks() {
            let v = sea_variant(kind, look);
            assert_eq!((sea_kind(v), sea_look(v)), (kind, look));
        }
    }
    // (Whatever somebody sends.)
    for v in 0..=255 {
        assert!(sea_look(v) < sea_kind(v).looks());
    }
}
