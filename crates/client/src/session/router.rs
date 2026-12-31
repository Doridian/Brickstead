//! Having the router let others in from the internet, by NAT-PMP or UPnP,
//! for as long as a world's open to it. On a thread of its own, as routers take seconds to
//! answer, or never do.
//!
//! The port outside isn't the game's usual one, but one drawn by lot: who runs
//! a server at home has that one passed on to it already. Many routers don't
//! say so when that was set up by hand. They say yes, and friends end up at
//! the other server.

use std::hash::{BuildHasher, RandomState};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use brickstead_server::access::is_public;
use igd_next::{AddPortError, Gateway, PortMappingProtocol::UDP, SearchOptions, search_gateway};

use super::natpmp;
use crate::ui::menu::open::Outside;

/// How long the router is to let others in, in seconds, and how often it's
/// asked again. If the game's cut short, the port shuts after this by itself.
const LEASE: u32 = 60 * 60;
const AGAIN: Duration = Duration::from_secs(20 * 60);
const SEARCH: Duration = Duration::from_secs(5);
/// Where routers with UPnP hear who looks for them.
const SSDP: u16 = 1900;
/// Ports to draw from: over those that services have, and under those that
/// systems and routers use for what goes out.
const DRAWN: std::ops::Range<u16> = 20_000..32_000;
/// How many are drawn before giving up on them.
const DRAWS: usize = 4;
/// How long leaving waits for the port to shut.
const SHUTTING: Duration = Duration::from_secs(1);

/// Keeps a port open until it's dropped.
pub(super) struct Router {
    said: Arc<Mutex<Outside>>,
    stop: Option<mpsc::Sender<()>>,
    done: mpsc::Receiver<()>,
}

impl Router {
    /// Have what comes to `port` from outside come here. `link` makes what to
    /// give to friends of the address that is.
    pub(super) fn open(
        port: u16,
        link: impl Fn(SocketAddr) -> String + Send + 'static,
    ) -> std::io::Result<Self> {
        let said = Arc::new(Mutex::new(Outside::Asking));
        let (stop, stopped) = mpsc::channel::<()>();
        let (end, done) = mpsc::channel();
        let says = said.clone();
        std::thread::Builder::new()
            .name("router".into())
            .spawn(move || {
                let mut ours = None;
                loop {
                    let now = match ask(port, &mut ours) {
                        Ok(at) => Outside::At {
                            address: at.to_string(),
                            link: link(at),
                        },
                        Err(why) => {
                            log::warn!("not open to the internet: {why}");
                            Outside::Shut(why)
                        }
                    };
                    *says.lock().expect("not poisoned") = now;
                    if stopped.recv_timeout(AGAIN) != Err(RecvTimeoutError::Timeout) {
                        break;
                    }
                }
                if let Some(Err(err)) = ours.map(|o| o.shut()) {
                    log::warn!("the router may keep the port open for up to an hour: {err}");
                }
                let _ = end.send(());
            })?;
        Ok(Self {
            said,
            stop: Some(stop),
            done,
        })
    }

    pub(super) fn said(&self) -> Outside {
        self.said.lock().expect("not poisoned").clone()
    }
}

impl Drop for Router {
    fn drop(&mut self) {
        self.stop = None;
        if self.said() != Outside::Asking {
            let _ = self.done.recv_timeout(SHUTTING);
        }
    }
}

/// What a router has open for us, and how it was asked.
enum Held {
    Pmp {
        router: Ipv4Addr,
        inner: u16,
        outer: u16,
    },
    Upnp {
        gateway: Box<Gateway>,
        outer: u16,
    },
}

impl Held {
    fn shut(&self) -> Result<(), String> {
        match self {
            Self::Pmp { router, inner, .. } => natpmp::map(*router, *inner, 0, 0).map(drop),
            Self::Upnp { gateway, outer } => {
                (gateway.remove_port(UDP, *outer)).map_err(|err| err.to_string())
            }
        }
    }
}

