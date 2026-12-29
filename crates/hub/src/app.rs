//! The hub's requests: the website's, with a cookie, passkeys and e-mail
//! (`app/emails.rs`);
//! and those of the game and dedicated servers, signed with their keys
//! (`brickstead_common::hub`).

use std::net::{IpAddr, SocketAddr};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, DefaultBodyLimit, Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use brickstead_common::auth::{self, Certificate, Identity, Key, Player};
use brickstead_common::hub::{
    self, Account, Failure, Heartbeat, HeartbeatReply, Info, Link, LinkStart, Listed, REVOKED_WAIT,
    Report, Revoked, Signed, one_line, paths,
};
use brickstead_common::protocol::PlayerId;
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use webauthn_rs::prelude::*;

use crate::db::{self, Db};
use crate::files::Files;
use crate::issues::Forge;
use crate::limit::{Kind, Limiter};
use crate::mail::{self, Mailer};
use crate::reports::{self, Refused};
use crate::servers::Servers;
use crate::waiting::Waiting;

mod emails;

/// How long a passkey may take to be used, and a device to be let in.
const CEREMONY_TIME: Duration = Duration::from_secs(5 * 60);
const LINK_TIME: Duration = Duration::from_secs(10 * 60);
/// Most servers being checked at once.
const CHECKS: usize = 128;

/// The codes that go with signing a device in: letters and digits that
/// aren't mistaken for others, and spell nothing.
const CODE_CHARS: &[u8] = b"BCDFGHJKLMNPQRSTVWXZ23456789";

pub struct Settings {
    /// Where this is, for everyone: `https://host`.
    pub origin: String,
    /// Behind a proxy, which says in `X-Forwarded-For` who's asking.
    pub behind_proxy: bool,
    /// List servers on private networks too (for trying things out).
    pub private_servers: bool,
    /// Addresses (host:port) listed wherever they lead: servers of ours, on
    /// the same network, which others reach from outside.
    pub own_servers: Vec<String>,
    /// The keys of the servers that are marked as official.
    pub official: Vec<Key>,
    /// Anyone can make an account; otherwise only who's invited.
    pub registration: bool,
    /// What sends mail; without, nobody can make an account.
    pub mail: Option<Mailer>,
    /// Where what players say is wrong is kept.
    pub reports: std::path::PathBuf,
    /// And filed as issues, if it is.
    pub issues: Option<Forge>,
    /// How long a request may take; one with a picture six times that.
    pub patience: Duration,
    /// The game, if it's served here too.
    pub game: Option<Files>,
}

/// Where the accounts' page is, and the one to make an account. Only
/// browsers ask for these, `/api/register` and `/api/login/`, so that a proxy
/// can keep bots from them: games and servers don't go there.
pub const ACCOUNT_PAGE: &str = "/account";
pub const REGISTER_PAGE: &str = "/register";

/// A passkey about to be used.
enum Ceremony {
    Login {
        user: PlayerId,
        state: PasskeyAuthentication,
    },
    Add {
        user: PlayerId,
        state: PasskeyRegistration,
    },
    /// To delete the account: being signed in isn't enough for that.
    Delete {
        user: PlayerId,
        state: PasskeyAuthentication,
    },
    /// To show that a session is still its owner's.
    Prove {
        user: PlayerId,
        state: PasskeyAuthentication,
    },
    /// To change its address.
    Email {
        user: PlayerId,
        email: String,
        state: PasskeyAuthentication,
    },
}

impl Ceremony {
    /// Whether it's to do with the account of `who`.
    fn is_of(&self, who: &PlayerId) -> bool {
        match self {
            Self::Login { user, .. }
            | Self::Add { user, .. }
            | Self::Delete { user, .. }
            | Self::Prove { user, .. }
            | Self::Email { user, .. } => user == who,
        }
    }
}

/// A device that wants to be signed in.
struct Wanted {
    key: Key,
    label: String,
}

pub struct App {
    settings: Settings,
    /// To tell when there's a report to file, if they are.
    to_file: Option<Sender<()>>,
    identity: Identity,
    webauthn: Webauthn,
    db: Mutex<Db>,
    ceremonies: Mutex<Waiting<Ceremony>>,
    links: Mutex<Waiting<Wanted>>,
    servers: Mutex<Servers>,
    limiter: Mutex<Limiter>,
    checks: Semaphore,
}

type Shared = State<Arc<App>>;

/// Something went wrong, and what to say about it.
#[derive(Debug)]
pub struct Oops(StatusCode, String);

type Answer<T> = Result<Json<T>, Oops>;

impl IntoResponse for Oops {
    fn into_response(self) -> Response {
        (self.0, Json(Failure { error: self.1 })).into_response()
    }
}

fn bad(why: impl Into<String>) -> Oops {
    Oops(StatusCode::BAD_REQUEST, why.into())
}

