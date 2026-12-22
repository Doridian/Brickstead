//! Dedicated server: a world served over WebTransport (§7.2).
//!
//! ```text
//! superbrick-server [--world DIR] [--seed 1] [--port 4433] [--name NAME]
//!     [--public|--no-public] [--lan|--no-lan] [--master URL]
//!     [--accounts|--offline]
//! ```
//!
//! What isn't given as an argument is set in `server.toml` in the world
//! folder. Commands typed in its console are carried out: `help` lists
//! them.
//!
//! The server is known by its key (`server-key` in the world folder, to be
//! kept secret). Browsers that don't find it through the master server need
//! its TLS certificate's hash instead, which is printed and kept in
//! `cert-hash`; certificates are replaced every 10 days.

use std::net::{Ipv6Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use superbrick_common::auth::{self, Accept, ServerStatus};
use superbrick_common::region::{FsBackend, RegionStore};
use superbrick_server::access::Access;
use superbrick_server::config::Config;
use superbrick_server::listing::{self, Listed};
use superbrick_server::net::{self, ConnectRequest, Door, Listener};
use superbrick_server::{Server, TICK_HZ, lan};

/// Certificates last 14 days; a new one is swapped in well before that.
/// Browsers joining after a rotation need the new hash, which is logged,
/// written to `cert-hash` in the world folder and told the master server.
const ROTATE_EVERY: Duration = Duration::from_secs(10 * 24 * 60 * 60);

const USAGE: &str = "superbrick-server [--world DIR] [--seed 1] [--port 4433] [--name NAME] \
    [--public|--no-public] [--lan|--no-lan] [--master URL] [--accounts|--offline]";

fn write_hash(path: &std::path::Path, hash: &str) {
    if let Err(err) = std::fs::write(path, format!("{hash}\n")) {
        log::warn!("couldn't write {}: {err}", path.display());
    }
}

/// A setting given as an argument.
type Override = Box<dyn FnOnce(&mut Config)>;

struct Args {
    seed: u64,
    world: PathBuf,
    config: Config,
}

fn args() -> anyhow::Result<Args> {
    let (mut seed, mut world) = (1, None);
    let mut overrides: Vec<Override> = Vec::new();
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut value = || it.next().with_context(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--port" => {
                let port = value()?.parse()?;
                overrides.push(Box::new(move |c| c.port = port));
            }
            "--seed" => seed = value()?.parse()?,
            "--world" => world = Some(value()?.into()),
            "--name" => {
                let name = value()?;
                overrides.push(Box::new(move |c| c.name = name));
            }
            "--master" => {
                let url = value()?;
                overrides.push(Box::new(move |c| c.master = Some(url)));
            }
            "--public" => overrides.push(Box::new(|c| c.public = true)),
            "--no-public" => overrides.push(Box::new(|c| c.public = false)),
            "--lan" => overrides.push(Box::new(|c| c.lan = true)),
            "--no-lan" => overrides.push(Box::new(|c| c.lan = false)),
            "--accounts" => overrides.push(Box::new(|c| c.accounts = Some(true))),
            "--offline" => overrides.push(Box::new(|c| c.accounts = Some(false))),
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            other => bail!("unknown argument {other:?}\n{USAGE}"),
        }
    }
    let world: PathBuf = world.unwrap_or_else(|| format!("worlds/seed-{seed}").into());
    std::fs::create_dir_all(&world).with_context(|| format!("making {}", world.display()))?;
    let mut config = Config::load(&world)?;
    for change in overrides {
        change(&mut config);
    }
    Ok(Args {
        seed,
        world,
        config: config.checked()?,
    })
}

fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("info,mdns_sd=warn,wtransport=warn"),
    )
    .init();
    let Args {
        seed,
        world,
        config,
    } = args()?;
    // Who may join, before anything: without it, nobody does.
    let access = Access::load(&world)?;
    let identity = auth::Identity::load_or_create(&world.join("server-key"))
        .context("reading the server's key")?;
    let key = identity.public();
    let saves = RegionStore::new(
        FsBackend::new(&world).with_context(|| format!("opening {}", world.display()))?,
    );
    let mut server = Server::new(seed, Some(Box::new(saves)));
    server.access = access;
    server.max_players = config.max_players.into();

    let accept = match config.accounts_at() {
        Some(master) => {
            server.lookup = Some(listing::lookup(master.to_string()));
            listing::kept_key(&world, master).map(Accept::Accounts)
        }
        None => Some(Accept::Keys),
    };
    let door = Arc::new(Door::new(
        identity,
        accept,
        ServerStatus {
            name: config.name.clone(),
            description: config.description.clone(),
            players: 0,
            max_players: config.max_players,
            accounts: config.accounts_at().map(str::to_string),
        },
    ));

    let rt = tokio::runtime::Runtime::new()?;
    let addr = SocketAddr::from((Ipv6Addr::UNSPECIFIED, config.port));
    let certificate = net::self_signed()?;
    let listener =
        Arc::new(rt.block_on(async { Listener::bind(addr, certificate, door.clone()) })?);
    let hash = auth::hex(&door.cert());
    let hash_file = world.join("cert-hash");
    write_hash(&hash_file, &hash);
    let (connect, requests) = mpsc::channel::<ConnectRequest>();
    rt.spawn(listener.clone().run(connect));
    let rotating = door.clone();
    rt.spawn(async move {
        loop {
            tokio::time::sleep(ROTATE_EVERY).await;
            match net::self_signed().and_then(|c| listener.rotate(c)) {
                Ok(()) => {
                    let hash = auth::hex(&rotating.cert());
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
    // The console, for as long as there is one.
    let (typed, console) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines() {
            let Ok(line) = line else { return };
            if typed.send(line).is_err() {
                return;
            }
        }
    });

    log::info!(
        "{} serving {} (seed {seed}) as {:?} on port {}",
        superbrick_common::GAME_NAME,
        world.display(),
        config.name,
        config.port
    );
    match config.accounts_at() {
        Some(master) => log::info!("players need an account at {master}"),
        None => log::info!("players don't need an account: they're known by their keys"),
    }
    log::info!("server key {}", auth::hex(&key));
    log::info!(
        "connect with SUPERBRICK_CONNECT=https://localhost:{}",
        config.port
    );
    log::info!("certificate hash, for browsers: SUPERBRICK_CERT_HASH={hash}");
    let listed = Listed::start(&config, door.clone(), &world);
    let announced = config
        .lan
        .then(|| lan::announce(&key, &config.name, config.port))
        .and_then(|a| {
            a.inspect_err(|err| log::warn!("not announced on the local network: {err:#}"))
                .ok()
        });

    let period = Duration::from_secs(1) / TICK_HZ;
    while stop.try_recv().is_err() {
        let start = Instant::now();
        while let Ok(r) = requests.try_recv() {
            let _ = r.reply.send(server.join(r.player, r.ip));
        }
        while let Ok(line) = console.try_recv() {
            let reply = server.console(&line);
            if !reply.is_empty() {
                println!("{reply}");
            }
        }
        server.tick();
        let players = server.players().try_into().unwrap_or(u16::MAX);
        if door.status.read().expect("not poisoned").players != players {
            door.status.write().expect("not poisoned").players = players;
        }
        std::thread::sleep(period.saturating_sub(start.elapsed()));
    }
    log::info!("stopping");
    drop(server); // saves
    drop(announced);
    drop(listed);
    rt.shutdown_timeout(Duration::from_secs(1));
    Ok(())
}
