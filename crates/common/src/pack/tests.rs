use super::*;
use crate::colour::{METAL, RED};
use crate::protocol::{ServerMsg, to_wire};
use crate::shape::ShapeRegistry;
use crate::survival::bag::{Bag, Cost, cost, makes_once};

pub(crate) fn sounds(takes: usize) -> Sounds {
    Sounds {
        takes: (0..takes).map(|k| [k as u8; 32]).collect(),
        loud: 0.8,
        varies: 0.05,
        heard: 900.0,
    }
}

pub(crate) fn blaster(name: &str) -> Held {
    Held {
        name: name.into(),
        title: "Blaster".into(),
        recipe: vec![(METAL.0, 24), (RED.0, 8)],
        boxes: vec![([0; 3], [30, 12, 8], METAL.0)],
        model: [7; 32],
        grips: Grips {
            scale: 0.45,
            grip: [0.0, -9.0, 4.0],
            fore: None,
            muzzle: [0.0, 0.0, -23.0],
            sight: [0.0, 7.0, 6.0],
        },
        fires: Some(Fires {
            pace: 4.0,
            auto: false,
            spread: 0.01,
            aimed: 0.001,
            kick: 0.002,
            sound: Some(sounds(2)),
            heat: Some(Heats {
                shot: 0.25,
                cools: 0.5,
                again: 0.3,
                sound: None,
            }),
            bolt: Bolt {
                speed: 2000.0,
                reach: 3000.0,
                long: 25.0,
                thick: 3.0,
                colour: RED.0,
                light: 80.0,
            },
            hits: Hits {
                players: 3,
                foes: 5,
                bricks: 0.0,
                pushes: true,
                shows: Shows::Sparks,
                sound: None,
            },
        }),
    }
}

#[test]
fn what_a_pack_adds_comes_after_all_of_the_games_own() {
    let own = ShapeRegistry::builtin();
    let things = [blaster("a:one"), blaster("a:two")];
    let reg = ShapeRegistry::with(&things);
    assert_eq!(reg.len(), own.len() + 2);
    for (k, t) in things.iter().enumerate() {
        let id = reg.by_name(&t.name).unwrap();
        assert_eq!(id.0 as usize, own.len() + k);
        let shape = reg.get(id).unwrap();
        assert_eq!(shape.given.as_ref().unwrap().thing as usize, k);
        assert!(shape.connectors.is_empty());
    }
    for k in 0..own.len() as u16 {
        let id = crate::shape::ShapeId(k);
        assert_eq!(own.get(id).unwrap().name, reg.get(id).unwrap().name);
    }
}

#[test]
fn it_is_made_once_of_what_its_recipe_says() {
    // (Whatever its name would be of the game's own.)
    let reg = ShapeRegistry::with(&[blaster("brick_x:brick_2x4")]);
    let id = reg.by_name("brick_x:brick_2x4").unwrap();
    let shape = reg.get(id).unwrap();
    assert_eq!(cost(shape), Cost::Recipe(vec![(METAL, 24), (RED, 8)]));
    assert!(makes_once(&shape.name));
    let mut bag = Bag::default();
    bag.stuff.insert(METAL.0, 100);
    bag.stuff.insert(RED.0, 100);
    let kind = crate::shape::BrickKind {
        shape: id,
        colour: RED,
    };
    assert!(bag.make(&reg, kind) && !bag.make(&reg, kind));
    assert_eq!(bag.count(&shape.name), 1);
    assert_eq!(bag.has(METAL), 76);
}

#[test]
fn numbers_past_their_limits_are_refused() {
    let fine = blaster("a:b");
    assert_eq!(fine.check(), Ok(()));
    type Spoil = fn(&mut Held);
    let spoils: &[Spoil] = &[
        |t| t.name = "a".into(),
        |t| t.name = "../a:b".into(),
        |t| t.name = "a:B".into(),
        |t| t.name = "a:b:c".into(),
        |t| t.title = "two\nlines".into(),
        |t| t.title = "x".repeat(TITLE + 1),
        |t| t.recipe[0].0 = u16::MAX,
        |t| t.recipe[0].1 = 0,
        |t| t.boxes.clear(),
        |t| t.boxes[0].1[1] = 255,
        |t| t.boxes[0].2 = crate::colour::LAMP_OFF.0,
        |t| t.grips.scale = f32::NAN,
        |t| t.grips.muzzle[1] = f32::INFINITY,
        |t| t.fires.as_mut().unwrap().pace = 1000.0,
        |t| t.fires.as_mut().unwrap().bolt.speed = 0.0,
        |t| t.fires.as_mut().unwrap().bolt.speed = f32::NAN,
        |t| t.fires.as_mut().unwrap().bolt.speed = 100.0,
        |t| t.fires.as_mut().unwrap().bolt.light = 1e9,
        |t| t.fires.as_mut().unwrap().bolt.colour = 9999,
        |t| t.fires.as_mut().unwrap().sound.as_mut().unwrap().loud = 50.0,
        |t| t.fires.as_mut().unwrap().sound = Some(sounds(0)),
        |t| t.fires.as_mut().unwrap().sound = Some(sounds(TAKES + 1)),
    ];
    for (k, spoil) in spoils.iter().enumerate() {
        let mut t = fine.clone();
        spoil(&mut t);
        assert!(t.check().is_err(), "the {k}th");
    }
    assert!(checked(&[fine.clone(), fine.clone()]).is_err());
    let many: Vec<Held> = (0..=THINGS).map(|k| blaster(&format!("a:t{k}"))).collect();
    assert!(checked(&many).is_err());
    assert_eq!(checked(&many[1..]), Ok(()));
}