impl From<db::Error> for Oops {
    fn from(err: db::Error) -> Self {
        match err {
            db::Error::Refused(why) => Self(StatusCode::CONFLICT, why.into()),
            db::Error::Broken(err) => {
                log::error!("database: {err:#}");
                Self(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "something broke here: try again later".into(),
                )
            }
        }
    }
}

impl From<WebauthnError> for Oops {
    fn from(err: WebauthnError) -> Self {
        log::info!("passkey refused: {err}");
        bad("that passkey didn't work")
    }
}

const NOT_SIGNED_IN: &str = "you aren't signed in";
/// (The page asks for a passkey itself, or has a link sent.)
const NOT_FRESH: &str = "sign in again first: it's been a while";

impl App {
    pub fn new(mut settings: Settings, identity: Identity, db: Db) -> anyhow::Result<Arc<Self>> {
        let origin = Url::parse(&settings.origin)?;
        let host = origin
            .host_str()
            .ok_or_else(|| anyhow::anyhow!("the origin has no host"))?;
        let webauthn = WebauthnBuilder::new(host, &origin)?
            .rp_name(brickstead_common::GAME_NAME)
            .build()?;
        let to_file = (settings.issues.take())
            .map(|forge| forge.start(settings.reports.clone()))
            .transpose()?;
        let servers = Servers::new(settings.official.clone());
        Ok(Arc::new(Self {
            settings,
            to_file,
            identity,
            webauthn,
            db: Mutex::new(db),
            ceremonies: Mutex::new(Waiting::new(CEREMONY_TIME)),
            links: Mutex::new(Waiting::new(LINK_TIME)),
            servers: Mutex::new(servers),
            limiter: Mutex::default(),
            checks: Semaphore::new(CHECKS),
        }))
    }

    pub fn db(&self) -> MutexGuard<'_, Db> {
        self.db.lock().expect("not poisoned")
    }

    fn cookie_name(&self) -> &'static str {
        // The prefix has browsers refuse one set by anyone but this very
        // host.
        if self.secure() {
            "__Host-session"
        } else {
            "session"
        }
    }

    fn secure(&self) -> bool {
        self.settings.origin.starts_with("https://")
    }

    fn cookie(&self, token: &str, secs: u64) -> String {
        let (name, secure) = (
            self.cookie_name(),
            if self.secure() { "; Secure" } else { "" },
        );
        format!("{name}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={secs}{secure}")
    }

    fn token<'a>(&self, headers: &'a HeaderMap) -> Option<&'a str> {
        headers
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(';'))
            .find_map(|c| c.trim().strip_prefix(self.cookie_name())?.strip_prefix('='))
    }

    /// Who's signed in on the website.
    fn user(&self, headers: &HeaderMap) -> Result<db::User, Oops> {
        self.token(headers)
            .map(|t| self.db().session(t, hub::now()))
            .transpose()?
            .flatten()
            .ok_or(Oops(StatusCode::UNAUTHORIZED, NOT_SIGNED_IN.into()))
    }

    /// The same, if their account can be played with.
    fn player(&self, headers: &HeaderMap) -> Result<db::User, Oops> {
        let user = self.user(headers)?;
        user.playable()?;
        Ok(user)
    }

    /// Sign `user` in: the answer that does.
    fn sign_in(&self, user: &PlayerId) -> Result<Response, Oops> {
        let token = self.db().new_session(user, hub::now())?;
        let cookie = self.cookie(&token, db::SESSION_SECS);
        Ok(([(header::SET_COOKIE, cookie)], Json(())).into_response())
    }

    fn start(&self, ceremony: Ceremony) -> String {
        let id = auth::hex(&auth::random::<16>());
        let mut all = self.ceremonies.lock().expect("not poisoned");
        all.put(id.clone(), ceremony, Instant::now());
        id
    }

    fn finish(&self, id: &str) -> Result<Ceremony, Oops> {
        let mut all = self.ceremonies.lock().expect("not poisoned");
        all.take(id).ok_or(bad("that took too long: try again"))
    }

    /// Ask for one of `user`'s passkeys.
    fn ask_passkey(
        &self,
        user: &PlayerId,
    ) -> Result<(RequestChallengeResponse, PasskeyAuthentication), Oops> {
        let passkeys = self.db().passkeys(user)?;
        if passkeys.is_empty() {
            return Err(bad(
                "that account has no passkey: use its e-mail address instead",
            ));
        }
        Ok(self.webauthn.start_passkey_authentication(&passkeys)?)
    }

    /// What to do once an account is deleted: whatever else was under way
    /// finds none.
    fn deleted(&self, who: &PlayerId) {
        let mut all = self.ceremonies.lock().expect("not poisoned");
        all.forget(|c| c.is_of(who));
        log::info!("an account was deleted ({})", auth::uuid(who));
    }

    /// Check that one of `user`'s passkeys was used, as `state` asked, and
    /// note it.
    fn passkey_used(
        &self,
        user: &PlayerId,
        credential: &PublicKeyCredential,
        state: &PasskeyAuthentication,
    ) -> Result<(), Oops> {
        let result = (self.webauthn).finish_passkey_authentication(credential, state)?;
        let db = self.db();
        // As it is now: it may have been removed meanwhile.
        let mut passkey = db
            .passkeys(user)?
            .into_iter()
            .find(|k| k.cred_id() == result.cred_id())
            .ok_or(bad("that passkey is no longer yours"))?;
        passkey.update_credential(&result);
        db.passkey_used(&passkey, hub::now())?;
        Ok(())
    }

    fn open<T: serde::de::DeserializeOwned>(&self, s: &Signed, path: &str) -> Result<T, Oops> {
        s.open(&self.settings.origin, path).map_err(bad)
    }
}