/// Ask the router to let others in to `port`, or go on to: where it does.
/// `ours` is what it has open for us.
fn ask(port: u16, ours: &mut Option<Held>) -> Result<SocketAddr, String> {
    // The quick one first: a router that has it answers within the second.
    if !matches!(ours, Some(Held::Upnp { .. })) {
        match by_pmp(port, ours) {
            Ok(at) => return Ok(at),
            Err(err) => log::info!("no port by NAT-PMP: {err}"),
        }
    }
    by_upnp(port, ours)
}

fn by_pmp(port: u16, ours: &mut Option<Held>) -> Result<SocketAddr, String> {
    let router = natpmp::gateway().ok_or("no router")?;
    let ip = natpmp::outer_address(router)?;
    if !is_public(ip) {
        return Err(no_way_in(ip));
    }
    let held = match ours {
        Some(Held::Pmp { outer, .. }) => Some(*outer),
        // (What a game that was cut short has left there would be given again.)
        _ => {
            let _ = natpmp::map(router, port, 0, 0);
            None
        }
    };
    let outer = first_open(held, port, |wanted| {
        natpmp::map(router, port, wanted, LEASE)
    })?;
    *ours = Some(Held::Pmp {
        router,
        inner: port,
        outer,
    });
    Ok(SocketAddr::new(ip, outer))
}

/// The router, if it has UPnP. The one this computer goes out by is asked
/// itself first: firewalls here often let in only what those answer who were
/// asked, and to a call to everybody that's nobody.
fn find_gateway() -> Option<Gateway> {
    let itself = natpmp::gateway().map(|ip| (SocketAddr::from((ip, SSDP)), SEARCH / 2));
    let all = (SearchOptions::default().broadcast_address, SEARCH);
    itself.into_iter().chain([all]).find_map(|(at, timeout)| {
        let mut options = SearchOptions::default();
        options.broadcast_address = at;
        options.timeout = Some(timeout);
        search_gateway(options)
            .inspect_err(|err| log::info!("no UPnP from {at}: {err}"))
            .ok()
    })
}

fn by_upnp(port: u16, ours: &mut Option<Held>) -> Result<SocketAddr, String> {
    let gateway = find_gateway().ok_or(
        "your router doesn't open ports for games (it has neither UPnP nor NAT-PMP, or they're off)",
    )?;
    let ip = (gateway.get_external_ip()).map_err(|err| format!("your router said: {err}"))?;
    if !is_public(ip) {
        return Err(no_way_in(ip));
    }
    // Which of this computer's addresses the router knows it by.
    let here = UdpSocket::bind(("0.0.0.0", 0))
        .and_then(|s| s.connect(gateway.addr).and_then(|()| s.local_addr()))
        .map_err(|err| err.to_string())?;
    let here = SocketAddr::new(here.ip(), port);
    let name = brickstead_common::GAME_NAME;
    let held = match ours {
        Some(Held::Upnp { outer, .. }) => Some(*outer),
        _ => None,
    };
    let outer = first_open(held, port, |wanted| {
        let add = |lease| gateway.add_port(UDP, wanted, here, lease, name);
        let added = match add(LEASE) {
            // (Some only do it for good. It's shut on leaving all the same.)
            Err(AddPortError::OnlyPermanentLeasesSupported) => add(0),
            other => other,
        };
        (added.map(|()| wanted)).map_err(|err| format!("your router said: {err}"))
    })?;
    *ours = Some(Held::Upnp {
        gateway: Box::new(gateway),
        outer,
    });
    Ok(SocketAddr::new(ip, outer))
}

/// The first port outside that `open` gets, which says which it was given:
/// the one `held` already, so that links stay good, then some drawn by lot.
/// `inner`, the one here, comes last, for routers that only take the same.
fn first_open(
    held: Option<u16>,
    inner: u16,
    mut open: impl FnMut(u16) -> Result<u16, String>,
) -> Result<u16, String> {
    let drawn = std::iter::repeat_with(draw).take(DRAWS);
    let mut why = String::new();
    for wanted in held.into_iter().chain(drawn).chain([inner]) {
        match open(wanted) {
            Ok(0) => why = "it gave no port".into(),
            Ok(outer) => return Ok(outer),
            Err(err) => {
                log::info!("the router doesn't open port {wanted}: {err}");
                why = err;
            }
        }
    }
    Err(why)
}

