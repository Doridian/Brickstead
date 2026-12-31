//! The trigger, sight and magazine as the player uses them.

use super::*;

fn equipped() -> Gear {
    let mut g = Gear::default();
    g.hold(Some(Tool::Rifle(RifleSkin::Superbrick)));
    g
}

fn advance(g: &mut Gear, frames: usize, fps: usize) {
    for _ in 0..frames {
        g.step_rifle(&Camera::new(DVec3::ZERO), false, 1. / fps as f64);
    }
}

#[test]
fn semi_fires_once_a_press_and_automatic_keeps_time_across_frames() {
    for fps in [5, 10, 30, 60, 144, 240] {
        let mut g = equipped();
        g.button(true, true);
        advance(&mut g, fps, fps);
        assert_eq!(g.rifle.shots.len(), 1);
        g.button(true, false);
        g.button(true, true);
        g.button(true, false);
        advance(&mut g, fps, fps);
        assert_eq!(g.rifle.shots.len(), 2);
        g.rifle_action(Act::Tip);
        g.button(true, true);
        advance(&mut g, 2 * fps, fps);
        assert_eq!(g.rifle.shots.len(), 26, "{fps}");
        assert!(g.rifle.shots.iter().all(|d| d.is_normalized()));
    }
}

#[test]
fn reloading_a_partly_full_magazine_skips_the_bolt() {
    let mut g = equipped();
    g.button(true, true);
    advance(&mut g, 1, 60);
    g.rifle_action(Act::Turn);
    advance(&mut g, 131, 60);
    assert_eq!(g.rifle.left(), 29);
    advance(&mut g, 1, 60);
    assert_eq!(g.rifle.left(), 30);
    assert_eq!(g.sounds, [(Sound::MagOut, 1.), (Sound::MagIn, 1.)]);
    assert_eq!(g.rifle.bangs.len(), 1);
}

#[test]
fn a_burst_is_heard_as_evenly_whatever_the_frame_rate() {
    for fps in [24, 60, 144] {
        let mut g = equipped();
        g.rifle_action(Act::Tip);
        g.button(true, true);
        let mut heard = Vec::new();
        for frame in 0..2 * fps {
            advance(&mut g, 1, fps);
            let from = frame as f64 / fps as f64;
            heard.extend(g.rifle.bangs.drain(..).map(|after| from + after as f64));
        }
        assert!(heard.len() > 20);
        for pair in heard.windows(2) {
            assert!(
                (pair[1] - pair[0] - BETWEEN).abs() < 1e-4,
                "{fps}: {pair:?}"
            );
        }
    }
}

#[test]
fn an_empty_rifle_clicks_once_and_takes_longer_to_reload() {
    let mut g = equipped();
    g.rifle_action(Act::Tip);
    g.button(true, true);
    advance(&mut g, 180, 60);
    assert_eq!(g.rifle.shots.len(), 30);
    assert_eq!(
        g.sounds.iter().filter(|s| s.0 == Sound::RifleDry).count(),
        1
    );
    g.button(true, false);
    g.rifle_action(Act::Turn);
    advance(&mut g, 149, 60);
    assert_eq!(g.rifle.left(), 0);
    assert_eq!(g.sounds.last(), Some(&(Sound::RifleBolt, 1.)));
    advance(&mut g, 1, 60);
    assert_eq!(g.rifle.left(), 30);
}

#[test]
fn switching_skins_interrupts_a_reload_and_each_keeps_its_rounds() {
    let mut g = equipped();
    g.button(true, true);
    advance(&mut g, 1, 30);
    g.rifle_action(Act::Turn);
    advance(&mut g, 60, 30);
    g.hold(Some(Tool::Rifle(RifleSkin::BrickedUp)));
    assert!(!g.rifle.reloading());
    assert_eq!(g.rifle.left(), 30);
    g.hold(Some(Tool::Compass));
    assert!(!g.rifle_action(Act::Turn));
    g.hold(Some(Tool::Rifle(RifleSkin::Superbrick)));
    advance(&mut g, 90, 30);
    assert_eq!(g.rifle.left(), 29);
}

#[test]
fn the_sight_is_centred_at_both_powers_and_putting_it_away_resets_the_view() {
    let mut g = equipped();
    g.button(false, true);
    for power in [2., 4.] {
        advance(&mut g, 30, 60);
        let mut view = Camera::new(DVec3::ZERO);
        let base = (view.fov_y * 0.5).tan();
        g.rifle.view(&mut view);
        // Only what's in the glass is magnified.
        assert_eq!((view.fov_y * 0.5).tan(), base);
        let lens = g.rifle_lens(&view).unwrap();
        assert_eq!((lens.power as f64, lens.shows), (power, 1.));
        assert!(lens.at.normalize().distance(DVec3::NEG_Z) < 1e-5);
        let parts = g.first_person(&view, 0, Default::default(), 0.);
        let receiver = parts[0];
        let centre = crate::avatar::joint_of(&receiver)
            + receiver.3 * DVec3::Y * model::AXIS as f64 * receiver.2 as f64;
        assert!(centre.normalize().distance(DVec3::NEG_Z) < 1e-5);
        assert!(centre.z < -1.);
        g.rifle.magnify(1.);
    }
    g.step_rifle(&Camera::new(DVec3::ZERO), true, 0.25);
    assert!(!g.rifle.aiming());
    advance(&mut g, 30, 60);
    g.unhand();
    assert_eq!(g.rifle.zoom(), 1.);
    g.button(false, true);
    advance(&mut g, 30, 60);
    assert_eq!(g.rifle.zoom(), 2.);
    g.hold(None);
    assert!(!g.rifle.aiming());
    assert_eq!(g.rifle.zoom(), 1.);
}

