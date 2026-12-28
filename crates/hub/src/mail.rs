//! Sending e-mail: by way of a relay that takes ours without a password, on
//! a thread of its own, so that nobody can tell from how long an answer takes
//! whether there was anything to send.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::{Duration, Instant};

use anyhow::Context;
use brickstead_common::auth;
use lettre::message::{Mailbox, header::ContentType};
use lettre::{Address, Message, SmtpTransport, Transport};

/// Most that wait to be sent.
const QUEUE: usize = 1000;
/// How long the relay may take, and how long until it's asked again.
const PATIENCE: Duration = Duration::from_secs(20);
const AGAIN: [Duration; 3] = [
    Duration::from_secs(2),
    Duration::from_secs(10),
    Duration::from_secs(30),
];
/// Most sent to one address in an hour, whoever asks: nobody's mailbox is
/// filled by way of us.
const MOST: usize = 6;
const HOUR: Duration = Duration::from_secs(60 * 60);
/// The longest address there is.
const LONGEST: usize = 254;

/// A mail to be sent, in plain text.
#[derive(Clone, Debug)]
pub struct Letter {
    pub to: String,
    pub subject: String,
    pub text: String,
}

enum Way {
    /// To the thread that sends.
    Relay(SyncSender<Letter>),
    /// Into the log, for trying things out on one's own computer.
    Log,
    #[cfg(test)]
    Kept(std::sync::Arc<Mutex<Vec<Letter>>>),
}

pub struct Mailer {
    way: Way,
    /// When something was last sent to each address.
    sent: Mutex<HashMap<String, Vec<Instant>>>,
}

/// Whether mail can go to `email`, as far as one can tell by looking.
pub fn valid(email: &str) -> bool {
    let fine = |c: char| c.is_ascii_graphic() && !"\"<>(),;:\\[]".contains(c);
    email.len() <= LONGEST
        && email.chars().all(fine)
        && email.parse::<Address>().is_ok()
        && (email.rsplit_once('@')).is_some_and(|(_, host)| host.contains('.'))
}

impl Mailer {
    fn new(way: Way) -> Self {
        Self {
            way,
            sent: Mutex::default(),
        }
    }

    /// By way of the relay at `server` (`HOST:PORT`), from `from`
    /// (`a@b` or `Name <a@b>`).
    pub fn relay(server: &str, from: &str) -> anyhow::Result<Self> {
        let how = || format!("--mail-server takes HOST:PORT, not {server:?}");
        let (host, port) = server.rsplit_once(':').with_context(how)?;
        let port = port.parse().with_context(how)?;
        let from: Mailbox = from.parse().context("--mail-from takes an address")?;
        let relay = SmtpTransport::builder_dangerous(host)
            .port(port)
            .timeout(Some(PATIENCE))
            .build();
        let (send, letters) = sync_channel(QUEUE);
        std::thread::Builder::new()
            .name("mail".into())
            .spawn(move || send_all(&relay, &from, &letters))?;
        Ok(Self::new(Way::Relay(send)))
    }

    pub fn log() -> Self {
        Self::new(Way::Log)
    }

    #[cfg(test)]
    pub fn kept(letters: std::sync::Arc<Mutex<Vec<Letter>>>) -> Self {
        Self::new(Way::Kept(letters))
    }

    /// Whether one more may go to `email`, counting it.
    fn may(&self, email: &str, now: Instant) -> bool {
        let mut sent = self.sent.lock().expect("not poisoned");
        let recent = |at: &Instant| now.saturating_duration_since(*at) < HOUR;
        sent.retain(|_, times| {
            times.retain(recent);
            !times.is_empty()
        });
        let times = sent.entry(email.to_ascii_lowercase()).or_default();
        let ok = times.len() < MOST;
        if ok {
            times.push(now);
        }
        ok
    }

