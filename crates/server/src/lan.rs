//! Servers on the local network (§7.7), found with mDNS service discovery
//! (`_superbrick._udp`). What's announced is only a hint of whom to ask:
//! anyone on the network can announce anything, so a server found this way
//! still proves its key when asked (`net::probe`).

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};

use anyhow::Context;
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use superbrick_common::auth::{self, Key};
use superbrick_common::master::one_line;

const SERVICE: &str = "_superbrick._udp.local.";

/// A server on the local network, as announced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub key: Key,
    pub name: String,
    pub address: SocketAddr,
}

/// Announces a server until dropped.
pub struct Announced {
    daemon: ServiceDaemon,
    fullname: String,
}

pub fn announce(key: &Key, name: &str, port: u16) -> anyhow::Result<Announced> {
    let daemon = ServiceDaemon::new().context("starting mDNS")?;
    // Named by key: servers may share a name.
    let id = &auth::hex(key)[..16];
    let txt = [("key", auth::hex(key)), ("name", one_line(name, 64))];
    let info = ServiceInfo::new(
        SERVICE,
        id,
        &format!("superbrick-{id}.local."),
        "",
        port,
        &txt[..],
    )?
    .enable_addr_auto();
    let fullname = info.get_fullname().to_string();
    daemon.register(info)?;
    Ok(Announced { daemon, fullname })
}

impl Drop for Announced {
    fn drop(&mut self) {
        // Say it's gone, rather than leave it to run out.
        if let Ok(done) = self.daemon.unregister(&self.fullname) {
            let _ = done.recv_timeout(std::time::Duration::from_millis(500));
        }
        let _ = self.daemon.shutdown();
    }
}

/// Looks for servers until dropped.
pub struct Browser {
    daemon: ServiceDaemon,
    found: Arc<Mutex<HashMap<String, Found>>>,
}

/// Most servers kept: a network with more is up to no good.
const MAX_FOUND: usize = 64;

impl Browser {
    pub fn new() -> anyhow::Result<Self> {
        let daemon = ServiceDaemon::new().context("starting mDNS")?;
        let events = daemon.browse(SERVICE)?;
        let found = Arc::new(Mutex::new(HashMap::new()));
        let shared = found.clone();
        std::thread::Builder::new()
            .name("lan".into())
            .spawn(move || {
                // Until the daemon stops.
                while let Ok(event) = events.recv() {
                    let mut found = shared.lock().expect("not poisoned");
                    match event {
                        ServiceEvent::ServiceResolved(s) => {
                            let addresses = s.get_addresses().iter().map(|a| a.to_ip_addr());
                            let server = (|| {
                                Some(Found {
                                    key: auth::unhex(s.get_property_val_str("key")?)?,
                                    name: one_line(s.get_property_val_str("name")?, 64),
                                    address: SocketAddr::new(best(addresses)?, s.get_port()),
                                })
                            })();
                            if let Some(server) = server
                                && (found.len() < MAX_FOUND || found.contains_key(s.get_fullname()))
                            {
                                found.insert(s.get_fullname().to_string(), server);
                            }
                        }
                        ServiceEvent::ServiceRemoved(_, name) => {
                            found.remove(&name);
                        }
                        _ => {}
                    }
                }
            })?;
        Ok(Self { daemon, found })
    }

    /// The servers there now, by name.
    pub fn found(&self) -> Vec<Found> {
        let found = self.found.lock().expect("not poisoned");
        let mut list: Vec<Found> = found.values().cloned().collect();
        list.sort_by(|a, b| (&a.name, a.key).cmp(&(&b.name, b.key)));
        list
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.daemon.shutdown();
    }
}

/// The address to use of those a server has: IPv4 if there is one, since
/// link-local IPv6 needs an interface along with it; one on a network over
/// this computer's own.
fn best(addresses: impl Iterator<Item = IpAddr>) -> Option<IpAddr> {
    addresses
        .filter(|a| match a {
            IpAddr::V4(_) => true,
            IpAddr::V6(v6) => !v6.is_unicast_link_local(),
        })
        .min_by_key(|a| (a.is_loopback(), a.is_ipv6(), *a))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_likeliest_address_is_used() {
        let pick = |list: &[&str]| best(list.iter().map(|a| a.parse().unwrap()));
        let ip = |a: &str| Some(a.parse().unwrap());
        assert_eq!(
            pick(&["fe80::1", "2001:db8::1", "10.0.0.2"]),
            ip("10.0.0.2")
        );
        assert_eq!(pick(&["127.0.0.1", "2001:db8::1"]), ip("2001:db8::1"));
        assert_eq!(pick(&["fe80::1"]), None);
    }

    /// Needs a network that carries multicast: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn servers_find_each_other() {
        let key = auth::Identity::generate().public();
        let browser = Browser::new().unwrap();
        let announced = announce(&key, "Our place", 4433).unwrap();
        let there = |b: &Browser| {
            b.found()
                .iter()
                .any(|f| f.key == key && f.name == "Our place")
        };
        let wait = |want: bool| {
            (0..100).any(|_| {
                std::thread::sleep(std::time::Duration::from_millis(100));
                there(&browser) == want
            })
        };
        assert!(wait(true));
        drop(announced);
        assert!(wait(false));
    }
}
