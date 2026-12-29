//! The hub (§7.5): accounts, which players make and sign in to
//! with passkeys on its website, and the list of public servers. It can
//! serve the game too.
//!
//! ```text
//! brickstead-hub --origin https://HOST [--listen 127.0.0.1:8080]
//!     [--data DIR] [--behind-proxy] [--private-servers]
//!     [--own-server HOST:PORT] [--official KEY]
//!     [--game DIR] [--cdn URL] [--reports DIR]
//!     [--issues URL --issues-token FILE] [--no-registration] [--invite]
//!     [--mail-server HOST:PORT --mail-from ADDRESS]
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
//! The server with the key `--official` (which it says when it starts) gets a
//! checkmark in the list; that can be given more than once, too.
//!
//! An account is activated by a link sent to its owner's e-mail address, which
//! they can sign in with too. `--mail-server` is the relay that sends those,
//! which has to take mail from here without a password or encryption: one on
//! this computer or network. Without it nobody can make an account; but at a
//! `http://localhost` origin, for trying it out, mails go to the log.
//!
//! With `--no-registration` only who has an invite can make an account.
//! `--invite`, with the arguments the server runs with, prints a link that
//! lets one person in, and exits. The server may be running meanwhile.
//!
//! In the data folder, `hub-key` signs who players are, and must be kept
//! secret; `hub.db` holds the accounts. What players say is wrong (`/report`)
//! goes to its `reports`, or where `--reports` says.
//!
//! With `--issues https://HOST/OWNER/NAME` reports are filed as issues in that
//! repository on a Forgejo too, with a token that may write issues there, in
//! the file `--issues-token`. They have players' names, places and pictures of
//! their worlds in them: a private repository is best.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, bail};
use brickstead_common::auth::{self, Identity};
use brickstead_common::hub;

mod app;
mod db;
mod files;
mod issues;
mod limit;
mod mail;
mod reports;
mod servers;
#[cfg(test)]
mod tests;
mod waiting;

use app::{App, Settings};
use db::Db;
use files::Files;
use issues::Forge;
use mail::Mailer;

const USAGE: &str = "brickstead-hub --origin https://HOST [--listen 127.0.0.1:8080] \
    [--data DIR] [--behind-proxy] [--private-servers] [--own-server HOST:PORT] \
    [--official KEY] [--game DIR] [--cdn URL] [--reports DIR] [--issues URL --issues-token FILE] \
    [--no-registration] [--invite] [--mail-server HOST:PORT --mail-from ADDRESS]";

struct Args {
    listen: SocketAddr,
    data: PathBuf,
    /// Print an invite, and that's all.
    invite: bool,
    settings: Settings,
}

fn args() -> anyhow::Result<Args> {
    let mut listen = SocketAddr::from(([127, 0, 0, 1], 8080));
    let mut data = PathBuf::from("hub");
    let (mut origin, mut behind_proxy, mut private_servers) = (None, false, false);
    let (mut own_servers, mut official) = (Vec::new(), Vec::new());
    let (mut reports, mut cdn) = (None, None);
    let (mut issues, mut issues_token) = (None, None);
    let (mut mail_server, mut mail_from) = (None, None);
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
            "--official" => official.push(
                auth::unhex(&value()?).context("--official takes a server's key, 64 hex digits")?,
            ),
            "--game" => game = Some(PathBuf::from(value()?)),
            "--cdn" => cdn = Some(value()?.trim_end_matches('/').to_string()),
            "--reports" => reports = Some(PathBuf::from(value()?)),
            "--issues" => issues = Some(value()?),
            "--issues-token" => issues_token = Some(PathBuf::from(value()?)),
            "--mail-server" => mail_server = Some(value()?),
            "--mail-from" => mail_from = Some(value()?),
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
    let issues = match (issues, issues_token) {
        (Some(url), Some(file)) => {
            let token = std::fs::read_to_string(&file)
                .with_context(|| format!("reading {}", file.display()))?;
            Some(Forge::new(&url, &token).map_err(anyhow::Error::msg)?)
        }
        (None, None) => None,
        _ => bail!("--issues and --issues-token go together\n{USAGE}"),
    };
    let origin = hub::clean_url(&origin).map_err(anyhow::Error::msg)?;
    let mail = match (mail_server, mail_from) {
        (Some(server), Some(from)) => Some(Mailer::relay(&server, &from)?),
        // (Links that sign one in don't belong in a real one's log.)
        (None, None) => origin.starts_with("http://").then(Mailer::log),
        _ => bail!("--mail-server and --mail-from go together\n{USAGE}"),
    };
    Ok(Args {
        listen,
        data,
        invite,
        settings: Settings {
            origin,
            mail,
            behind_proxy,
            private_servers,
            own_servers,
            official,
            registration,
            reports,
            issues,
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
    let accounts = data.join("hub.db");
    if invite {
        // Making them here would leave the server without its own.
        if !accounts.exists() {
            bail!("there are no accounts in {}", data.display());
        }
        let code = Db::open(&accounts)
            .context("opening the accounts")?
            .new_invite(hub::now())?;
        println!("{}{}#invite={code}", settings.origin, app::REGISTER_PAGE);
        return Ok(());
    }
    std::fs::create_dir_all(&data).with_context(|| format!("making {}", data.display()))?;
    let identity = Identity::load_or_create(&data.join("hub-key"))
        .context("reading the key accounts are signed with")?;
    let db = Db::open(&accounts).context("opening the accounts")?;
    if settings.mail.is_none() {
        log::warn!("without --mail-server nobody can make an account, or sign in by e-mail");
    }
    log::info!("serving {} on {listen}", settings.origin);
    let app = App::new(settings, identity, db)?;
    tokio::spawn(tidy(app.clone()));
    let listener = tokio::net::TcpListener::bind(listen)
        .await
        .with_context(|| format!("listening on {listen}"))?;
    serve(listener, app, stopped(), GRACE).await?;
    Ok(())
}

/// Drop accounts that weren't activated in time, and other leftovers, now and
/// every hour.
async fn tidy(app: Arc<App>) {
    let mut every = tokio::time::interval(Duration::from_secs(60 * 60));
    loop {
        every.tick().await;
        if let Err(err) = app.db().tidy(hub::now()) {
            log::error!("clearing up accounts: {err:?}");
        }
    }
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
    let waiting = app.clone();
    let service = app::router(app).into_make_service_with_connect_info::<SocketAddr>();
    let (stop, stopping) = tokio::sync::oneshot::channel();
    let serving = axum::serve(listener, service).with_graceful_shutdown(async move {
        stopped.await;
        // (Servers that wait for news of devices signed out would hold it up.)
        waiting.db().stop_waiting();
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
