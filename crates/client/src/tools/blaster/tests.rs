use super::*;

/// One of the example's, with what `change` does to it.
fn blaster(k: usize, change: impl Fn(&mut Held)) -> Gear {
    let mut held = crate::packs::tests::blasters().things[k].clone();
    change(&mut held);
    let mut g = Gear::default();
    g.blaster.take(Some((k as u8, Arc::new(held))));
    g.hold(Some(Tool::Given(k as u8)));
    g
}

fn cold(h: &mut Held) {
    h.fires.as_mut().unwrap().heat = None;
}

fn run(g: &mut Gear, fps: u32, secs: f64) {
    let view = Camera::new(DVec3::ZERO);
    for _ in 0..(secs * fps as f64).round() as u32 {
        g.step_blaster(&view, false, 1.0 / fps as f64);
    }
}

#[test]
fn one_press_is_one_bolt_and_held_down_the_cannon_goes_on() {
    for fps in [20, 60, 240] {
        let mut g = blaster(1, cold);
        g.button(true, true);
        run(&mut g, fps, 2.0);
        assert_eq!(g.blaster.shots.len(), 1, "{fps}");
        let mut g = blaster(0, cold);
        g.button(true, true);
        run(&mut g, fps, 4.0);
        // (One and a half a second, the first at once.)
        let n = g.blaster.shots.len();
        assert!((6..=7).contains(&n), "{fps}: {n}");
        assert!(g.blaster.shots.iter().all(|d| d.is_normalized()));
    }
}

#[test]
fn a_press_a_little_early_fires_as_soon_as_it_may() {
    let mut g = blaster(1, cold);
    for _ in 0..2 {
        g.button(true, true);
        run(&mut g, 60, 0.05);
        g.button(true, false);
    }
    assert_eq!(g.blaster.shots.len(), 1);
    run(&mut g, 60, 0.3);
    assert_eq!(g.blaster.shots.len(), 2);
}

#[test]
fn too_hot_it_waits_till_it_has_cooled_wherever_it_is() {
    let mut g = blaster(0, |h| {
        h.fires.as_mut().unwrap().heat.as_mut().unwrap().shot = 0.6;
    });
    g.button(true, true);
    run(&mut g, 60, 1.5);
    assert_eq!(g.blaster.shots.len(), 2);
    assert!(std::mem::take(&mut g.blaster.steams));
    run(&mut g, 60, 1.0);
    assert_eq!(g.blaster.shots.len(), 2);
    // Put away it cools as well.
    g.hold(None);
    run(&mut g, 60, 4.0);
    g.hold(Some(Tool::Given(0)));
    g.button(true, true);
    run(&mut g, 60, 0.1);
    assert_eq!(g.blaster.shots.len(), 3);
}

#[test]
fn hands_are_on_its_grips_and_its_sight_is_before_the_eye() {
    let view = Camera::new(DVec3::new(5.0, 6.0, 7.0));
    for (k, hands) in [(0, 2), (1, 1)] {
        let mut g = blaster(k, |_| {});
        let look = DQuat::IDENTITY;
        assert_eq!(g.blaster.shown(&view, 0, look, 0.0).len(), 1 + hands);
        let pose = g.blaster.pose(&view, look, 0.0).unwrap();
        // Low on the right, and it points ahead.
        let palm = pose.hand(0).unwrap() - view.pos;
        assert!(palm.x > 5.0 && palm.y < -8.0 && palm.z < -12.0, "{palm}");
        assert!(pose.muzzle().z < pose.hand(0).unwrap().z - 5.0);
        g.button(false, true);
        run(&mut g, 60, 0.5);
        g.blaster.since = 10.0;
        let pose = g.blaster.pose(&view, look, 0.0).unwrap();
        let sight = pose.point(pose.grips.sight) - view.pos;
        assert!(sight.x.abs() < 0.3 && sight.y.abs() < 1.5, "{sight}");
        // None of it's behind the eye, or it'd be cut open.
        assert!(pose.hand(0).unwrap().z < view.pos.z - 8.0);
    }
}