#[test]
fn all_moving_parts_fit_the_mesh_and_the_skins_have_different_lettering() {
    let models = parts();
    assert!(models.iter().all(|m| !m.0.free.is_empty()));
    let gold = |m: &crate::avatar::Model| {
        m.0.free
            .iter()
            .filter(|q| q.colour_edges == brickstead_common::colour::GOLD.0 as u32)
            .count()
    };
    assert_eq!(gold(&models[0]), 0);
    assert!(gold(&models[1]) > 50);
}

#[test]
fn the_window_empties_with_the_magazine_and_the_new_one_comes_back_full() {
    let mut g = equipped();
    let glints = |g: &Gear| {
        g.rifle
            .pose(&Camera::new(DVec3::ZERO), DQuat::IDENTITY, 0.)
            .draw(0)
            .iter()
            .filter(|part| part.0 == model::BRASS)
            .count()
    };
    assert_eq!(glints(&g), 5);
    g.rifle_action(Act::Tip);
    g.button(true, true);
    advance(&mut g, 60, 60);
    assert_eq!(glints(&g), 3);
    advance(&mut g, 120, 60);
    assert_eq!(glints(&g), 0);
    g.rifle_action(Act::Turn);
    advance(&mut g, 40, 60);
    assert_eq!(glints(&g), 0);
    advance(&mut g, 60, 60);
    assert_eq!(glints(&g), 5);
    assert!(g.rifle.reloading());
}

fn vertex(p: u32) -> DVec3 {
    let coord =
        |v: u32| f64::from(v & 1023) * f64::from(crate::avatar::SCALE) - crate::avatar::MIDDLE_AT;
    DVec3::new(coord(p), coord(p >> 10), coord(p >> 20))
}

#[test]
fn either_skin_fits_the_budget_even_during_a_flash() {
    let meshes = parts();
    let mut g = equipped();
    for skin in [RifleSkin::Superbrick, RifleSkin::BrickedUp] {
        g.rifle.skin = skin;
        g.rifle.flash = true;
        let pose = g.rifle.pose(&Camera::new(DVec3::ZERO), DQuat::IDENTITY, 0.);
        let quads: usize = pose.draw(0).iter().map(|p| meshes[p.0].0.free.len()).sum();
        assert!(quads <= 6000, "{skin:?} draws {quads} quads");
    }
}

#[test]
fn the_brass_stays_inside_the_curved_window_on_both_sides() {
    let meshes = parts();
    let glass: Vec<_> = meshes[model::MAG]
        .0
        .free
        .iter()
        .filter(|q| q.colour_edges == u32::from(brickstead_common::colour::SMOKED_LENS.0))
        .map(|q| q.corners.map(vertex))
        .collect();
    for n in 0..FULL.div_ceil(6) {
        let (at, turn) = model::glint(n);
        for face in &meshes[model::BRASS].0.free {
            for p in face.corners.map(|v| at + turn * vertex(v)) {
                // Seen from either side, every corner projects onto glass.
                assert!(
                    glass.iter().any(|q| {
                        let outward = q[0].x.signum();
                        (p.x - q[0].x) * outward > 0.
                            && (0..4).all(|i| {
                                let edge = q[(i + 1) % 4] - q[i];
                                edge.cross(p - q[i]).x * outward >= -1e-6
                            })
                    }),
                    "glint {n} at {p}"
                );
            }
        }
    }
}

#[test]
fn on_safe_nothing_fires_nor_waits_to() {
    let mut g = equipped();
    g.rifle_action(Act::Tip);
    g.rifle_action(Act::Tip);
    assert_eq!(g.rifle.fire.name(), "SAFE");
    g.button(true, true);
    advance(&mut g, 60, 60);
    assert_eq!((g.rifle.shots.len(), g.rifle.left()), (0, 30));
    g.button(true, false);
    g.rifle_action(Act::Tip);
    assert_eq!(g.rifle.fire.name(), "SEMI");
    advance(&mut g, 60, 60);
    assert!(g.rifle.shots.is_empty());
}

#[test]
fn however_the_old_magazine_goes_the_new_one_ends_up_in_its_place() {
    let view = Camera::new(DVec3::ZERO);
    let mut g = equipped();
    for left in [0, 12] {
        for way in 0..3 {
            let mut at = |secs: f64| {
                g.rifle_still(way, secs, left);
                let p = g.rifle.pose(&view, DQuat::IDENTITY, 0.);
                let parts = p.draw(0);
                let magazine = crate::avatar::joint_of(&parts[1]);
                (magazine.distance(p.point(DVec3::new(0., -9., -7.75))), p)
            };
            assert!(at(OUT).0 < 1e-3, "{way}");
            // Out of the well, then out of sight, then home.
            assert!(at(OUT + 0.15).0 > 0.5, "{way}");
            assert!(at(0.98).0 > 15., "{way}");
            assert!(at(IN).0 < 1e-3, "{way}");
        }
    }
}

#[test]
fn the_shooting_hand_leaves_the_grip_only_to_let_the_magazine_go() {
    let view = Camera::new(DVec3::ZERO);
    let mut g = equipped();
    let mut hand = |secs| {
        g.rifle_still(1, secs, 12);
        let p = g.rifle.pose(&view, DQuat::IDENTITY, 0.);
        p.hand(0).distance(p.point(DVec3::new(0., -11.5, 8.75)))
    };
    assert!(hand(0.05) < 1e-3 && hand(1.2) < 1e-3);
    assert!(hand(OUT) > 2.);
}
