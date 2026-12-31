//! What the menus ask of others while they show (§7.7): the servers on the
//! local network and the public ones, how the ones we know are doing, and
//! signing in to an account. All of it goes on behind the menu, which looks
//! at what has arrived each time it's drawn.

use std::sync::{Arc, Mutex};

use brickstead_common::auth::{AuthError, CertHash, Key};
use brickstead_common::hub::{Account, Link, LinkStart, Listed, Report, Signed, paths};
use serde::de::DeserializeOwned;
use web_time::{Duration, Instant};

use crate::net::profile::{self, Asking};
use crate::worlds::server_url;

/// How often the public list is asked for again, servers how they are, and
/// the hub whether we've been let in.
const LIST_EVERY: Duration = Duration::from_secs(30);
#[cfg(not(target_arch = "wasm32"))]
const PROBE_EVERY: Duration = Duration::from_secs(10);
const LINK_EVERY: Duration = Duration::from_secs(3);
/// For how long the public list we have does when there's no new one.
const LIST_LASTS: Duration = Duration::from_secs(5 * 60);

/// Something asked for: when last, and the last answer.
struct Asked<T> {
    at: Option<Instant>,
    answer: Option<Result<T, String>>,
    /// When there was last one that isn't an error.
    good: Option<Instant>,
}

impl<T> Default for Asked<T> {
    fn default() -> Self {
        Self {
            at: None,
            answer: None,
            good: None,
        }
    }
}

impl<T> Asked<T> {
    /// Whether to ask again now, `every` so often; if so it's taken as
    /// done.
    fn due(&mut self, every: Duration) -> bool {
        let due = self.at.is_none_or(|t| t.elapsed() >= every);
        if due {
            self.at = Some(Instant::now());
        }
        due
    }

    /// Take an answer. An error doesn't take the place of a good one from
    /// less than `lasts` ago.
    fn hear(&mut self, answer: Result<T, String>, lasts: Duration) {
        if answer.is_ok() {
            self.good = Some(Instant::now());
        } else if self.good.is_some_and(|t| t.elapsed() < lasts) {
            return;
        }
        self.answer = Some(answer);
    }
}

type Shared<T> = Arc<Mutex<T>>;

/// How signing in is going.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum SignIn {
    #[default]
    Idle,
    Starting,
    /// Waiting for whoever plays to sign in on the website this game is on.
    OnSite,
    /// Waiting for a yes on the website.
    Waiting(Link),
    Done,
    Failed(String),
}

/// How a server is doing, as last heard.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub enum Health {
    Asking,
    Up {
        name: String,
        description: String,
        players: u16,
        max_players: u16,
        accounts: bool,
        password: bool,
        /// What kind of game it is.
        rules: String,
        /// Round trip.
        millis: u32,
    },
    Down(String),
}

/// A server found on the local network.
#[derive(Clone, Debug, PartialEq)]
pub struct Near {
    pub key: Key,
    pub name: String,
    pub address: String,
}

#[derive(Default)]
pub struct Online {
    public: Shared<Asked<Vec<Listed>>>,
    sign_in: Shared<SignIn>,
    /// Since when it has waited for a yes.
    waiting: Option<Instant>,
    /// When we last asked whether we're let in.
    asked: Option<Instant>,
    #[cfg(not(target_arch = "wasm32"))]
    lan: Option<brickstead_server::lan::Browser>,
    #[cfg(not(target_arch = "wasm32"))]
    lan_failed: bool,
    #[cfg(not(target_arch = "wasm32"))]
    probes: Probes,
}

impl Online {
    /// Look for servers on the local network, while the list shows.
    pub fn look_near(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        if self.lan.is_none() && !self.lan_failed {
            match brickstead_server::lan::Browser::new() {
                Ok(b) => self.lan = Some(b),
                Err(err) => {
                    log::warn!("can't look for servers on the local network: {err:#}");
                    self.lan_failed = true;
                }
            }
        }
    }

