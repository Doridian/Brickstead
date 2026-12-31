//! NAT-PMP (RFC 6886): the few bytes said to a router to have it pass a port
//! on, which some do that don't have UPnP.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::Duration;

const PORT: u16 = 5351;
/// How long the first try waits for an answer; each after it twice as long.
const FIRST: Duration = Duration::from_millis(250);
const TRIES: u32 = 3;

const ADDRESS: u8 = 0;
const MAP_UDP: u8 = 1;
/// Answers have it over what was asked.
const ANSWER: u8 = 128;

/// The router this computer goes out by.
pub(super) fn gateway() -> Option<Ipv4Addr> {
    let gateway = netdev::get_default_gateway().ok()?;
    gateway.ipv4.first().copied()
}

/// Ask `router` for `what`, and hear the `N` bytes it says to that.
fn ask<const N: usize>(router: SocketAddr, what: &[u8]) -> Result<[u8; N], String> {
    let said = |err: std::io::Error| err.to_string();
    let socket = UdpSocket::bind(("0.0.0.0", 0)).map_err(said)?;
    // (Connected, it hears nobody else.)
    socket.connect(router).map_err(said)?;
    for n in 0..TRIES {
        socket.send(what).map_err(said)?;
        socket
            .set_read_timeout(Some(FIRST * 2u32.pow(n)))
            .map_err(said)?;
        let mut answer = [0; 64];
        if let Ok(len) = socket.recv(&mut answer) {
            return read(&answer[..len], what[1]);
        }
    }
    Err("no answer".into())
}

/// The answer to request `op` in `bytes`, if it's a yes.
fn read<const N: usize>(bytes: &[u8], op: u8) -> Result<[u8; N], String> {
    if let [0, _, a, b, ..] = *bytes
        && (a, b) != (0, 0)
    {
        let code = u16::from_be_bytes([a, b]);
        return Err(format!("it said no ({code})"));
    }
    match bytes.first_chunk::<N>() {
        Some(all) if all[0] == 0 && all[1] == ANSWER + op => Ok(*all),
        _ => Err("it made no sense".into()),
    }
}

/// The address `router` has on its other side.
pub(super) fn outer_address(router: Ipv4Addr) -> Result<IpAddr, String> {
    let said: [u8; 12] = ask((router, PORT).into(), &[0, ADDRESS])?;
    Ok(Ipv4Addr::new(said[8], said[9], said[10], said[11]).into())
}

/// Have `router` pass on what comes to its port `outer`, or another if that's
/// taken, to ours `inner` for so many `secs`: which it is. With 0 for both it
/// stops doing so.
pub(super) fn map(router: Ipv4Addr, inner: u16, outer: u16, secs: u32) -> Result<u16, String> {
    let said: [u8; 16] = ask((router, PORT).into(), &request(inner, outer, secs))?;
    Ok(u16::from_be_bytes([said[10], said[11]]))
}

fn request(inner: u16, outer: u16, secs: u32) -> [u8; 12] {
    let mut out = [0; 12];
    out[1] = MAP_UDP;
    out[4..6].copy_from_slice(&inner.to_be_bytes());
    out[6..8].copy_from_slice(&outer.to_be_bytes());
    out[8..].copy_from_slice(&secs.to_be_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_router_that_doesnt_hear_at_first_is_asked_again() {
        let router = UdpSocket::bind("127.0.0.1:0").unwrap();
        let at = router.local_addr().unwrap();
        let thread = std::thread::spawn(move || {
            let mut asked = [0; 64];
            router.recv_from(&mut asked).unwrap();
            let (len, from) = router.recv_from(&mut asked).unwrap();
            assert_eq!(asked[..len], [0, 1, 0, 0, 17, 81, 17, 81, 0, 0, 14, 16]);
            let answer = [0, 129, 0, 0, 0, 0, 0, 9, 17, 81, 17, 82, 0, 0, 14, 16];
            router.send_to(&answer, from).unwrap();
        });
        let said: [u8; 16] = ask(at, &request(4433, 4433, 3600)).unwrap();
        assert_eq!(said[10..12], [17, 82]);
        thread.join().unwrap();
    }

    #[test]
    fn what_a_router_refuses_or_garbles_is_no_yes() {
        assert!(read::<12>(&[0, 129, 0, 2, 0, 0, 0, 0], 1).is_err());
        assert!(read::<12>(&[0, 128, 0, 0], 0).is_err());
        assert!(read::<12>(&[], 0).is_err());
        assert!(read::<12>(&[0; 12], 0).is_err());
    }
}