fn draw() -> u16 {
    // (Each of these has a key of its own from the system's randomness.)
    let lot = RandomState::new().hash_one(0) % DRAWN.len() as u64;
    DRAWN.start + lot as u16
}

fn no_way_in(ip: IpAddr) -> String {
    format!(
        "your router's own address, {ip}, isn't on the internet, as your provider or another \
         router is in between"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const USUAL: u16 = crate::worlds::DEFAULT_PORT;

    #[test]
    fn the_usual_port_is_left_to_a_server_that_may_have_it() {
        for _ in 0..200 {
            let got = first_open(None, USUAL, Ok).unwrap();
            assert!(DRAWN.contains(&got) && got != USUAL, "{got}");
        }
    }

    #[test]
    fn a_port_thats_taken_is_followed_by_another() {
        let mut asked = Vec::new();
        let got = first_open(None, USUAL, |port| {
            asked.push(port);
            if asked.len() < 3 {
                Err("taken".into())
            } else {
                Ok(port)
            }
        });
        assert_eq!(asked.len(), 3);
        assert_eq!(got, Ok(asked[2]));
    }

    #[test]
    fn asked_again_it_stays_the_port_friends_have_the_link_to() {
        assert_eq!(first_open(Some(23_456), USUAL, Ok), Ok(23_456));
    }

    #[test]
    fn a_router_that_only_takes_the_same_port_gets_it_last() {
        let same = |port| match port {
            USUAL => Ok(port),
            _ => Err("the same, please".to_string()),
        };
        assert_eq!(first_open(None, USUAL, same), Ok(USUAL));
        assert!(first_open(None, USUAL, |_| Err("no".into())).is_err());
    }

    #[test]
    fn what_the_router_gives_counts_and_not_what_it_was_asked_for() {
        assert_eq!(first_open(None, USUAL, |_| Ok(40_000)), Ok(40_000));
    }

    /// Needs a router with both. PORT is one that this computer's firewall
    /// lets in, and KNOCK a command that sends something to the address and
    /// port it's given, by UDP and from another network: what comes from
    /// here itself says little. Opens a port for some seconds each.
    #[test]
    #[ignore = "asks the router of whoever runs it"]
    fn a_real_router_opens_a_port_both_ways_and_shuts_it_again() {
        type Way = fn(u16, &mut Option<Held>) -> Result<SocketAddr, String>;
        let var = |name| std::env::var(name).expect("PORT and KNOCK are set");
        let (inner, knock) = (var("PORT").parse::<u16>().unwrap(), var("KNOCK"));
        for (name, way) in [("NAT-PMP", by_pmp as Way), ("UPnP", by_upnp)] {
            let here = UdpSocket::bind(("0.0.0.0", inner)).unwrap();
            here.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let heard = |at: SocketAddr| {
                let to = [at.ip().to_string(), at.port().to_string()];
                let sent = std::process::Command::new(&knock).args(to).status();
                assert!(sent.unwrap().success(), "{knock} failed");
                let came = here.recv(&mut [0; 16]).is_ok();
                // (It may knock more than once.)
                while came && here.recv(&mut [0; 16]).is_ok() {}
                came
            };
            let mut ours = None;
            let at = way(inner, &mut ours).unwrap();
            // (Routers may take a moment to do as they said.)
            let open = (0..3).any(|_| heard(at));
            let again = way(inner, &mut ours);
            let shut = ours.unwrap().shut();
            println!(
                "{name}: {inner} here is {} outside, heard: {open}",
                at.port()
            );
            assert!(DRAWN.contains(&at.port()), "{name}");
            assert_eq!(again, Ok(at), "{name}");
            assert_eq!(shut, Ok(()), "{name}");
            assert!(open, "{name}");
            assert!(!heard(at), "{name} stays open");
        }
    }
}
