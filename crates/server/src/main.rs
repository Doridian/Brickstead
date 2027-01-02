//! Dedicated server: a world served over WebTransport (§7.2).
//!
//! ```text
//! brickstead-server [--world DIR] [--seed SEED] [--port 4433] [--name NAME]
//!     [--public|--no-public] [--lan|--no-lan] [--hub URL]
//!     [--accounts|--offline] [--metrics ADDRESS:PORT]
//! ```
//!
//! A new world is made from a random seed unless one is given (a number, or
//! any word), and keeps it in `world.txt` in its folder.
//!
//! What isn't given as an argument is set in `server.toml` in the world
//! folder. Commands typed in its console are carried out: `help` lists
//! them.
//!
//! The server is known by its key (`server-key` in the world folder, to be
//! kept secret). Browsers that don't find it through the hub need
//! its TLS certificate's hash instead, which is printed and kept in
//! `cert-hash`; certificates are replaced every 10 days.

use std::net::{Ipv6Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use brickstead_common::auth::{self, Accept, ServerStatus};
use brickstead_common::seed;
use brickstead_server::access::Access;
use brickstead_server::behind::Behind;
use brickstead_server::config::Config;
use brickstead_server::listing::{self, Listed};
use brickstead_server::metrics::Meter;
use brickstead_server::net::{self, ConnectRequest, Door, Listener};
use brickstead_server::revoked::Revoked;
use brickstead_server::{Server, TICK_HZ, lan};

/// The server people download is linked with musl, whose allocator has one
/// lock for all threads: ticks waited up to 38 ms for it with 80 players
/// about, whenever a thread making terrain was put off while it had it. (No
/// huge pages: the kernel takes up to 60 ms to clear the way for one.)
#[cfg(target_os = "linux")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Certificates last 14 days; a new one is swapped in well before that.
/// Browsers joining after a rotation need the new hash, which is logged,
/// written to `cert-hash` in the world folder and told the hub.
const ROTATE_EVERY: Duration = Duration::from_secs(10 * 24 * 60 * 60);

const USAGE: &str = "brickstead-server [--world DIR] [--seed SEED] [--port 4433] [--name NAME] \
    [--public|--no-public] [--lan|--no-lan] [--hub URL] [--accounts|--offline] \
    [--metrics ADDRESS:PORT]";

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
    let (mut seed, mut world) = (None, None);
    let mut overrides: Vec<Override> = Vec::new();
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut value = || it.next().with_context(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--port" => {
                let port = value()?.parse()?;
                overrides.push(Box::new(move |c| c.port = port));
            }
            "--seed" => seed = Some(seed::typed(&value()?)),
            "--world" => world = Some(value()?.into()),
            "--name" => {
                let name = value()?;
                overrides.push(Box::new(move |c| c.name = name));
            }
            "--hub" => {
                let url = value()?;
                overrides.push(Box::new(move |c| c.hub = Some(url)));
            }
            "--public" => overrides.push(Box::new(|c| c.public = true)),
            "--no-public" => overrides.push(Box::new(|c| c.public = false)),
            "--lan" => overrides.push(Box::new(|c| c.lan = true)),
            "--no-lan" => overrides.push(Box::new(|c| c.lan = false)),
            "--accounts" => overrides.push(Box::new(|c| c.accounts = Some(true))),
            "--offline" => overrides.push(Box::new(|c| c.accounts = Some(false))),
            "--metrics" => {
                let at = value()?.parse().context("--metrics takes ADDRESS:PORT")?;
                overrides.push(Box::new(move |c| c.metrics = Some(at)));
            }
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            other => bail!("unknown argument {other:?}\n{USAGE}"),
        }
    }
    let world: PathBuf =
        world.unwrap_or_else(|| brickstead_server::seed::folder("worlds".as_ref(), seed));
    std::fs::create_dir_all(&world).with_context(|| format!("making {}", world.display()))?;
    let mut config = Config::load(&world)?;
    for change in overrides {
        change(&mut config);
    }
    let config = config.checked()?;
    Ok(Args {
        seed: brickstead_server::seed::of_world(&world, seed)?,
        world,
        config,
    })
}

/// How long ticks take, summed up now and then.
#[derive(Default)]
struct Pace {
    took: Vec<Duration>,
}

/// How often that's said, in ticks.
const PACE_TICKS: usize = 30 * TICK_HZ as usize;

struct Said {
    /// The world runs slower than it should.
    late: bool,
    text: String,
}