    /// The list no longer shows: stop looking.
    pub fn stop_looking(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.lan = None;
            self.lan_failed = false;
        }
    }

    pub fn near(&self) -> Vec<Near> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(b) = &self.lan {
            let found = b.found().into_iter();
            return found
                .map(|f| Near {
                    key: f.key,
                    name: f.name,
                    address: f.address.to_string(),
                })
                .collect();
        }
        Vec::new()
    }

    /// Ask for the public servers, every now and then.
    pub fn refresh_public(&mut self) {
        let Some(hub) = profile::with(|p| p.hub().map(str::to_string)) else {
            return;
        };
        if !self.public.lock().expect("not poisoned").due(LIST_EVERY) {
            return;
        }
        let shared = self.public.clone();
        get(hub, paths::SERVERS, move |answer| {
            let mut public = shared.lock().expect("not poisoned");
            public.hear(answer, LIST_LASTS);
        });
    }

    /// Ask for the public servers anew: from another hub, say.
    pub fn forget_public(&mut self) {
        self.public = Default::default();
    }

    /// The public servers, once there's an answer.
    pub fn public(&self) -> Option<Result<Vec<Listed>, String>> {
        self.public.lock().expect("not poisoned").answer.clone()
    }

    /// How the server at `address` (with the key `key`, if known) is
    /// doing, asking it every so often. The browser can't ask.
    pub fn health(&mut self, address: &str, key: Option<Key>) -> Option<Health> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.probes.health(address, key)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (address, key);
            None
        }
    }

    /// Forget how servers were doing, so that they're asked at once.
    pub fn forget_health(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        self.probes.all.clear();
    }

    /// Ask the hub to sign this game in.
    pub fn sign_in(&mut self) {
        let Some(hub) = profile::with(|p| p.hub().map(str::to_string)) else {
            return;
        };
        (self.asked, self.waiting) = (None, None);
        if on_site(&hub) {
            *self.sign_in.lock().expect("not poisoned") = SignIn::OnSite;
            return;
        }
        *self.sign_in.lock().expect("not poisoned") = SignIn::Starting;
        let start = LinkStart {
            device: device_name(),
        };
        let shared = self.sign_in.clone();
        post(
            hub.clone(),
            paths::LINK,
            &start,
            move |answer: Result<Link, String>| {
                let mut now = shared.lock().expect("not poisoned");
                if *now != SignIn::Starting {
                    return; // Given up on.
                }
                *now = match answer {
                    // Only its own pages are opened, whatever it says.
                    Ok(link) if !link.url.starts_with(&format!("{hub}/")) => {
                        SignIn::Failed("the hub makes no sense".into())
                    }
                    Ok(link) => SignIn::Waiting(link),
                    Err(err) => SignIn::Failed(err),
                };
            },
        );
    }

    /// How signing in goes, asking whether it's done.
    pub fn signing_in(&mut self) -> SignIn {
        let mut now = self.sign_in.lock().expect("not poisoned").clone();
        if let SignIn::Waiting(link) = &now {
            let since = self.waiting.get_or_insert_with(Instant::now);
            if has_run_out(link, since.elapsed()) {
                now = SignIn::Failed("the code has run out: start again".into());
                *self.sign_in.lock().expect("not poisoned") = now.clone();
            }
        }
        let waiting = |s: &SignIn| matches!(s, SignIn::Waiting(_) | SignIn::OnSite);
        if waiting(&now) && self.asked.is_none_or(|t| t.elapsed() >= LINK_EVERY) {
            self.asked = Some(Instant::now());
            let shared = self.sign_in.clone();
            fetch_account(move |answer| {
                let mut now = shared.lock().expect("not poisoned");
                if waiting(&now) && answer == Ok(true) {
                    *now = SignIn::Done;
                }
            });
        }
        now
    }

    pub fn stop_signing_in(&mut self) {
        // What's on its way arrives at the old one.
        self.sign_in = Default::default();
    }

    /// Sign this game out, here and at the hub.
    pub fn sign_out(&mut self) {
        let Some(hub) = profile::with(|p| {
            p.sign_out();
            p.hub().map(str::to_string)
        }) else {
            return;
        };
        #[cfg(target_arch = "wasm32")]
        if on_site(&hub) {
            // Asked again only once that's done, not to be told we're still in.
            self.asked = Some(Instant::now());
            wasm_bindgen_futures::spawn_local(async move {
                if let Err(err) = web::site_post::<()>(&hub, paths::LOGOUT, &()).await {
                    log::warn!("couldn't sign out of the website: {err}");
                }
            });
            return;
        }
        post(hub, paths::UNLINK, &(), |answer: Result<(), _>| {
            if let Err(err) = answer {
                log::warn!("couldn't sign out at the hub: {err}");
            }
        });
    }

    /// Get our account's certificate anew if it's getting old; or on the
    /// hub's own site, see who's signed in there.
    pub fn refresh_account(&mut self) {
        if account_due() && self.asked.is_none_or(|t| t.elapsed() >= LIST_EVERY) {
            self.asked = Some(Instant::now());
            fetch_account(|answer| {
                if let Err(err) = answer {
                    log::warn!("couldn't refresh the account: {err}");
                }
            });
        }
    }
}

