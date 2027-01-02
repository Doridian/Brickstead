//! Tests of `avatar.rs`.

use super::*;

fn standing(eye: DVec3, yaw: f64) -> Stance {
    Stance {
        eye,
        yaw,
        pitch: 0.0,
        seated: false,
        holding: Holding::Nothing,
        light: HandLight::None,
        posture: Posture::Standing,
        kit: Kit::default(),
        grips: None,
    }
}

/// The joint of part `i` of a pose.
fn joint(p: &[crate::renderer::Placed; 7], i: usize) -> DVec3 {
    joint_of(&p[i])
}

fn corner(p: u32) -> Vec3 {
    let at = |s: u32| (p >> s & 1023) as f32;
    (Vec3::new(at(0), at(10), at(20)) - MIDDLE) * SCALE
}

#[test]
fn every_look_has_its_parts_the_right_way_out() {
    let all = parts();
    assert_eq!(all.len(), LOOKS.len() * JOINTS.len());
    for (i, m) in all.iter().enumerate() {
        assert!(m.free.len() > 10, "part {i}");
        // Closed solids facing out hold more than nothing.
        let volume: f32 = m
            .free
            .iter()
            .map(|q| {
                let [a, b, c, d] = q.corners.map(corner);
                a.dot(b.cross(c)) + a.dot(c.cross(d))
            })
            .sum();
        assert!(volume > 0.0, "part {i}: {volume}");
    }
}

#[test]
fn it_stands_as_tall_as_its_player() {
    let legs = &parts()[5];
    let sole = legs
        .free
        .iter()
        .flat_map(|q| q.corners.map(|c| corner(c).y))
        .fold(f32::MAX, f32::min);
    assert!((sole as f64 + JOINTS[5].2.y).abs() < 0.1, "{sole}");
}

/// Which light a part's in goes by its joint: the corners of their meshes
/// are in the ground some ways it can face.
#[test]
fn its_joints_are_over_the_ground_whichever_way_it_faces() {
    for k in 0..16 {
        let f = Figure::new(standing(DVec3::Y * 45.0, k as f64 * TAU / 16.0));
        for p in f.pose(0) {
            let at = joint_of(&p);
            assert!((10.0..50.0).contains(&at.y), "{k}: {at}");
            assert!(at.with_y(0.0).length() < 15.0, "{k}: {at}");
        }
    }
}

#[test]
fn it_faces_where_its_player_does() {
    let eye = DVec3::new(1000.0, 50.0, -300.0);
    for yaw in [0.0, 1.0, PI, -2.0] {
        let f = Figure::new(standing(eye, yaw));
        let p = f.pose(3);
        let neck = joint(&p, 0);
        assert!((neck.with_y(eye.y) - eye).length() < 1e-6, "{yaw}: {neck}");
        let ahead = p[0].3 * DVec3::NEG_Z;
        let want = DVec3::new(-yaw.sin(), 0.0, -yaw.cos());
        assert!((ahead - want).length() < 1e-6, "{yaw}: {ahead}");
        assert_eq!(p[0].0, 3 * JOINTS.len());
    }
}

#[test]
fn it_strides_when_walking_and_comes_to_rest() {
    let mut f = Figure::new(standing(DVec3::ZERO, 0.0));
    let mut widest = 0.0f64;
    let dt = 1.0 / 60.0;
    let mut eye = DVec3::ZERO;
    for _ in 0..120 {
        eye.z -= PACE * dt;
        f.step(standing(eye, 0.0), dt);
        let p = f.pose(0);
        // Its legs go opposite ways.
        let foot = |i: usize| (p[i].3 * DVec3::NEG_Y).z;
        assert!(foot(5) * foot(6) < 1e-3);
        widest = widest.max(foot(5).abs());
    }
    assert!(widest > 0.4, "{widest}");
    for _ in 0..120 {
        f.step(standing(eye, 0.0), dt);
    }
    let p = f.pose(0);
    assert!((p[5].3 * DVec3::NEG_Y).z.abs() < 0.05);
    // And the grass behind it has stood up.
    assert!(f.treads()[1].1 < 0.05);
}

#[test]
fn its_head_turns_before_its_body() {
    let mut f = Figure::new(standing(DVec3::ZERO, 0.0));
    f.step(standing(DVec3::ZERO, 0.5), 0.016);
    assert_eq!(f.body, 0.0);
    f.step(standing(DVec3::ZERO, 2.0), 0.016);
    assert!((f.body - (2.0 - NECK)).abs() < 1e-9);
}

#[test]
fn its_hands_are_up_the_wall_it_climbs() {
    // Looking along the wall, which is to the north.
    let on = |y: f64| Stance {
        holding: Holding::Picks(Some(DVec3::new(0.0, y + 2.0, -14.0))),
        ..standing(DVec3::Y * y, 1.2)
    };
    let mut f = Figure::new(standing(DVec3::ZERO, 1.2));
    for k in 0..90 {
        f.step(on(k as f64), 1.0 / 60.0);
    }
    assert!(f.body.abs() < 0.05, "{}", f.body);
    let held = f.tool(100);
    assert_eq!(held.len(), 2);
    for p in &held {
        let at = joint_of(p);
        // (Nearly straight up at the top of its reach.)
        assert!(at.y > 89.0 - 12.0 && at.z < -1.0, "{at}");
    }
}

