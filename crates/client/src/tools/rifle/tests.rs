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
    assert_eq!(
        g.sounds,
        [
            (Sound::RifleShot, 1.),
            (Sound::MagOut, 1.),
            (Sound::MagIn, 1.)
        ]
    );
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
    advance(&mut g, 167, 60);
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
        assert!((base / (view.fov_y * 0.5).tan() - power).abs() < 1e-5);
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