#[test]
fn the_most_things_there_can_be_fit_a_message() {
    use crate::protocol::Bounded;
    let mut all: Vec<Held> = (0..THINGS).map(|k| blaster(&format!("a:t{k}"))).collect();
    for (k, t) in all.iter_mut().enumerate() {
        t.boxes = vec![([0, 1, 2], [k as u8 + 3, 90, 77], RED.0); BOXES];
        let f = t.fires.as_mut().unwrap();
        for s in [
            &mut f.sound,
            &mut f.hits.sound,
            &mut f.heat.as_mut().unwrap().sound,
        ] {
            let take = |j: usize| hash(&[k as u8, j as u8]);
            *s = Some(Sounds {
                takes: (0..TAKES).map(take).collect(),
                ..sounds(1)
            });
        }
    }
    checked(&all).unwrap();
    let wire = to_wire(&ServerMsg::Packs(all));
    println!("{} bytes", wire.len());
    assert!(wire.len() <= ServerMsg::most(wire[0]));
}

#[test]
fn rubbish_is_no_model_and_no_sound_or_within_limits() {
    let mut seed = 1u64;
    let mut next = || {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        seed >> 33
    };
    for _ in 0..3000 {
        let n = (next() % 200) as usize * if next() % 2 == 0 { 18 } else { 1 };
        let mut bytes: Vec<u8> = (0..n).map(|_| next() as u8).collect();
        // (Else hardly any would be within a mesh.)
        for f in bytes.chunks_mut(18).filter(|f| f.len() == 18) {
            (0..4).for_each(|k| f[4 * k + 3] &= 0x3f);
            f[17] = 0;
        }
        if let Some(faces) = model::faces(&bytes) {
            assert!(faces.len() <= model::FACES);
            assert!(faces.iter().all(|f| is_colour(f.colour)));
            assert_eq!(model::file(&faces), bytes);
        }
        let out = sound::unpack(&bytes);
        assert_eq!(out.map_or(0, |o| o.len()), 2 * n);
    }
    assert_eq!(model::faces(&[]), None);
    assert_eq!(model::faces(&vec![0; 18 * (model::FACES + 1)]), None);
    assert_eq!(sound::unpack(&vec![0; sound::LONGEST]), None);
}

#[test]
fn a_sound_comes_out_much_as_it_went_in() {
    let wave = |k: usize| {
        let t = k as f32 / sound::RATE as f32;
        ((t * 440.0 * std::f32::consts::TAU).sin() * 9000.0
            + (t * 1700.0 * std::f32::consts::TAU).sin() * 4000.0) as i16
    };
    let was: Vec<i16> = (0..12_000).map(wave).collect();
    let file = sound::pack(&was);
    assert_eq!(file.len(), 6000);
    let is = sound::unpack(&file).unwrap();
    let power = |v: &mut dyn Iterator<Item = f64>| v.map(|x| x * x).sum::<f64>();
    let off = power(&mut was.iter().zip(&is).map(|(a, b)| *a as f64 - *b as f64));
    let all = power(&mut was.iter().map(|a| *a as f64));
    assert!(off < 0.01 * all, "{}", off / all);
}

#[test]
fn it_gets_too_hot_and_cools_till_it_may_fire_again() {
    let by = blaster("a:b").fires.unwrap().heat.unwrap();
    let mut h = Heat::default();
    let fired = (0..10).filter(|_| h.fire(&by, 1.0)).count();
    assert_eq!((fired, h.spent), (4, true));
    h.cool(&by, 1.0);
    assert!(!h.fire(&by, 1.0));
    h.cool(&by, 0.5);
    assert!(h.fire(&by, 1.0));
}
