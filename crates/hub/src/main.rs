//! The hub (§7.5): accounts, which players make and sign in to
//! with passkeys on its website, and the list of public servers. It can
//! serve the game too.
//!
//! ```text
//! superbrick-hub --origin https://HOST [--listen 127.0.0.1:8080]
//!     [--data DIR] [--behind-proxy] [--private-servers]
//!     [--own-server HOST:PORT] [--game DIR] [--cdn URL] [--reports DIR]
//!     [--no-registration] [--invite]
//! ```
//!
//! It speaks plain HTTP, for a proxy in front of it to serve as HTTPS at
//! `--origin`: passkeys only work there, and are tied to that host for
//! good. With `--behind-proxy` it takes the proxy's word
//! (`X-Forwarded-For`) for who's asking; without a proxy anyone could make
//! that up. For trying it out, `--origin http://localhost:8080` works
//! without one.
//!
//! With `--game` it serves the website in that folder (as `web/pack.sh` makes
//! it): the front page at `/` and the game at `/play`. The accounts are at `/account` either way.
//!
//! With `--cdn` browsers get the game's large files from there, which is to
//! fetch what it's asked for from this website's `/game/` and `/sounds/`.
//!
//! Public servers are only listed if they're out on the internet, unless
//! `--private-servers`. One of ours which others do reach there, but whose
//! name leads to a private address on this network, is let in with
//! `--own-server` (as many times as there are such).
//!
//! With `--no-registration` only who has an invite can make an account.
//! `--invite`, with the arguments the server runs with, prints a link that
//! lets one person in, and exits. The server may be running meanwhile.
//!
//! In the data folder, `hub-key` signs who players are, and must be kept
//! secret; `hub.db` holds the accounts. (Folders made up to 0.2.5 have them as
//! `master-key` and `master.db`, and go on so.) What players say is wrong
//! (`/report`) goes to its `reports`, or where `--reports` says.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, bail};
use superbrick_common::auth::Identity;
use superbrick_common::hub;

mod app;
mod db;
mod files;
mod limit;
mod reports;
mod servers;
#[cfg(test)]
mod tests;
mod waiting;

use app::{App, Settings};
use db::Db;
use files::Files;

const USAGE: &str = "superbrick-hub --origin https://HOST [--listen 127.0.0.1:8080] \
    [--data DIR] [--behind-proxy] [--private-servers] [--own-server HOST:PORT] \
    [--game DIR] [--cdn URL] [--reports DIR] [--no-registration] [--invite]";

struct Args {
    listen: SocketAddr,
    data: PathBuf,
    /// Print an invite, and that's all.
    invite: bool,
    settings: Settings,
}

/// `name` in `dir`, or what it was called up to 0.2.5 if that's what's there.
/// It isn't renamed: a database is several files while it's in use, and an
/// older version gone back to would start afresh, without the accounts.
fn or_older(dir: &Path, name: &str, old: &str) -> PathBuf {
    let (new, old) = (dir.join(name), dir.join(old));
    if !new.exists() && old.exists() {
        old
    } else {
        new
    }
}

fn args() -> anyhow::Result<Args> {
    let mut listen = SocketAddr::from(([127, 0, 0, 1], 8080));
    let mut data = or_older(Path::new(""), "hub", "master");
    let (mut origin, mut behind_proxy, mut private_servers) = (None, false, false);
    let mut own_servers = Vec::new();
    let (mut reports, mut cdn) = (None, None);
    let (mut game, mut registration, mut invite) = (None, true, false);
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut value = || it.next().with_context(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--listen" => listen = value()?.parse().context("--listen takes IP:PORT")?,
            "--data" => data = value()?.into(),
            "--origin" => origin = Some(value()?),
            "--behind-proxy" => behind_proxy = true,
            "--private-servers" => private_servers = true,
            "--own-server" => own_servers.push(value()?),
            "--game" => game = Some(PathBuf::from(value()?)),
            "--cdn" => cdn = Some(value()?.trim_end_matches('/').to_string()),
            "--reports" => reports = Some(PathBuf::from(value()?)),
            "--no-registration" => registration = false,
            "--invite" => invite = true,
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            other => bail!("unknown argument {other:?}\n{USAGE}"),
        }
    }
    let origin = origin.with_context(|| format!("--origin is needed\n{USAGE}"))?;
    let reports = reports.unwrap_or_else(|| data.join("reports"));
    Ok(Args {
        listen,
        data,
        invite,
        settings: Settings {
            origin: hub::clean_url(&origin).map_err(anyhow::Error::msg)?,
            behind_proxy,
            private_servers,
            own_servers,
            registration,
            reports,
            patience: Duration::from_secs(30),
            game: (game.as_deref())
                .map(|dir| Files::load(dir, cdn.as_deref()))
                .transpose()?,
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
        invite,
        settings,
    } = args()?;
    let accounts = or_older(&data, "hub.db", "master.db");
    if invite {
        // Making them here would leave the server without its own.
        if !accounts.exists() {
            bail!("there are no accounts in {}", data.display());
        }
        let code = Db::open(&accounts)
            .context("opening the accounts")?
            .new_invite(hub::now())?;
        println!("{}{}#invite={code}", settings.origin, app::ACCOUNT_PAGE);
        return Ok(());
    }
    std::fs::create_dir_all(&data).with_context(|| format!("making {}", data.display()))?;
    let identity = Identity::load_or_create(&or_older(&data, "hub-key", "master-key"))
        .context("reading the key accounts are signed with")?;
    let db = Db::open(&accounts).context("opening the accounts")?;
    log::info!("serving {} on {listen}", settings.origin);
    let app = App::new(settings, identity, db)?;
    let listener = tokio::net::TcpListener::bind(listen)
        .await
        .with_context(|| format!("listening on {listen}"))?;
    serve(listener, app, stopped(), GRACE).await?;
    Ok(())
}

/// How long requests going on have to finish once we're to stop.
const GRACE: Duration = Duration::from_secs(10);

/// Answer requests until `stopped`, and then for `grace` at most: whoever
/// holds a connection open doesn't hold up a restart.
async fn serve(
    listener: tokio::net::TcpListener,
    app: Arc<App>,
    stopped: impl Future<Output = ()> + Send + 'static,
    grace: Duration,
) -> std::io::Result<()> {
    let service = app::router(app).into_make_service_with_connect_info::<SocketAddr>();
    let (stop, stopping) = tokio::sync::oneshot::channel();
    let serving = axum::serve(listener, service).with_graceful_shutdown(async move {
        stopped.await;
        let _ = stop.send(());
    });
    let late = async {
        let _ = stopping.await;
        tokio::time::sleep(grace).await;
    };
    tokio::select! {
        ended = serving.into_future() => ended,
        () = late => Ok(()),
    }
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

#[cfg(test)]
mod older {
    use super::*;

    #[test]
    fn a_folder_made_by_an_older_version_goes_on_as_it_is() {
        let dir = std::env::temp_dir().join(format!("hub-older-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let of = |dir: &Path| or_older(dir, "hub.db", "master.db");
        assert_eq!(of(&dir), dir.join("hub.db"));
        std::fs::write(dir.join("master.db"), "").unwrap();
        assert_eq!(of(&dir), dir.join("master.db"));
        std::fs::write(dir.join("hub.db"), "").unwrap();
        assert_eq!(of(&dir), dir.join("hub.db"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
