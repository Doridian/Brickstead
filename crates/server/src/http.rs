//! Talking to the hub (§7.5), and for it, blocking: for threads of their
//! own.

use std::sync::OnceLock;
use std::time::Duration;

use brickstead_common::hub::{Failure, Info, REVOKED_WAIT, Revoked, User, paths};
use serde::Serialize;
use serde::de::DeserializeOwned;
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};

/// What to ask with. It gives up after 15 seconds, and has answers of any
/// status be answers.
pub fn agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        // The system's certificate authorities, so one's own work too.
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(15)))
            .http_status_as_error(false)
            // Its word is taken for who players are: only from itself.
            .max_redirects(0)
            .tls_config(tls)
            .build()
            .into()
    })
}

/// More than this (bytes) to send is a lot.
const BIG: usize = 100 << 10;

/// Largest answer read, in bytes.
const MAX_ANSWER: u64 = 4 << 20;

fn answer<T: DeserializeOwned>(
    result: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<Result<T, String>, String> {
    let mut response = result.map_err(|e| format!("can't reach the hub: {e}"))?;
    let status = response.status();
    let text = response
        .body_mut()
        .with_config()
        .limit(MAX_ANSWER)
        .read_to_string()
        .map_err(|e| format!("can't reach the hub: {e}"))?;
    if status.is_success() {
        return serde_json::from_str(&text)
            .map(Ok)
            .map_err(|e| format!("the hub makes no sense: {e}"));
    }
    match serde_json::from_str::<Failure>(&text) {
        Ok(f) => Ok(Err(f.error)),
        Err(_) => Err(format!("the hub said {status}")),
    }
}

pub fn get<T: DeserializeOwned>(hub: &str, path: &str) -> Result<T, String> {
    answer(agent().get(format!("{hub}{path}")).call())?
}

pub fn post<T: DeserializeOwned>(
    hub: &str,
    path: &str,
    body: &impl Serialize,
) -> Result<T, String> {
    let body = serde_json::to_string(body).expect("plain data");
    // (A picture takes a while over a slow line.)
    let time = Duration::from_secs(if body.len() > BIG { 180 } else { 15 });
    answer(
        agent()
            .post(format!("{hub}{path}"))
            .config()
            .timeout_global(Some(time))
            .build()
            .header("content-type", "application/json")
            .send(body),
    )?
}

pub fn info(hub: &str) -> Result<Info, String> {
    get(hub, paths::INFO)
}

/// The devices signed out after the `after`th one: that may take a while, with
/// none to tell of.
pub fn revoked(hub: &str, after: u64) -> Result<Revoked, String> {
    let time = Duration::from_secs(REVOKED_WAIT + 15);
    answer(
        agent()
            .get(format!("{hub}{}{after}", paths::REVOKED))
            .config()
            .timeout_global(Some(time))
            .build()
            .call(),
    )?
}

/// Whose account `name` is, if anyone's.
pub fn user(hub: &str, name: &str) -> Result<Option<User>, String> {
    get(hub, &format!("{}{name}", paths::USERS))
}
