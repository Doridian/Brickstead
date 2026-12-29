//! How a fishing net and a rod look, and the float on its line.

use brickstead_common::colour as c;
use glam::{DVec3, Vec3};

use crate::avatar::Model;

/// The tip of a rod, from where it's held.
pub const ROD_TIP: DVec3 = DVec3::new(0.0, 21.0, -34.0);

/// A net: a hoop on a pole, with a bag of mesh behind it.
pub fn net() -> Model {
    let mut m = Model::default();
    let v = Vec3::new;
    let pole = [(v(0.0, -5.0, 2.0), 0.9), (v(0.0, 15.0, -10.0), 0.75)];
    m.tube(&pole, c::PLANKS_DARK);
    // Its hoop, upright across the way it's swung.
    let (mid, r) = (v(0.0, 23.0, -14.8), 9.0);
    let (up, side) = (v(0.0, 0.857, -0.515), Vec3::X);
    let round = |k: usize, r: f32| {
        let a = k as f32 / 10.0 * std::f32::consts::TAU;
        mid + (up * a.cos() + side * a.sin()) * r
    };
    let deep = v(0.0, 0.515, 0.857) * 11.0;
    for k in 0..10 {
        m.tube(&[(round(k, r), 0.6), (round(k + 1, r), 0.6)], c::METAL);
        // (Threads only, so that one sees through.)
        let back = |k: usize| round(k, 0.45 * r) + deep;
        m.tube(&[(round(k, r), 0.2), (back(k), 0.2)], c::WHITE);
        m.tube(&[(back(k), 0.2), (back(k + 1), 0.2)], c::WHITE);
        let half = |k: usize| round(k, r).lerp(back(k), 0.5);
        m.tube(&[(half(k), 0.2), (half(k + 1), 0.2)], c::WHITE);
        if k % 2 == 0 {
            m.tube(&[(back(k), 0.2), (mid + deep * 1.15, 0.2)], c::WHITE);
        }
    }
    m
}

/// A rod with its reel.
pub fn rod() -> Model {
    let mut m = Model::default();
    let v = Vec3::new;
    let tip = ROD_TIP.as_vec3();
    m.tube(&[(tip * -0.14, 1.0), (tip * 0.12, 0.9)], c::BLACK);
    m.tube(&[(tip * 0.12, 0.6), (tip * 0.55, 0.42)], c::REDDISH_BROWN);
    m.tube(&[(tip * 0.55, 0.42), (tip, 0.18)], c::REDDISH_BROWN);
    for k in [0.35, 0.6, 0.85] {
        m.tube(&[(tip * k, 0.62), (tip * (k + 0.02), 0.62)], c::METAL);
    }
    let reel = tip * 0.17 - v(0.0, 2.2, 0.0);
    m.tube(
        &[
            (reel - v(1.4, 0.0, 0.0), 1.8),
            (reel + v(1.4, 0.0, 0.0), 1.8),
        ],
        c::METAL,
    );
    m.tube(
        &[
            (reel + v(1.4, 0.0, 0.0), 0.4),
            (reel + v(3.0, 1.2, 0.0), 0.4),
        ],
        c::BLACK,
    );
    m
}

/// A float: red over white.
pub fn float() -> Model {
    let mut m = Model::default();
    let v = Vec3::new;
    m.tube(
        &[(v(0.0, -3.4, 0.0), 1.2), (v(0.0, 0.0, 0.0), 2.6)],
        c::WHITE,
    );
    m.tube(&[(v(0.0, 0.0, 0.0), 2.6), (v(0.0, 3.0, 0.0), 1.4)], c::RED);
    m.tube(
        &[(v(0.0, 3.0, 0.0), 0.35), (v(0.0, 7.5, 0.0), 0.35)],
        c::RED,
    );
    m
}
