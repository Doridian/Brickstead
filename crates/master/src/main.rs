//! The master server (§7.5): accounts, which players make and sign in to
//! with passkeys on its website, and the list of public servers.
//!
//! ```text
//! superbrick-master --origin https://HOST [--listen 127.0.0.1:8080]
//!     [--data DIR] [--behind-proxy] [--private-servers]
//! ```
//!
//! It speaks plain HTTP, for a proxy in front of it to serve as HTTPS at
//! `--origin`: passkeys only work there, and are tied to that host for
//! good. With `--behind-proxy` it takes the proxy's word
//! (`X-Forwarded-For`) for who's asking; without a proxy anyone could make
//! that up. For trying it out, `--origin http://localhost:8080` works
//! without one.
//!
//! In the data folder, `master-key` signs who players are, and must be kept
//! secret; `master.db` holds the accounts.

use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::{Context, bail};
use superbrick_common::auth::Identity;
use superbrick_common::master;

mod app;
mod db;
mod limit;
mod servers;
#[cfg(test)]
mod tests;

use app::{App, Settings};
use db::Db;

const USAGE: &str = "superbrick-master --origin https://HOST [--listen 127.0.0.1:8080] \
    [--data DIR] [--behind-proxy] [--private-servers]";

struct Args {
    listen: SocketAddr,
    data: PathBuf,
    settings: Settings,
}

fn args() -> anyhow::Result<Args> {
    let mut listen = SocketAddr::from(([127, 0, 0, 1], 8080));
    let mut data = PathBuf::from("master");
    let (mut origin, mut behind_proxy, mut private_servers) = (None, false, false);
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut value = || it.next().with_context(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--listen" => listen = value()?.parse().context("--listen takes IP:PORT")?,
            "--data" => data = value()?.into(),
            "--origin" => origin = Some(value()?),
            "--behind-proxy" => behind_proxy = true,
            "--private-servers" => private_servers = true,
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            other => bail!("unknown argument {other:?}\n{USAGE}"),
        }
    }
    let origin = origin.with_context(|| format!("--origin is needed\n{USAGE}"))?;
    Ok(Args {
        listen,
        data,
        settings: Settings {
            origin: master::clean_url(&origin).map_err(anyhow::Error::msg)?,
            behind_proxy,
            private_servers,
        },
    })
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("info,wtransport=warn"),
    )
    .init();
    let Args {
        listen,
        data,
        settings,
    } = args()?;
    std::fs::create_dir_all(&data).with_context(|| format!("making {}", data.display()))?;
    let identity = Identity::load_or_create(&data.join("master-key"))
        .context("reading the key accounts are signed with")?;
    let db = Db::open(&data.join("master.db")).context("opening the accounts")?;
    log::info!("serving {} on {listen}", settings.origin);
    let app = App::new(settings, identity, db)?;
    let listener = tokio::net::TcpListener::bind(listen)
        .await
        .with_context(|| format!("listening on {listen}"))?;
    axum::serve(
        listener,
        app::router(app).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(stopped())
    .await?;
    Ok(())
}

async fn stopped() {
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
}