/// Whether this game is on the website of the hub `hub`: then
/// it's signed in as the website is.
fn on_site(hub: &str) -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        let here = web_sys::window().and_then(|w| w.location().origin().ok());
        here.is_some_and(|h| h == hub)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = hub;
        false
    }
}

/// Whether to ask about our account before relying on it.
pub fn account_due() -> bool {
    profile::with(|p| p.is_stale() || p.hub().is_some_and(on_site))
}

/// Whether nobody can say yes to `link` any more, `waited` after we got it.
/// (Not to the second: the answer to a late yes takes a moment.)
fn has_run_out(link: &Link, waited: Duration) -> bool {
    waited.saturating_sub(LINK_EVERY * 2).as_secs() >= link.expires_in
}

/// What to say when `err` kept us from joining, if we couldn't get a new
/// certificate for our account before because of `renewing`.
pub fn why_not(err: &AuthError, renewing: Option<&str>) -> String {
    match renewing {
        Some(why) if matches!(err, AuthError::NeedsAccount | AuthError::Expired) => {
            format!("your sign-in has run out, and there's no new one: {why}")
        }
        _ => err.to_string(),
    }
}

/// Whether `why` we couldn't join is that we need the server's password, and
/// if so whether we had a wrong one. (By what it says, as in the browser
/// that's all that comes back from joining.)
pub fn wants_password(why: &str) -> Option<bool> {
    let is = |err: AuthError| why.contains(&err.to_string());
    match is(AuthError::NeedsPassword) {
        true => Some(false),
        false => is(AuthError::WrongPassword).then_some(true),
    }
}

/// What to call this computer on the website.
fn device_name() -> String {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let file = std::fs::read_to_string("/etc/hostname").ok();
        let name = std::env::var("COMPUTERNAME").ok().or(file);
        name.map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| std::env::consts::OS.into())
    }
    #[cfg(target_arch = "wasm32")]
    {
        "a web browser".into()
    }
}

/// A new certificate for our account, kept in the profile: whether we're
/// signed in to one.
#[cfg(not(target_arch = "wasm32"))]
pub fn fetch_account(done: impl FnOnce(Result<bool, String>) + Send + 'static) {
    std::thread::spawn(move || done(fetch_account_now()));
}

#[cfg(target_arch = "wasm32")]
fn fetch_account(done: impl FnOnce(Result<bool, String>) + 'static) {
    wasm_bindgen_futures::spawn_local(async move { done(fetch_account_now().await) });
}

fn account_request() -> Option<(Asking, &'static str, Signed)> {
    profile::with(|p| {
        let asking = p.asking()?;
        let path = if on_site(&asking.hub) {
            paths::SITE_ACCOUNT
        } else {
            paths::ACCOUNT
        };
        let signed = Signed::new(&p.identity, &asking.hub, path, &());
        Some((asking, path, signed))
    })
}

fn took_account(asked: &Asking, account: Option<Account>) -> bool {
    let there = account.is_some();
    profile::with(|p| p.set_account(asked, account)) && there
}

#[cfg(not(target_arch = "wasm32"))]
pub fn fetch_account_now() -> Result<bool, String> {
    let (asking, path, signed) = account_request().ok_or("no hub is set")?;
    let account = brickstead_server::http::post(&asking.hub, path, &signed)?;
    Ok(took_account(&asking, account))
}