/// Its feet and hands stay on the ground, more or less, and nothing of
/// it is higher than its player's box.
#[test]
fn crouched_or_crawling_its_all_down_there() {
    let all = parts();
    for posture in [Posture::Crouched, Posture::Prone] {
        let mut f = Figure::new(standing(DVec3::Y * 50.0, 0.4));
        let mut at = Stance {
            posture,
            ..standing(DVec3::Y * posture.eye(), 0.4)
        };
        for k in 0..120 {
            at.eye.z -= 0.8;
            f.step(at, 1.0 / 60.0);
            if k < 60 {
                continue;
            }
            let (mut low, mut high) = (f64::MAX, f64::MIN);
            for (part, p, scale, rot) in f.pose(0) {
                for c in all[part].free.iter().flat_map(|q| q.corners) {
                    let c = (corner(c) + MIDDLE * SCALE).as_dvec3() * scale as f64;
                    let y = (p + rot * c).y;
                    (low, high) = (low.min(y), high.max(y));
                }
            }
            assert!((-5.0..4.0).contains(&low), "{posture:?}: down to {low}");
            assert!(high < posture.height() + 6.0, "{posture:?}: up to {high}");
        }
        assert!((f.treads()[0].0.y).abs() < 0.1);
    }
}

#[test]
fn it_turns_from_the_wall_with_the_arm_on_that_side() {
    for (yaw, k) in [(1.3, 1), (-1.3, 0)] {
        let at = Stance {
            holding: Holding::Claws(Some(DVec3::new(0.0, 2.0, -14.0))),
            ..standing(DVec3::ZERO, yaw)
        };
        let mut f = Figure::new(standing(DVec3::ZERO, 0.0));
        for _ in 0..90 {
            f.step(at, 1.0 / 60.0);
        }
        let held = f.tool(100);
        let held: Vec<_> = held.iter().map(joint_of).collect();
        // That one's out to its side; the other's still up the wall.
        let side = if k == 0 { 1.0 } else { -1.0 };
        assert!(held[k].x * side > 15.0, "{yaw}: {held:?}");
        assert!(held[1 - k].y > held[k].y + 3.0, "{yaw}: {held:?}");
        assert!(held[1 - k].z < -1.0, "{yaw}: {held:?}");
    }
}

#[test]
fn it_sits_with_its_legs_out() {
    let at = Stance {
        seated: true,
        ..standing(DVec3::ZERO, 0.0)
    };
    let p = Figure::new(at).pose(0);
    assert!((p[5].3 * DVec3::NEG_Y).z < -0.9);
}

/// Looking down one sees one's own chest and legs, in front of nothing one
/// looks through: never one's head, nor one's arms on foot; at the wheel
/// those too. All of it casts a shadow either way.
#[test]
fn one_sees_ones_own_body_but_not_the_head() {
    let eye = DVec3::new(0.0, 50.0, 0.0);
    let own = |at: Stance| {
        let (seen, shade) = Figure::new(at).own(0);
        assert_eq!(seen.len() + shade.len(), JOINTS.len());
        assert!(shade.iter().any(|p| JOINTS[p.0].0 == Part::Head));
        seen
    };
    let on_foot = own(standing(eye, 0.0));
    assert_eq!(on_foot.len(), 4);
    let sat = Stance {
        seated: true,
        ..standing(eye, 0.0)
    };
    assert_eq!(own(sat).len(), 6);
    let flat = Stance {
        posture: Posture::Prone,
        ..standing(eye, 0.0)
    };
    assert!(own(flat).is_empty());
    // Nothing of it as near as what's cut off (`camera::NEAR`), nor ahead of
    // the eye at its own height.
    let all = parts();
    for (i, at, _, rot) in on_foot {
        for q in &all[i].free {
            for c in q.corners {
                let middle = DVec3::splat((MIDDLE * SCALE) as f64);
                let p = at + rot * (corner(c).as_dvec3() + middle);
                assert!(p.distance(eye) > 4.0, "part {i} at {p}");
                assert!(p.y < eye.y - 4.0 || p.z > 0.0, "part {i} at {p}");
            }
        }
    }
}

#[test]
fn both_hands_stay_on_either_rifle_as_it_is_raised_and_reloaded() {
    use brickstead_common::protocol::RifleSkin;
    for skin in [RifleSkin::Superbrick, RifleSkin::BrickedUp] {
        for (aiming, reloading) in [(false, false), (true, false), (false, true)] {
            let figure = Figure::new(Stance {
                holding: Holding::Rifle {
                    skin,
                    aiming,
                    reloading,
                },
                pitch: 0.3,
                ..standing(DVec3::new(543., 200., 75.), 0.45)
            });
            let pose = figure.rifle().unwrap();
            for (k, (palm, _)) in figure.hands().into_iter().enumerate() {
                assert!(palm.distance(pose.hand(k)) < 0.001);
            }
            assert_eq!(
                figure.tool(100)[0].0,
                100 + crate::tools::show::RIFLE + skin as usize
            );
        }
    }
}
