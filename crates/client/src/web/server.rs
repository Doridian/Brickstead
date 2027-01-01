//! Browser singleplayer with the server in a Web Worker (§7, §12), so its
//! ticks, saving and edits stay off the page's thread. One worker does for
//! every world played, one after another. (It's not like other threads,
//! which may sleep: saving needs the browser to get a word in.)

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use brickstead_common::protocol::{self, ClientEnd, ServerEnd};
use brickstead_common::region::{MemBackend, RegionStore, SharedFiles};
use brickstead_common::rules::{Mode, Rules};
use brickstead_common::threads::{self, Mutex};
use brickstead_server::pace::Shown;
use brickstead_server::{Server, TICK_HZ};
use wasm_bindgen::prelude::*;
use web_time::Instant;

use crate::web::net::sleep;
use crate::web::save::Unsaved;

/// How often the worker looks for a world to run, in milliseconds.
const IDLE_MS: i32 = 10;

/// A world to run.
struct World {
    id: String,
    seed: u64,
    mode: Option<Mode>,
    game: ServerEnd,
    pace: Shown,
    unsaved: Unsaved,
}

static NEXT: Mutex<Vec<World>> = Mutex::new(Vec::new());

thread_local! {
    /// Whether the worker has been started (by the page).
    static STARTED: Cell<bool> = const { Cell::new(false) };
}

/// Have `world` run in the worker, saying in `pace` how it goes, and connect
/// to it.
pub fn start(world: &crate::worlds::WorldInfo, pace: Shown) -> ClientEnd {
    let (ours, game) = protocol::in_process();
    NEXT.lock().expect("lock poisoned").push(World {
        id: world.id.clone(),
        seed: world.seed,
        mode: world.mode,
        game,
        pace,
        unsaved: Unsaved::new(),
    });
    if !STARTED.replace(true)
        && let Err(err) = crate::web::threads::start("server_main")
    {
        log::error!("starting the server's worker: {err:?}");
    }
    ours
}

/// The server worker's life.
#[wasm_bindgen]
pub async fn server_main() {
    threads::set_waits();
    loop {
        let next = {
            let mut next = NEXT.lock().expect("lock poisoned");
            (!next.is_empty()).then(|| next.remove(0))
        };
        match next {
            Some(world) => serve(world).await,
            None => sleep(IDLE_MS).await,
        }
    }
}

/// Run a world until the game hangs up, then save it.
async fn serve(world: World) {
    let _unsaved = world.unsaved;
    let files = crate::web::save::load(&world.id).await;
    let is_named = |f: &SharedFiles| {
        let f = f.lock().expect("lock poisoned");
        f.files.contains_key(crate::worlds::META)
    };
    if files.as_ref().is_some_and(|f| !is_named(f)) {
        crate::worlds::keep_meta(&world.id, world.seed, world.mode).await;
    }
    let mut server = Server::new(world.seed, files.clone().map(saves));
    if let Some(mode) = world.mode {
        server.made_with(Rules::new(mode));
    }
    server.work_ahead();
    server.show_pace(world.pace);
    server.join_here(world.game);
    // Copied out alongside, as that takes a while.
    let over = Rc::new(Cell::new(false));
    let copied = Rc::new(Cell::new(files.is_none()));
    if let Some(files) = files {
        let (over, copied) = (over.clone(), copied.clone());
        wasm_bindgen_futures::spawn_local(async move {
            while !over.get() {
                crate::web::save::flush(&world.id, &files).await;
                let next = Instant::now() + crate::web::save::FLUSH_EVERY;
                while !over.get() && Instant::now() < next {
                    sleep(IDLE_MS).await;
                }
            }
            crate::web::save::flush(&world.id, &files).await;
            copied.set(true);
        });
    }
    let period = Duration::from_secs(1) / TICK_HZ;
    let mut next_tick = Instant::now();
    while server.has_host() {
        server.tick();
        // Too far behind, the world just runs slow.
        next_tick = (next_tick + period).max(Instant::now() - 3 * period);
        let wait = next_tick.saturating_duration_since(Instant::now());
        sleep(wait.as_millis() as i32).await;
    }
    // It saves on its way out.
    drop(server);
    over.set(true);
    while !copied.get() {
        sleep(IDLE_MS).await;
    }
}

fn saves(files: SharedFiles) -> Box<dyn brickstead_server::Saves> {
    Box::new(RegionStore::new(MemBackend { files }))
}