#[cfg(target_arch = "wasm32")]
pub async fn fetch_account_now() -> Result<bool, String> {
    let (asking, path, signed) = account_request().ok_or("no hub is set")?;
    let hub = &asking.hub;
    let account = if path == paths::SITE_ACCOUNT {
        web::site_post(hub, path, &signed).await?
    } else {
        web::post(hub, path, &signed).await?
    };
    Ok(took_account(&asking, account))
}

#[cfg(not(target_arch = "wasm32"))]
fn get<T: DeserializeOwned + 'static>(
    hub: String,
    path: &'static str,
    done: impl FnOnce(Result<T, String>) + Send + 'static,
) {
    std::thread::spawn(move || done(brickstead_server::http::get(&hub, path)));
}

/// Post `body`, signed.
#[cfg(not(target_arch = "wasm32"))]
fn post<T: DeserializeOwned + 'static>(
    hub: String,
    path: &'static str,
    body: &impl serde::Serialize,
    done: impl FnOnce(Result<T, String>) + Send + 'static,
) {
    let signed = profile::with(|p| Signed::new(&p.identity, &hub, path, body));
    std::thread::spawn(move || done(brickstead_server::http::post(&hub, path, &signed)));
}

#[cfg(target_arch = "wasm32")]
fn get<T: DeserializeOwned + 'static>(
    hub: String,
    path: &'static str,
    done: impl FnOnce(Result<T, String>) + 'static,
) {
    wasm_bindgen_futures::spawn_local(async move { done(web::get(&hub, path).await) });
}

#[cfg(target_arch = "wasm32")]
fn post<T: DeserializeOwned + 'static>(
    hub: String,
    path: &'static str,
    body: &impl serde::Serialize,
    done: impl FnOnce(Result<T, String>) + 'static,
) {
    let signed = profile::with(|p| Signed::new(&p.identity, &hub, path, body));
    wasm_bindgen_futures::spawn_local(async move { done(web::post(&hub, path, &signed).await) });
}

/// Send `report` to the hub, as whoever's signed in.
#[cfg(not(target_arch = "wasm32"))]
pub fn send_report(report: &Report, done: impl FnOnce(Result<(), String>) + Send + 'static) {
    match profile::with(|p| p.hub().map(str::to_string)) {
        Some(hub) => post(hub, paths::REPORT, report, done),
        None => done(Err("no hub is set".into())),
    }
}

#[cfg(target_arch = "wasm32")]
pub fn send_report(report: &Report, done: impl FnOnce(Result<(), String>) + 'static) {
    let Some(hub) = profile::with(|p| p.hub().map(str::to_string)) else {
        return done(Err("no hub is set".into()));
    };
    if !on_site(&hub) {
        return post(hub, paths::REPORT, report, done);
    }
    let path = paths::SITE_REPORT;
    let signed = profile::with(|p| Signed::new(&p.identity, &hub, path, report));
    wasm_bindgen_futures::spawn_local(async move {
        done(web::site_post(&hub, path, &signed).await);
    });
}

/// The one server the public list has at `url`: the hub has made sure that it's
/// there with that key. If there are several, one has another's old address, and
/// there's no telling which.
pub fn listed_at<'a>(url: &str, public: &'a [Listed]) -> Option<&'a Listed> {
    let mut there = (public.iter()).filter(|l| server_url(&l.address).eq_ignore_ascii_case(url));
    there.next().filter(|_| there.next().is_none())
}

/// The key that the public list says the server at `url` has, for one never met:
/// else whoever's in between could be taken for it. That's asked of the hub now,
/// but not waited for for long.
#[cfg(not(target_arch = "wasm32"))]
pub fn public_key_at(url: &str) -> Option<Key> {
    let hub = profile::with(|p| p.hub().map(str::to_string))?;
    let (say, said) = std::sync::mpsc::channel();
    get(hub, paths::SERVERS, move |answer| {
        let _ = say.send(answer);
    });
    let list: Vec<Listed> = (said.recv_timeout(Duration::from_secs(5)).ok()?)
        .inspect_err(|err| log::warn!("can't ask for the public servers: {err}"))
        .ok()?;
    listed_at(url, &list).map(|l| l.key)
}

/// The public servers, now: the browser finds certificates there.
#[cfg(target_arch = "wasm32")]
pub async fn fetch_public(hub: &str) -> Result<Vec<Listed>, String> {
    web::get(hub, paths::SERVERS).await
}