/// Who's asking: a proxy's word for it, if we're behind one.
fn asker(app: &App, headers: &HeaderMap, peer: SocketAddr) -> IpAddr {
    let said = || {
        // The last is the proxy's own; what's before it is anyone's claim.
        let last = headers.get_all("x-forwarded-for").iter().next_back()?;
        last.to_str().ok()?.rsplit(',').next()?.trim().parse().ok()
    };
    app.settings
        .behind_proxy
        .then(said)
        .flatten()
        .unwrap_or(peer.ip())
        .to_canonical()
}

/// The address asking, for those that need it.
#[derive(Clone, Copy)]
struct Asker(IpAddr);

/// Requests a game in a browser makes from its own site: no cookie counts
/// for these, so any site may.
fn is_open(path: &str) -> bool {
    [
        paths::INFO,
        paths::LINK,
        paths::ACCOUNT,
        paths::UNLINK,
        paths::SERVERS,
        paths::REPORT,
    ]
    .contains(&path)
        || path.starts_with(paths::USERS)
}

/// What goes for every request: limits, who may ask from where, and what
/// browsers may do with the answer.
async fn guard(
    State(app): Shared,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    mut request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path().to_string();
    let open = is_open(&path);
    let from = asker(&app, request.headers(), peer);
    let mut response = 'answer: {
        if request.method() == Method::OPTIONS && open {
            break 'answer StatusCode::NO_CONTENT.into_response();
        }
        if path.starts_with("/api/") {
            let kind = match path.as_str() {
                "/api/register" => Kind::Register,
                "/api/login/mail"
                | "/api/me/email"
                | "/api/me/email/passkey/start"
                | "/api/me/email/resend"
                | "/api/me/delete/mail" => Kind::Mail,
                "/api/login/start" | paths::LINK => Kind::SignIn,
                paths::REPORT | paths::SITE_REPORT => Kind::Report,
                _ => Kind::Other,
            };
            let now = Instant::now();
            let ok = app
                .limiter
                .lock()
                .expect("not poisoned")
                .allow(from, kind, now);
            if !ok {
                break 'answer Oops(
                    StatusCode::TOO_MANY_REQUESTS,
                    "that's a lot of requests: wait a little".into(),
                )
                .into_response();
            }
            // Nobody else's website does anything as whoever's signed in
            // here. (The cookie isn't sent along from there either.)
            let ours = request
                .headers()
                .get(header::ORIGIN)
                .is_some_and(|o| o == app.settings.origin.as_str());
            if !open && request.method() != Method::GET && !ours {
                break 'answer Oops(StatusCode::FORBIDDEN, "only from this site".into())
                    .into_response();
            }
        }
        request.extensions_mut().insert(Asker(from));
        // Nobody holds a connection by sending what they send ever so slowly.
        let patience = match path.as_str() {
            paths::REPORT | paths::SITE_REPORT => app.settings.patience * 6,
            _ => app.settings.patience,
        };
        tokio::time::timeout(patience, next.run(request))
            .await
            .unwrap_or_else(|_| {
                Oops(StatusCode::REQUEST_TIMEOUT, "that took too long".into()).into_response()
            })
    };
    let headers = response.headers_mut();
    // The game's files have some of their own.
    let mut set = |name, value| {
        headers
            .entry(name)
            .or_insert(HeaderValue::from_static(value));
    };
    if open {
        set(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*");
        set(header::ACCESS_CONTROL_ALLOW_HEADERS, "content-type");
        set(header::ACCESS_CONTROL_ALLOW_METHODS, "GET, POST");
        set(header::ACCESS_CONTROL_MAX_AGE, "3600");
    }
    set(
        header::CONTENT_SECURITY_POLICY,
        "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; connect-src 'self'; \
         base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
    );
    set(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    set(header::REFERRER_POLICY, "no-referrer");
    set(header::CACHE_CONTROL, "no-store");
    response
}

pub fn router(app: Arc<App>) -> Router {
    let page = |kind: &'static str, text: &'static str| {
        get(move || async move { ([(header::CONTENT_TYPE, kind)], text) })
    };
    let script = |text| page("text/javascript; charset=utf-8", text);
    // (Base64 is a third longer, and the text's quoted twice.)
    let pictures = DefaultBodyLimit::max(hub::REPORT_SHOT * 4 / 3 + 8 * hub::REPORT_TEXT);
    Router::new()
        .route(
            ACCOUNT_PAGE,
            page(
                "text/html; charset=utf-8",
                include_str!("../web/index.html"),
            ),
        )
        .route(
            REGISTER_PAGE,
            page(
                "text/html; charset=utf-8",
                include_str!("../web/register.html"),
            ),
        )
        .route("/app.js", script(include_str!("../web/app.js")))
        .route("/register.js", script(include_str!("../web/register.js")))
        .route("/shared.js", script(include_str!("../web/shared.js")))
        .route(
            "/style.css",
            page("text/css; charset=utf-8", include_str!("../web/style.css")),
        )
        .fallback(get(file))
        .route("/api/registration", get(registration))
        .route("/api/register", post(register))
        .route("/api/login/mail", post(emails::login_mail))
        .route("/api/mail/show", post(emails::link_shown))
        .route("/api/mail/use", post(emails::link_used))
        .route("/api/login/start", post(login_start))
        .route("/api/login/finish", post(login_finish))
        .route(paths::LOGOUT, post(logout))
        .route("/api/me", get(me))
        .route("/api/me/rename", post(rename))
        .route("/api/me/email", post(emails::change))
        .route("/api/me/email/passkey/start", post(emails::change_start))
        .route("/api/me/email/passkey/finish", post(emails::change_finish))
        .route("/api/me/email/resend", post(emails::resend))
        .route("/api/me/email/keep", post(emails::keep))
        .route("/api/me/delete/mail", post(emails::delete_mail))
        .route("/api/me/delete/start", post(delete_start))
        .route("/api/me/delete/finish", post(delete_finish))
        .route("/api/me/sessions/end", post(sessions_end))
        .route("/api/me/prove/start", post(prove_start))
        .route("/api/me/prove/finish", post(prove_finish))
        .route("/api/me/passkey/start", post(passkey_start))
        .route("/api/me/passkey/finish", post(passkey_finish))
        .route("/api/me/passkey/remove", post(passkey_remove))
        .route("/api/me/device/remove", post(device_remove))
        .route("/api/me/link/{code}", get(link_show))
        .route("/api/me/link/{code}/approve", post(link_approve))
        .route(paths::SITE_ACCOUNT, post(site_account))
        .route(paths::SITE_REPORT, post(site_report).layer(pictures))
        .route(paths::REPORT, post(report).layer(pictures))
        .route(paths::INFO, get(info))
        .route(paths::LINK, post(link_start))
        .route(paths::ACCOUNT, post(account))
        .route(paths::UNLINK, post(unlink))
        .route(&format!("{}{{after}}", paths::REVOKED), get(revoked))
        .route(paths::SERVERS, get(servers).post(heartbeat))
        .route(&format!("{}{{name}}", paths::USERS), get(user))
        .layer(DefaultBodyLimit::max(64 << 10))
        .layer(middleware::from_fn_with_state(app.clone(), guard))
        .with_state(app)
}

// The website.

#[derive(Deserialize)]
struct Named {
    name: String,
}

/// A passkey is to be made or used: `options` for the browser.
#[derive(Serialize)]
struct Started<T> {
    ceremony: String,
    options: T,
}

#[derive(Deserialize)]
struct Finished<T> {
    ceremony: String,
    credential: T,
}

const BAD_NAME: &str = "names are 3 to 16 letters, digits or underscores";

/// Whether accounts can be made without an invite.
#[derive(Serialize)]
struct Registration {
    open: bool,
}

async fn registration(State(app): Shared) -> Json<Registration> {
    Json(Registration {
        open: app.settings.registration,
    })
}

/// The game, or, without it, the way to the accounts.
async fn file(State(app): Shared, uri: Uri, headers: HeaderMap) -> Response {
    match &app.settings.game {
        Some(files) => files.get(uri.path(), &headers),
        None if uri.path() == "/" => Redirect::temporary(ACCOUNT_PAGE).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[derive(Deserialize)]
struct Newcomer {
    email: String,
    invite: Option<String>,
}

/// Make an account, and sign in to it: it can be looked after at once, but
/// not played with until it's activated and has a name.
async fn register(State(app): Shared, Json(newcomer): Json<Newcomer>) -> Result<Response, Oops> {
    let Newcomer { email, invite } = newcomer;
    if !mail::valid(&email) {
        return Err(bad(emails::BAD_EMAIL));
    }
    app.can_register()?;
    let invite = if app.settings.registration {
        None
    } else {
        Some(invite.ok_or(Oops(
            StatusCode::FORBIDDEN,
            "new accounts need an invite for now".into(),
        ))?)
    };
    let id = auth::new_account_id();
    (app.db()).register(&id, &email, invite.as_deref(), hub::now())?;
    log::info!("a new account ({})", auth::uuid(&id));
    app.send_pending(&id)?;
    app.sign_in(&id)
}

async fn login_start(
    State(app): Shared,
    Json(Named { name }): Json<Named>,
) -> Answer<Started<RequestChallengeResponse>> {
    let user = app.db().user_named(&name)?.ok_or_else(|| {
        Oops(
            StatusCode::NOT_FOUND,
            format!("there's no account {name:?}"),
        )
    })?;
    let (options, state) = app.ask_passkey(&user.id)?;
    let ceremony = app.start(Ceremony::Login {
        user: user.id,
        state,
    });
    Ok(Json(Started { ceremony, options }))
}

async fn login_finish(
    State(app): Shared,
    Json(done): Json<Finished<PublicKeyCredential>>,
) -> Result<Response, Oops> {
    let Ceremony::Login { user, state } = app.finish(&done.ceremony)? else {
        return Err(bad("that isn't what was started"));
    };
    app.passkey_used(&user, &done.credential, &state)?;
    app.sign_in(&user)
}

async fn logout(State(app): Shared, headers: HeaderMap) -> Result<Response, Oops> {
    if let Some(token) = app.token(&headers) {
        app.db().end_session(token, hub::now())?;
    }
    Ok(([(header::SET_COOKIE, app.cookie("", 0))], Json(())).into_response())
}

#[derive(Serialize)]
struct Me {
    id: String,
    /// Empty until it's chosen.
    name: String,
    /// When the name can be changed again.
    rename_from: u64,
    email: Option<String>,
    /// Whether an address was confirmed: it can get a name, and be played with
    /// once it has.
    activated: bool,
    /// An address that's to be confirmed.
    pending: Option<emails::Pending>,
    passkeys: Vec<Item>,
    devices: Vec<Item>,
    /// How many other browsers are signed in.
    elsewhere: usize,
    /// Whether a passkey can be added without another proof of who it is.
    fresh: bool,
}

/// A passkey or device, as listed.
#[derive(Serialize)]
struct Item {
    id: String,
    label: String,
    created: u64,
    used: u64,
}

async fn me(State(app): Shared, headers: HeaderMap) -> Answer<Me> {
    let user = app.user(&headers)?;
    let pending = app.pending(&user.id)?;
    let db = app.db();
    let passkeys = db.list_passkeys(&user.id)?;
    let devices = db.devices(&user.id)?;
    let (token, now) = (app.token(&headers).unwrap_or_default(), hub::now());
    Ok(Json(Me {
        elsewhere: db.other_sessions(&user.id, token, now)?,
        fresh: !user.activated || db.is_fresh(token, now)?,
        id: auth::uuid(&user.id),
        name: user.name,
        rename_from: match user.renamed {
            0 => 0,
            at => at + db::RENAME_SECS,
        },
        email: user.email,
        activated: user.activated,
        pending,
        passkeys: passkeys
            .into_iter()
            .map(|k| Item {
                id: auth::hex(&k.id),
                label: "Passkey".into(),
                created: k.created,
                used: k.used,
            })
            .collect(),
        devices: devices
            .into_iter()
            .map(|d| Item {
                id: auth::hex(&d.key),
                label: d.label,
                created: d.created,
                used: d.used,
            })
            .collect(),
    }))
}

async fn rename(
    State(app): Shared,
    headers: HeaderMap,
    Json(Named { name }): Json<Named>,
) -> Answer<()> {
    let user = app.user(&headers)?;
    if !auth::valid_name(&name) {
        return Err(bad(BAD_NAME));
    }
    app.db().rename(&user, &name, hub::now())?;
    log::info!("{:?} is now {name} ({})", user.name, auth::uuid(&user.id));
    Ok(Json(()))
}

async fn delete_start(
    State(app): Shared,
    headers: HeaderMap,
) -> Answer<Started<RequestChallengeResponse>> {
    let user = app.user(&headers)?;
    let (options, state) = app.ask_passkey(&user.id)?;
    let ceremony = app.start(Ceremony::Delete {
        user: user.id,
        state,
    });
    Ok(Json(Started { ceremony, options }))
}

async fn delete_finish(
    State(app): Shared,
    headers: HeaderMap,
    Json(done): Json<Finished<PublicKeyCredential>>,
) -> Result<Response, Oops> {
    let who = app.user(&headers)?;
    let state = match app.finish(&done.ceremony)? {
        Ceremony::Delete { user, state } if user == who.id => state,
        _ => return Err(bad("that isn't what was started")),
    };
    app.passkey_used(&who.id, &done.credential, &state)?;
    app.db().delete_user(&who.id, hub::now())?;
    app.deleted(&who.id);
    Ok(([(header::SET_COOKIE, app.cookie("", 0))], Json(())).into_response())
}

/// Sign out of the website everywhere but here.
async fn sessions_end(State(app): Shared, headers: HeaderMap) -> Answer<()> {
    let user = app.user(&headers)?;
    let token = app.token(&headers).unwrap_or_default();
    app.db().end_other_sessions(&user.id, token, hub::now())?;
    Ok(Json(()))
}

/// Show with a passkey that this session is still its owner's.
async fn prove_start(
    State(app): Shared,
    headers: HeaderMap,
) -> Answer<Started<RequestChallengeResponse>> {
    let user = app.user(&headers)?;
    let (options, state) = app.ask_passkey(&user.id)?;
    let ceremony = app.start(Ceremony::Prove {
        user: user.id,
        state,
    });
    Ok(Json(Started { ceremony, options }))
}

async fn prove_finish(
    State(app): Shared,
    headers: HeaderMap,
    Json(done): Json<Finished<PublicKeyCredential>>,
) -> Answer<()> {
    let who = app.user(&headers)?;
    let state = match app.finish(&done.ceremony)? {
        Ceremony::Prove { user, state } if user == who.id => state,
        _ => return Err(bad("that isn't what was started")),
    };
    app.passkey_used(&who.id, &done.credential, &state)?;
    let token = app.token(&headers).unwrap_or_default();
    app.db().proven(token, hub::now())?;
    Ok(Json(()))
}

/// Being signed in isn't enough to add a passkey, which lets one in for good
/// and can change the address: it takes having signed in just now, or a
/// passkey there is. (An account that isn't activated has nothing to take.)
async fn passkey_start(
    State(app): Shared,
    headers: HeaderMap,
) -> Answer<Started<CreationChallengeResponse>> {
    let user = app.user(&headers)?;
    let token = app.token(&headers).unwrap_or_default();
    if user.activated && !app.db().is_fresh(token, hub::now())? {
        return Err(Oops(StatusCode::FORBIDDEN, NOT_FRESH.into()));
    }
    let have = app
        .db()
        .passkeys(&user.id)?
        .iter()
        .map(|k| k.cred_id().clone())
        .collect();
    // What the device lists it as.
    let label = match (user.name.as_str(), app.db().pending_email(&user.id)?) {
        ("", Some(pending)) => pending.email,
        ("", None) => user.email.clone().unwrap_or_default(),
        (name, _) => name.into(),
    };
    let (options, state) = app.webauthn.start_passkey_registration(
        Uuid::from_bytes(user.id),
        &label,
        &label,
        Some(have),
    )?;
    let ceremony = app.start(Ceremony::Add {
        user: user.id,
        state,
    });
    Ok(Json(Started { ceremony, options }))
}

async fn passkey_finish(
    State(app): Shared,
    headers: HeaderMap,
    Json(done): Json<Finished<RegisterPublicKeyCredential>>,
) -> Answer<()> {
    let who = app.user(&headers)?;
    match app.finish(&done.ceremony)? {
        Ceremony::Add { user, state } if user == who.id => {
            let passkey = app
                .webauthn
                .finish_passkey_registration(&done.credential, &state)?;
            app.db().add_passkey(&user, &passkey, hub::now())?;
            app.tell(who.email.as_deref(), &who, "A passkey was added to");
            Ok(Json(()))
        }
        _ => Err(bad("that isn't what was started")),
    }
}

/// A passkey or device, by its id as listed.
#[derive(Deserialize)]
struct Which {
    id: String,
}

async fn passkey_remove(
    State(app): Shared,
    headers: HeaderMap,
    Json(Which { id }): Json<Which>,
) -> Answer<()> {
    let user = app.user(&headers)?;
    let mut db = app.db();
    let found = db
        .list_passkeys(&user.id)?
        .into_iter()
        .find(|k| auth::hex(&k.id) == id)
        .ok_or(bad("there's no such passkey"))?;
    db.remove_passkey(&user.id, &found.id, hub::now())?;
    Ok(Json(()))
}

async fn device_remove(
    State(app): Shared,
    headers: HeaderMap,
    Json(Which { id }): Json<Which>,
) -> Answer<()> {
    let user = app.user(&headers)?;
    let key = auth::unhex(&id).ok_or(bad("there's no such device"))?;
    app.db().remove_device(&key, Some(&user.id), hub::now())?;
    Ok(Json(()))
}

/// A device that wants in, as shown to who's to decide.
#[derive(Serialize)]
struct Shown {
    code: String,
    device: String,
}

const NO_LINK: &str = "that code has run out: start again in the game";

async fn link_show(
    State(app): Shared,
    headers: HeaderMap,
    Path(code): Path<String>,
) -> Answer<Shown> {
    app.player(&headers)?;
    let links = app.links.lock().expect("not poisoned");
    let wanted = links.get(&code).ok_or(bad(NO_LINK))?;
    Ok(Json(Shown {
        code,
        device: wanted.label.clone(),
    }))
}

async fn link_approve(
    State(app): Shared,
    headers: HeaderMap,
    Path(code): Path<String>,
) -> Answer<()> {
    let user = app.player(&headers)?;
    // Held throughout, so that one yes is all it takes; and it's only used up
    // once that worked: with too many devices, one can be signed out first.
    let mut links = app.links.lock().expect("not poisoned");
    let wanted = links.get(&code).ok_or(bad(NO_LINK))?;
    app.db()
        .add_device(&user.id, &wanted.key, &wanted.label, hub::now())?;
    let wanted = links.take(&code).ok_or(bad(NO_LINK))?;
    log::info!("{} signed in {:?}", user.name, wanted.label);
    Ok(Json(()))
}

// The game and dedicated servers.

async fn info(State(app): Shared) -> Json<Info> {
    Json(Info {
        key: app.identity.public(),
    })
}

async fn link_start(State(app): Shared, Json(signed): Json<Signed>) -> Answer<Link> {
    let start: LinkStart = app.open(&signed, paths::LINK)?;
    let label = match one_line(&start.device, 40) {
        l if l.is_empty() => "a device".into(),
        l => l,
    };
    // Fairly drawn: bytes past the last whole round are left out.
    let round = 256 - 256 % CODE_CHARS.len();
    let mut chars = std::iter::repeat_with(auth::random::<1>)
        .map(|b| b[0] as usize)
        .filter(|&b| b < round)
        .map(|b| CODE_CHARS[b % CODE_CHARS.len()] as char);
    let mut four = || chars.by_ref().take(4).collect::<String>();
    let code = format!("{}-{}", four(), four());
    let mut links = app.links.lock().expect("not poisoned");
    links.forget(|w| w.key == signed.key);
    links.put(
        code.clone(),
        Wanted {
            key: signed.key,
            label,
        },
        Instant::now(),
    );
    Ok(Json(Link {
        url: format!("{}{ACCOUNT_PAGE}#link={code}", app.settings.origin),
        code,
        expires_in: LINK_TIME.as_secs(),
    }))
}

async fn account(State(app): Shared, Json(signed): Json<Signed>) -> Answer<Option<Account>> {
    let () = app.open(&signed, paths::ACCOUNT)?;
    let (db, now) = (app.db(), hub::now());
    let Some(user) = db.device_user(&signed.key, now)? else {
        return Ok(Json(None));
    };
    let expires = db.runs_out(&signed.key, now)?;
    Ok(Json(Some(vouch(&app, &user, signed.key, expires))))
}

/// The game on this very site goes by who's signed in here: there's no
/// device to let in, nor to sign out.
async fn site_account(
    State(app): Shared,
    headers: HeaderMap,
    Json(signed): Json<Signed>,
) -> Answer<Option<Account>> {
    let () = app.open(&signed, paths::SITE_ACCOUNT)?;
    match app.user(&headers) {
        // To the game that's as good as not signed in.
        Ok(user) if user.playable().is_err() => Ok(Json(None)),
        Ok(user) => {
            let token = app.token(&headers).unwrap_or_default();
            let expires = app.db().plays_in(token, &signed.key, hub::now())?;
            Ok(Json(Some(vouch(&app, &user, signed.key, expires))))
        }
        Err(Oops(StatusCode::UNAUTHORIZED, _)) => Ok(Json(None)),
        Err(oops) => Err(oops),
    }
}

/// Devices signed out after the `after`th. If there are none, the answer waits
/// for one a while, so servers hear of it at once without asking all the time.
async fn revoked(State(app): Shared, Path(after): Path<u64>) -> Answer<Revoked> {
    // (Heard from here on: none slips by between looking and waiting.)
    let mut news = app.db().signed_out();
    let now = app.db().revoked(after, hub::now())?;
    if now.upto != after || !now.devices.is_empty() {
        return Ok(Json(now));
    }
    let wait = Duration::from_secs(REVOKED_WAIT).min(app.settings.patience / 2);
    let _ = tokio::time::timeout(wait, news.changed()).await;
    Ok(Json(app.db().revoked(after, hub::now())?))
}

/// Our word that whoever has the key `device` is `user`, until `expires`.
fn vouch(app: &App, user: &db::User, device: Key, expires: u64) -> Account {
    let certificate = Certificate {
        player: Player {
            id: user.id,
            name: user.name.clone(),
        },
        device,
        expires,
    };
    Account {
        user: public(user),
        certificate: auth::hex(&certificate.issue(&app.identity)),
        expires: certificate.expires,
    }
}

async fn report(State(app): Shared, Json(signed): Json<Signed>) -> Answer<()> {
    let report = app.open(&signed, paths::REPORT)?;
    let user = app.db().device_user(&signed.key, hub::now())?;
    keep_report(app, user, report).await
}

/// From the game on this very site: as with [`site_account`].
async fn site_report(
    State(app): Shared,
    headers: HeaderMap,
    Json(signed): Json<Signed>,
) -> Answer<()> {
    let report = app.open(&signed, paths::SITE_REPORT)?;
    let user = app.player(&headers)?;
    keep_report(app, Some(user), report).await
}

async fn keep_report(app: Arc<App>, user: Option<db::User>, report: Report) -> Answer<()> {
    let user = user.ok_or(Oops(StatusCode::UNAUTHORIZED, NOT_SIGNED_IN.into()))?;
    let kept = tokio::task::spawn_blocking(move || {
        let file = app.to_file.is_some();
        let kept = reports::keep(&app.settings.reports, &user, &report, hub::now(), file);
        if let (Ok(_), Some(tell)) = (&kept, &app.to_file)
            && tell.send(()).is_err()
        {
            log::error!("nothing files reports any longer: they're filed after a restart");
        }
        kept
    });
    let broken = |why: String| {
        log::error!("keeping a report: {why}");
        Oops(
            StatusCode::INTERNAL_SERVER_ERROR,
            "it couldn't be kept: try again later".into(),
        )
    };
    match kept.await.map_err(|err| broken(err.to_string()))? {
        Ok(dir) => {
            log::info!("a report: {}", dir.display());
            Ok(Json(()))
        }
        Err(Refused::Bad(why)) => Err(bad(why)),
        Err(Refused::Full) => {
            log::warn!("there's no room for more reports: clear some up");
            Err(Oops(
                StatusCode::SERVICE_UNAVAILABLE,
                "there are too many reports to look at just now".into(),
            ))
        }
        Err(Refused::Io(err)) => Err(broken(err.to_string())),
    }
}

async fn unlink(State(app): Shared, Json(signed): Json<Signed>) -> Answer<()> {
    let () = app.open(&signed, paths::UNLINK)?;
    app.db().remove_device(&signed.key, None, hub::now())?;
    Ok(Json(()))
}

fn public(user: &db::User) -> hub::User {
    hub::User {
        id: auth::uuid(&user.id),
        name: user.name.clone(),
    }
}

async fn user(State(app): Shared, Path(name): Path<String>) -> Answer<Option<hub::User>> {
    let user = app.db().user_named(&name)?;
    // (One that isn't activated may be gone in a week, and its name another's.)
    Ok(Json(
        user.filter(|u| u.playable().is_ok()).as_ref().map(public),
    ))
}

async fn servers(State(app): Shared) -> Json<Vec<Listed>> {
    let mut servers = app.servers.lock().expect("not poisoned");
    Json(servers.list(Instant::now()))
}

async fn heartbeat(
    State(app): Shared,
    axum::Extension(Asker(from)): axum::Extension<Asker>,
    Json(signed): Json<Signed>,
) -> Answer<HeartbeatReply> {
    let beat: Heartbeat = app.open(&signed, paths::SERVERS)?;
    let (listing, check) = app
        .servers
        .lock()
        .expect("not poisoned")
        .beat(signed.key, from, signed.time, beat, Instant::now())
        .map_err(bad)?;
    if let Some(check) = check {
        let app = app.clone();
        tokio::spawn(async move {
            let Ok(_turn) = app.checks.acquire().await else {
                return;
            };
            let private = app.settings.private_servers
                || app
                    .settings
                    .own_servers
                    .iter()
                    .any(|s| s == check.address());
            // (A task of its own, as it counts as going on until it's noted,
            // whatever happens to it.)
            let address = check.address().to_string();
            let run = {
                let check = check.clone();
                async move { check.run(private).await }
            };
            let result = (tokio::spawn(run).await).unwrap_or_else(|_| Err("no answer".into()));
            match &result {
                Ok(()) => log::info!("reached {address}"),
                Err(why) => log::info!("couldn't reach {address}: {why}"),
            }
            app.servers
                .lock()
                .expect("not poisoned")
                .checked(&check, result);
        });
    }
    Ok(Json(HeartbeatReply {
        listing,
        key: app.identity.public(),
    }))
}
