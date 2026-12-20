//! Dedicated server: a world served over WebTransport (§7.2).
//!
//! ```text
//! superbrick-server [--port 4433] [--seed 1] [--world DIR]
//! ```
//!
//! It prints a URL and certificate hash for clients
//! (`SUPERBRICK_CONNECT` and `SUPERBRICK_CERT_HASH`), and keeps the current
//! hash in `cert-hash` in the world folder: certificates are replaced every
//! 10 days.

use std::net::{Ipv6Addr, SocketAddr};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use superbrick_common::region::{FsBackend, RegionStore};
use superbrick_server::net::{self, ConnectRequest, Listener};
use superbrick_server::{Server, TICK_HZ};

/// Certificates last 14 days; a new one is swapped in well before that.
/// Clients joining after a rotation need the new hash, which is logged and
/// written to `cert-hash` in the world folder.
const ROTATE_EVERY: Duration = Duration::from_secs(10 * 24 * 60 * 60);

fn write_hash(path: &std::path::Path, hash: &str) {
    if let Err(err) = std::fs::write(path, format!("{hash}\n")) {
        log::warn!("couldn't write {}: {err}", path.display());
    }
}

struct Args {
    port: u16,
    seed: u64,
    world: Option<std::path::PathBuf>,
}

fn args() -> anyhow::Result<Args> {
    let mut args = Args {
        port: 4433,
        seed: 1,
        world: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut value = || it.next().with_context(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--port" => args.port = value()?.parse()?,
            "--seed" => args.seed = value()?.parse()?,
            "--world" => args.world = Some(value()?.into()),
            "-h" | "--help" => {
                println!("superbrick-server [--port 4433] [--seed 1] [--world DIR]");
                std::process::exit(0);
            }
            other => bail!("unknown argument {other:?}"),
        }
    }
    Ok(args)
}

fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let args = args()?;
    let world = args
        .world
        .unwrap_or_else(|| format!("worlds/seed-{}", args.seed).into());
    let saves = RegionStore::new(
        FsBackend::new(&world).with_context(|| format!("opening {}", world.display()))?,
    );
    let mut server = Server::new(args.seed, Some(Box::new(saves)));

    let rt = tokio::runtime::Runtime::new()?;
    let identity = net::self_signed()?;
    let hash = net::cert_hash(&identity);
    let addr = SocketAddr::from((Ipv6Addr::UNSPECIFIED, args.port));
    let listener = Arc::new(rt.block_on(async { Listener::bind(addr, identity) })?);
    let hash_file = world.join("cert-hash");
    write_hash(&hash_file, &hash);
    let (connect, requests) = mpsc::channel::<ConnectRequest>();
    rt.spawn(listener.clone().run(connect));
    rt.spawn(async move {
        loop {
            tokio::time::sleep(ROTATE_EVERY).await;
            let rotated = net::self_signed().and_then(|identity| {
                let hash = net::cert_hash(&identity);
                listener.rotate(identity)?;
                Ok(hash)
            });
            match rotated {
                Ok(hash) => {
                    log::info!("new certificate hash SUPERBRICK_CERT_HASH={hash}");
                    write_hash(&hash_file, &hash);
                }
                Err(err) => log::error!("certificate rotation failed: {err:#}"),
            }
        }
    });
    let (stop_tx, stop) = mpsc::channel::<()>();
    rt.spawn(async move {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{SignalKind, signal};
            let mut term = signal(SignalKind::terminate()).expect("SIGTERM handler");
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = term.recv() => {}
            }
        }
        #[cfg(not(unix))]
        let _ = tokio::signal::ctrl_c().await;
        let _ = stop_tx.send(());
    });

    log::info!(
        "{} serving {} (seed {}) on port {}",
        superbrick_common::GAME_NAME,
        world.display(),
        args.seed,
        args.port
    );
    log::info!(
        "connect with SUPERBRICK_CONNECT=https://localhost:{}",
        args.port
    );
    log::info!("certificate hash SUPERBRICK_CERT_HASH={hash}");

    let period = Duration::from_secs(1) / TICK_HZ;
    while stop.try_recv().is_err() {
        let start = Instant::now();
        while let Ok(request) = requests.try_recv() {
            let _ = request.send(server.connect());
        }
        server.tick();
        std::thread::sleep(period.saturating_sub(start.elapsed()));
    }
    log::info!("stopping");
    drop(server); // saves
    rt.shutdown_timeout(Duration::from_secs(1));
    Ok(())
}