#[cfg(target_arch = "wasm32")]
mod web {
    use brickstead_common::hub::Failure;
    use serde::Serialize;
    use serde::de::DeserializeOwned;
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen(inline_js = r#"
export async function http_ask(url, body, cookies) {
  const options = body === undefined ? {} : {
    method: "POST",
    headers: { "content-type": "application/json" },
    body,
  };
  const response = await fetch(url, {
    ...options,
    credentials: cookies ? "same-origin" : "omit",
    redirect: "error",
    // (A picture takes a while over a slow line.)
    signal: AbortSignal.timeout(body && body.length > 100000 ? 180000 : 15000),
  });
  return [response.ok, await response.text()];
}
"#)]
    extern "C" {
        #[wasm_bindgen(catch)]
        async fn http_ask(
            url: &str,
            body: Option<String>,
            cookies: bool,
        ) -> Result<JsValue, JsValue>;
    }

    async fn ask<T: DeserializeOwned>(
        url: String,
        body: Option<String>,
        cookies: bool,
    ) -> Result<T, String> {
        let answer = http_ask(&url, body, cookies)
            .await
            .map_err(|_| "can't reach the hub".to_string())?;
        let answer = js_sys::Array::from(&answer);
        let text = answer.get(1).as_string().unwrap_or_default();
        if answer.get(0).is_truthy() {
            return serde_json::from_str(&text).map_err(|e| format!("the hub makes no sense: {e}"));
        }
        Err(serde_json::from_str::<Failure>(&text)
            .map_or_else(|_| "the hub is in trouble".into(), |f| f.error))
    }

    pub async fn get<T: DeserializeOwned>(hub: &str, path: &str) -> Result<T, String> {
        ask(format!("{hub}{path}"), None, false).await
    }

    pub async fn post<T: DeserializeOwned>(
        hub: &str,
        path: &str,
        body: &impl Serialize,
    ) -> Result<T, String> {
        let body = serde_json::to_string(body).expect("plain data");
        ask(format!("{hub}{path}"), Some(body), false).await
    }

    /// The same, as whoever's signed in on the website, which this game is
    /// on.
    pub async fn site_post<T: DeserializeOwned>(
        hub: &str,
        path: &str,
        body: &impl Serialize,
    ) -> Result<T, String> {
        let body = serde_json::to_string(body).expect("plain data");
        ask(format!("{hub}{path}"), Some(body), true).await
    }
}

/// Open `url` (an http one, from the hub) in the browser.
pub fn open_url(url: &str) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::process::{Command, Stdio};
        let mut command = if cfg!(target_os = "macos") {
            Command::new("open")
        } else if cfg!(target_os = "windows") {
            let mut c = Command::new("rundll32");
            c.arg("url.dll,FileProtocolHandler");
            c
        } else {
            Command::new("xdg-open")
        };
        let started = command
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match started {
            // Waited for, so it doesn't linger.
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
            }
            Err(err) => log::warn!("can't open {url}: {err}"),
        }
    }
    #[cfg(target_arch = "wasm32")]
    if let Some(w) = web_sys::window()
        && let Err(err) = w.open_with_url_and_target_and_features(url, "_blank", "noopener")
    {
        log::warn!("can't open {url}: {err:?}");
    }
}

