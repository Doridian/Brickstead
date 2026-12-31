//! Having the router let others in from the internet, by NAT-PMP or UPnP,
//! for as long as a world's open to it. On a thread of its own, as routers take seconds to
//! answer, or never do.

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
    let wanted = match ours {
        Some(Held::Pmp { outer, .. }) => *outer,
        _ => port,
    };
    let outer = natpmp::map(router, port, wanted, LEASE)?;
    *ours = Some(Held::Pmp {
        router,
        inner: port,
        outer,
    });
    Ok(SocketAddr::new(ip, outer))
}

fn by_upnp(port: u16, ours: &mut Option<Held>) -> Result<SocketAddr, String> {
    let mut options = SearchOptions::default();
    options.timeout = Some(SEARCH);
    let gateway = search_gateway(options).map_err(|err| {
        log::info!("no router to ask: {err}");
        "your router doesn't open ports for games (it has neither UPnP nor NAT-PMP, or they're off)"
    })?;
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
    let outer = match ours {
        Some(Held::Upnp { outer, .. }) => *outer,
        _ => port,
    };
    let add = |lease| gateway.add_port(UDP, outer, here, lease, name);
    let added = match add(LEASE) {
        // (Some only do it for good. It's shut on leaving all the same.)
        Err(AddPortError::OnlyPermanentLeasesSupported) => add(0).map(|()| outer),
        Err(AddPortError::PortInUse) => {
            let any = gateway.add_any_port(UDP, here, LEASE, name);
            any.map_err(|_| AddPortError::PortInUse)
        }
        other => other.map(|()| outer),
    };
    let outer = added.map_err(|err| format!("your router said: {err}"))?;
    *ours = Some(Held::Upnp {
        gateway: Box::new(gateway),
        outer,
    });
    Ok(SocketAddr::new(ip, outer))
}

fn no_way_in(ip: IpAddr) -> String {
    format!(
        "your router's own address, {ip}, isn't on the internet, as your provider or another \
         router is in between"
    )
}