    /// Send `letter`, unless its address had too many lately.
    pub fn send(&self, letter: Letter) {
        if !self.may(&letter.to, Instant::now()) {
            log::warn!("an address was sent a lot of mail: no more for now");
            return;
        }
        match &self.way {
            Way::Relay(send) => {
                if send.try_send(letter).is_err() {
                    log::error!("too much mail is waiting to be sent: one is lost");
                }
            }
            Way::Log => log::info!("mail to {}: {}\n{}", letter.to, letter.subject, letter.text),
            #[cfg(test)]
            Way::Kept(letters) => letters.lock().unwrap().push(letter),
        }
    }
}

fn message(from: &Mailbox, letter: Letter) -> anyhow::Result<Message> {
    let id = auth::hex(&auth::random::<16>());
    Ok(Message::builder()
        .from(from.clone())
        .to(Mailbox::new(None, letter.to.parse()?))
        .subject(letter.subject)
        .message_id(Some(format!("<{id}@{}>", from.email.domain())))
        .header(ContentType::TEXT_PLAIN)
        .body(letter.text)?)
}

/// (What goes wrong is logged without the address or what's in it, which
/// would sign one in.)
fn send_all(relay: &SmtpTransport, from: &Mailbox, letters: &Receiver<Letter>) {
    for letter in letters {
        let message = match message(from, letter) {
            Ok(message) => message,
            Err(err) => {
                log::error!("writing a mail: {err}");
                continue;
            }
        };
        let mut again = AGAIN.iter();
        while let Err(err) = relay.send(&message) {
            match again.next() {
                Some(wait) if !err.is_permanent() => std::thread::sleep(*wait),
                _ => {
                    log::error!("a mail couldn't be sent: {err}");
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_told_from_what_isnt_one() {
        for good in ["a@example.com", "first.last+tag@mail.example.org"] {
            assert!(valid(good), "{good}");
        }
        let long = format!("{}@example.com", "a".repeat(LONGEST));
        for bad in [
            "",
            "a",
            "a@localhost",
            "a b@example.com",
            "a@example.com\r\nBcc: b@example.com",
            "<a@example.com>",
            "a@b@example.com",
            &long,
        ] {
            assert!(!valid(bad), "{bad:?}");
        }
    }

    #[test]
    fn nobodys_mailbox_is_filled() {
        let mailer = Mailer::log();
        let now = Instant::now();
        assert!((0..MOST).all(|_| mailer.may("a@example.com", now)));
        assert!(!mailer.may("A@example.com", now));
        assert!(mailer.may("b@example.com", now));
        assert!(mailer.may("a@example.com", now + HOUR));
    }

    /// As a relay sees it.
    #[test]
    fn mail_goes_to_the_relay() {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap().to_string();
        let mailer = Mailer::relay(&at, "Brickstead <game@example.com>").unwrap();
        mailer.send(Letter {
            to: "ann@example.org".into(),
            subject: "Hello".into(),
            text: "A link:\n\nhttps://example.com/account#mail=00\n".into(),
        });
        let (stream, _) = listener.accept().unwrap();
        let mut out = stream.try_clone().unwrap();
        out.write_all(b"220 hi\r\n").unwrap();
        let (mut said, mut in_data) = (String::new(), false);
        for line in BufReader::new(stream).lines() {
            let line = line.unwrap();
            said += &line;
            said.push('\n');
            let answer: &[u8] = match line.as_str() {
                "." => b"250 ok\r\n",
                _ if in_data => continue,
                "DATA" => b"354 go on\r\n",
                "QUIT" => break,
                _ => b"250 ok\r\n",
            };
            in_data = line == "DATA";
            out.write_all(answer).unwrap();
            if line == "." {
                break;
            }
        }
        for part in [
            "MAIL FROM:<game@example.com>",
            "RCPT TO:<ann@example.org>",
            "Subject: Hello",
            "https://example.com/account#mail=00",
        ] {
            assert!(said.contains(part), "{part} in {said}");
        }
    }
}