impl Pace {
    /// A tick took `took` of the `period` it has. Says how it's been going
    /// every so often.
    fn tick(&mut self, took: Duration, period: Duration) -> Option<Said> {
        self.took.push(took);
        if self.took.len() < PACE_TICKS {
            return None;
        }
        let mut all = std::mem::take(&mut self.took);
        // (A tick that's late puts off those after it.)
        let lost: Duration = all.iter().map(|t| t.saturating_sub(period)).sum();
        all.sort();
        let ms = |t: Duration| t.as_secs_f64() * 1e3;
        let at = |p: f64| ms(all[(all.len() as f64 * p) as usize]);
        let share = lost.as_secs_f64() / (period.as_secs_f64() * all.len() as f64);
        let late = share > 0.02;
        let mut text = format!(
            "ticks take {:.1} ms (99%: {:.1}, longest {:.1}) of {:.0}",
            at(0.5),
            at(0.99),
            ms(all[all.len() - 1]),
            ms(period)
        );
        if late {
            text = format!("can't keep up, running {:.0}% slow: {text}", share * 100.0);
        }
        Some(Said { late, text })
    }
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
    let saves = Behind::open(&world).with_context(|| format!("opening {}", world.display()))?;
    let saved = saves.saved();
    let packs = world.join("packs");
    let read = brickstead_server::packs::Packs::read(&packs);
    let mut server = Server::with_packs(seed, Some(Box::new(saves)), read);
    server.watch_packs(packs, config.packs_watch);
    server.access = access;
    let (rules, upkeep) = config.rules(*server.rules(), server.upkeep())?;
    server.set_rules(rules);
    server.set_upkeep(upkeep);
    server.dedicated(config.rules.keys().cloned().collect());
    server.work_ahead();
    server.max_players = config.max_players.into();

    let accept = match config.accounts_at() {
        Some(hub) => {
            server.lookup = Some(listing::lookup(hub.to_string()));
            listing::kept_key(&world, hub).map(Accept::Accounts)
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
            rules: server.rules().told(),
            ..Default::default()
        },
    ));
    door.set_password(auth::password(&config.password));

    if let Some(hub) = config.accounts_at() {
        *door.revoked.write().expect("not poisoned") = Revoked::load(&world, hub);
    }

    let rt = tokio::runtime::Runtime::new()?;
    let mut meter = (config.metrics)
        .map(|at| rt.block_on(Meter::start(at, &mut server, door.clone(), saved)))
        .transpose()?;
    let addr = SocketAddr::from((Ipv6Addr::UNSPECIFIED, config.port));
    let certificate = net::self_signed()?;
    // The land around the start takes a quarter of a second to work out (its
    // rivers and towns), which the first to join would hold everyone up with.
    server.spawn();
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
                    log::info!("new certificate hash BRICKSTEAD_CERT_HASH={hash}");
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
        brickstead_common::GAME_NAME,
        world.display(),
        config.name,
        config.port
    );
    match config.accounts_at() {
        Some(hub) => log::info!("players need an account at {hub}"),
        None => log::info!("players don't need an account: they're known by their keys"),
    }
    log::info!("server key {}", auth::hex(&key));
    let place = match &config.address {
        Some(a) if a.contains(':') => a.clone(),
        Some(a) => format!("{a}:{}", config.port),
        None => format!("ADDRESS:{}", config.port),
    };
    log::info!(
        "for others to join: {} (with the key they get to this server or none)",
        auth::with_key(&place, &key)
    );
    log::info!(
        "connect with BRICKSTEAD_CONNECT=https://localhost:{}",
        config.port
    );
    log::info!("certificate hash, for browsers: BRICKSTEAD_CERT_HASH={hash}");
    let mut rules = *server.rules();
    let listed = Listed::start(&config, door.clone(), &world);
    let announced = config
        .lan
        .then(|| lan::announce(&key, &config.name, config.port))
        .and_then(|a| {
            a.inspect_err(|err| log::warn!("not announced on the local network: {err:#}"))
                .ok()
        });

    let period = Duration::from_secs(1) / TICK_HZ;
    let mut pace = Pace::default();
    while stop.try_recv().is_err() {
        let start = Instant::now();
        while let Ok(r) = requests.try_recv() {
            server.admit(r);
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
        if *server.rules() != rules {
            rules = *server.rules();
            door.status.write().expect("not poisoned").rules = rules.told();
        }
        let took = start.elapsed();
        if let Some(meter) = &mut meter {
            meter.tick(&server, took);
        }
        if let Some(said) = pace.tick(took, period) {
            log::log!(
                if said.late {
                    log::Level::Warn
                } else {
                    log::Level::Debug
                },
                "{} players; {}",
                server.players(),
                said.text
            );
        }
        std::thread::sleep(period.saturating_sub(took));
    }
    log::info!("stopping");
    drop(server); // saves
    drop(announced);
    drop(listed);
    rt.shutdown_timeout(Duration::from_secs(1));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_servers_say_so() {
        let period = Duration::from_millis(33);
        let run = |ms: &dyn Fn(usize) -> u64| {
            let mut pace = Pace::default();
            (0..PACE_TICKS)
                .filter_map(|i| pace.tick(Duration::from_millis(ms(i)), period))
                .next_back()
                .expect("said after a while")
        };
        assert!(!run(&|_| 5).late);
        // One slow one, as when saving, is no matter.
        assert!(!run(&|i| if i == 7 { 400 } else { 5 }).late);
        let slow = run(&|_| 40);
        assert!(slow.late && slow.text.contains("21% slow"), "{}", slow.text);
    }
}
