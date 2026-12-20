//! The client's connection to a game: for now always singleplayer, with
//! the server in-process (§7.1). Natively it runs on its own thread; in
//! the browser it is ticked from the frame loop until it moves to a Web
//! Worker.

use std::time::Duration;

use glam::DVec3;
use superbrick_common::lattice::SectionPos;
use superbrick_common::protocol::{ClientEnd, ClientMsg, Disconnected, EditOp, ServerMsg};
use superbrick_common::worldgen::GEN_VERSION;
use superbrick_server::Server;
use web_time::Instant;

use crate::terrain::{Terrain, TerrainEvent};

/// How long terrain must stay idle before it counts as loaded (the server
/// streams over several ticks, so a single idle frame proves little).
const SETTLE: Duration = Duration::from_millis(500);

pub struct Session {
    end: ClientEnd,
    terrain: Option<Terrain>,
    /// Section the server was last told the camera is in.
    reported: Option<SectionPos>,
    idle_since: Option<Instant>,
    #[cfg(target_arch = "wasm32")]
    server: Server,
}

impl Session {
    pub fn singleplayer(seed: u64) -> Self {
        let mut server = Server::new(seed, None);
        let end = server.connect();
        end.send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
        })
        .expect("server just started");

        #[cfg(not(target_arch = "wasm32"))]
        std::thread::Builder::new()
            .name("server".into())
            .spawn(move || {
                let period = Duration::from_secs(1) / superbrick_server::TICK_HZ;
                // Runs until the client hangs up.
                while server.has_clients() {
                    let start = Instant::now();
                    server.tick();
                    std::thread::sleep(period.saturating_sub(start.elapsed()));
                }
            })
            .expect("failed to spawn server thread");

        Self {
            end,
            terrain: None,
            reported: None,
            idle_since: None,
            #[cfg(target_arch = "wasm32")]
            server,
        }
    }

    pub fn update(
        &mut self,
        cam: DVec3,
        budget: Duration,
        mut emit: impl FnMut(TerrainEvent),
    ) -> Result<(), Disconnected> {
        #[cfg(target_arch = "wasm32")]
        self.server.tick();

        let section = SectionPos::containing(cam.floor().as_i64vec3());
        if self.reported != Some(section) {
            self.end.send(ClientMsg::Position(cam))?;
            self.reported = Some(section);
        }

        while let Some(msg) = self.end.try_recv()? {
            match msg {
                ServerMsg::Welcome { seed, gen_version } => {
                    log::info!("joined: seed {seed}, generator v{gen_version}");
                    self.terrain = Some(Terrain::new(seed));
                }
                msg => match &mut self.terrain {
                    Some(t) => t.handle(msg, &mut emit),
                    None => log::warn!("message before welcome: {msg:?}"),
                },
            }
        }

        if let Some(t) = &mut self.terrain {
            t.update(cam, budget, &mut emit);
            for msg in t.take_outbox() {
                self.end.send(msg)?;
            }
            if t.is_idle() {
                self.idle_since.get_or_insert_with(Instant::now);
            } else {
                self.idle_since = None;
            }
        }
        Ok(())
    }

    pub fn terrain(&self) -> Option<&Terrain> {
        self.terrain.as_ref()
    }

    /// Ask the server to change the world.
    pub fn edit(&mut self, op: EditOp) {
        // A lost connection shows up in the next update.
        let _ = self.end.send(ClientMsg::Edit(op));
    }

    /// Terrain around the camera has finished loading.
    pub fn is_loaded(&self) -> bool {
        self.idle_since.is_some_and(|t| t.elapsed() >= SETTLE)
    }
}