/// Asking servers how they are.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct Probes {
    /// Started the first time.
    runtime: Option<tokio::runtime::Runtime>,
    all: std::collections::HashMap<(String, Option<Key>), Shared<Asked<Health>>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Probes {
    fn health(&mut self, address: &str, key: Option<Key>) -> Option<Health> {
        if self.runtime.is_none() {
            self.runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .thread_name("probes")
                .enable_all()
                .build()
                .ok();
        }
        let shared = self
            .all
            .entry((address.to_string(), key))
            .or_default()
            .clone();
        let mut asked = shared.lock().expect("not poisoned");
        if asked.due(PROBE_EVERY) {
            let target = brickstead_server::net::Target {
                url: server_url(address),
                key,
                cert: None,
            };
            let shared = shared.clone();
            self.runtime.as_ref()?.spawn(async move {
                let limit = Duration::from_secs(5);
                let answer = tokio::time::timeout(limit, brickstead_server::net::probe(&target));
                let health = match answer.await {
                    Ok(Ok((_, s, rtt))) => Health::Up {
                        name: s.name,
                        description: s.description,
                        players: s.players,
                        max_players: s.max_players,
                        accounts: s.accounts.is_some(),
                        password: s.password,
                        rules: s.rules,
                        millis: rtt.as_millis() as u32,
                    },
                    // That it isn't who it was matters; how it can't be
                    // reached doesn't.
                    Ok(Err(err)) => Health::Down(
                        err.downcast_ref::<brickstead_common::auth::AuthError>()
                            .map_or("not answering".into(), |e| e.to_string()),
                    ),
                    Err(_) => Health::Down("not answering".into()),
                };
                shared.lock().expect("not poisoned").answer = Some(Ok(health));
            });
        }
        match &asked.answer {
            Some(Ok(h)) => Some(h.clone()),
            _ => Some(Health::Asking),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for Probes {
    fn drop(&mut self) {
        if let Some(rt) = self.runtime.take() {
            rt.shutdown_background();
        }
    }
}

/// Where to find a server we know by `key` now, if someone says: on the
/// local network, or by the public list. It still has to prove its key.
pub fn whereabouts(
    key: &Key,
    near: &[Near],
    public: &[Listed],
) -> Option<(String, Option<CertHash>)> {
    if let Some(n) = near.iter().find(|n| n.key == *key) {
        return Some((n.address.clone(), None));
    }
    let l = public.iter().find(|l| l.key == *key)?;
    Some((l.address.clone(), Some(l.cert)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(expires_in: u64) -> Link {
        Link {
            code: "BCDF-GHJK".into(),
            url: "https://m.example/account#link=BCDF-GHJK".into(),
            expires_in,
        }
    }

    #[test]
    fn a_code_that_has_run_out_isnt_waited_for() {
        let mut online = Online::default();
        *online.sign_in.lock().unwrap() = SignIn::Waiting(link(600));
        assert_eq!(online.signing_in(), SignIn::Waiting(link(600)));
        online.waiting = Instant::now().checked_sub(Duration::from_secs(607));
        assert!(matches!(online.signing_in(), SignIn::Failed(_)));
        assert!(matches!(online.signing_in(), SignIn::Failed(_)));
        // Whatever the hub says.
        assert!(!has_run_out(&link(u64::MAX), Duration::MAX));
    }

    #[test]
    fn a_public_server_is_known_by_its_address() {
        let at = |address: &str, key: u8| Listed {
            key: [key; 32],
            address: address.into(),
            name: String::new(),
            description: String::new(),
            players: 0,
            max_players: 0,
            accounts: false,
            password: false,
            rules: String::new(),
            cert: [0; 32],
            protocol: 0,
            official: false,
        };
        let list = [
            at("a.example:4433", 1),
            at("b.example:4433", 2),
            at("b.example:4433", 3),
        ];
        let key = |typed| listed_at(&server_url(typed), &list).map(|l| l.key);
        assert_eq!(key("A.example"), Some([1; 32]));
        assert_eq!(key("a.example:1"), None);
        assert_eq!(key("b.example"), None, "which of the two?");
    }

    #[test]
    fn the_public_list_stays_when_the_hub_is_away_for_a_moment() {
        let mut public = Asked::<u8>::default();
        let away = || Err("can't reach the hub".to_string());
        public.hear(away(), LIST_LASTS);
        assert_eq!(public.answer, Some(away()));
        public.hear(Ok(1), LIST_LASTS);
        public.hear(away(), LIST_LASTS);
        assert_eq!(public.answer, Some(Ok(1)));
        public.hear(away(), Duration::ZERO);
        assert_eq!(public.answer, Some(away()));
    }

    #[test]
    fn who_is_signed_in_isnt_told_to_sign_in_when_the_hub_is_away() {
        let away = Some("can't reach the hub");
        let said = why_not(&AuthError::NeedsAccount, away);
        assert!(said.contains("can't reach the hub"), "{said}");
        assert!(!said.contains("Account menu"));
        let other = AuthError::BadServer;
        assert_eq!(why_not(&other, away), other.to_string());
        let needs = AuthError::NeedsAccount;
        assert_eq!(why_not(&needs, None), needs.to_string());
    }
}
