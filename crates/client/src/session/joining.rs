//! How long it takes to join a world that's saved, and what hearing its
//! server costs the main thread.

use std::time::Duration;

use super::*;

/// The worlds in `BRICKSTEAD_SAVES`, each from `BRICKSTEAD_CAMERA` (x,y,z), or
/// else where one starts:
/// BRICKSTEAD_SAVES=DIR cargo test --release -p brickstead-client --lib -- \
///     --ignored --nocapture joining_a_saved_world
#[test]
#[ignore = "a measurement"]
fn joining_a_saved_world() {
    let at = std::env::var("BRICKSTEAD_CAMERA").ok().map(|at| {
        let at: Vec<f64> = at.split(',').map(|v| v.parse().unwrap()).collect();
        DVec3::new(at[0], at[1], at[2])
    });
    let mut worlds = crate::worlds::Worlds::default();
    worlds.refresh();
    for world in worlds.list() {
        let start = Instant::now();
        let mut s = Session::singleplayer(world);
        let mut cam = at.unwrap_or_default();
        let (mut loaded, mut before, mut after) = (None, Vec::new(), Vec::new());
        let (mut events, mut constructs) = (0, 0);
        loop {
            let frame = Instant::now();
            let hands = Default::default();
            s.update(cam, (0.0, 0.0), hands, |e| {
                events += 1;
                constructs += matches!(e, TerrainEvent::Construct(..)) as usize;
            })
            .unwrap();
            let took = frame.elapsed();
            if let Some((spawn, _)) = s.take_spawn() {
                cam = at.unwrap_or(spawn);
            }
            match loaded {
                None => before.push(took),
                Some(_) => after.push(took),
            }
            if loaded.is_none() && s.is_loaded() {
                loaded = Some(Instant::now());
            }
            if loaded.is_some_and(|t| t.elapsed() > Duration::from_secs(10)) {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(300), "stuck");
            std::thread::sleep(Duration::from_micros(16_667).saturating_sub(took));
        }
        let loaded = loaded.unwrap() - start - SETTLE;
        println!("{}: loaded after {loaded:.2?}", world.name);
        for t in s.totals() {
            println!("  {}: {} of {}", t.what, t.is, t.most);
        }
        println!("  {events} events, {constructs} meshes of constructs");
        for (what, mut all) in [("till then", before), ("10 s after", after)] {
            all.sort();
            let mean = all.iter().sum::<Duration>() / all.len() as u32;
            println!(
                "  a frame {what}: {mean:.2?}, 99% {:.2?}, longest {:.2?}",
                all[all.len() * 99 / 100],
                all[all.len() - 1]
            );
        }
    }
}
