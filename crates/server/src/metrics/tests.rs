use std::io::{Read, Write as _};
use std::net::TcpStream;
use std::sync::mpsc;
use std::time::Instant;

use brickstead_common::auth::{self, Accept, ServerStatus};
use brickstead_common::protocol::ClientMsg;

use super::tally::Refusal;
use super::*;
use crate::net::{self, ConnectRequest, Joined, Listener, Login, Target};

/// A server that's joined over the network, and its metrics.
struct Hosted {
    rt: tokio::runtime::Runtime,
    listener: Arc<Listener>,
    requests: mpsc::Receiver<ConnectRequest>,
    server: Server,
    meter: Meter,
    at: SocketAddr,
}

fn host() -> Hosted {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let status = ServerStatus {
        name: "Secret Garden".into(),
        ..Default::default()
    };
    let identity = auth::Identity::generate();
    let door = Arc::new(Door::new(identity, Some(Accept::Keys), status));
    let mut server = Server::new(7, None);
    let saved = Arc::new(Saved::default());
    let (listener, meter, at) = rt.block_on(async {
        let any = "127.0.0.1:0".parse().unwrap();
        let listener = Listener::bind(any, net::self_signed().unwrap(), door.clone()).unwrap();
        let web = tokio::net::TcpListener::bind(any).await.unwrap();
        let at = web.local_addr().unwrap();
        let meter = Meter::new(&mut server, door, saved);
        tokio::spawn(serve::run(web, meter.metrics.clone()));
        (Arc::new(listener), meter, at)
    });
    let (connect, requests) = mpsc::channel();
    rt.spawn(listener.clone().run(connect));
    Hosted {
        rt,
        listener,
        requests,
        server,
        meter,
        at,
    }
}

impl Hosted {
    fn tick(&mut self) {
        let start = Instant::now();
        while let Ok(r) = self.requests.try_recv() {
            self.server.admit(r);
        }
        self.server.tick();
        self.meter.tick(&self.server, start.elapsed());
        std::thread::sleep(Duration::from_millis(1));
    }

    fn join(&mut self, login: &Login) -> anyhow::Result<Joined> {
        let target = Target {
            url: format!("https://127.0.0.1:{}", self.listener.local_addr().port()),
            key: None,
            cert: None,
        };
        let login = login.clone();
        let task = (self.rt).spawn(async move { net::connect(&target, &login).await });
        while !task.is_finished() {
            self.tick();
        }
        self.rt.block_on(task).unwrap()
    }

    /// What `request` is answered with.
    fn ask(&self, request: &[u8]) -> String {
        let mut stream = TcpStream::connect(self.at).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        let _ = stream.write_all(request);
        let mut said = Vec::new();
        let _ = stream.read_to_end(&mut said);
        String::from_utf8(said).unwrap()
    }

    fn scrape(&self) -> String {
        let said = self.ask(b"GET /metrics HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(said.starts_with("HTTP/1.1 200 OK\r\n"), "{said}");
        said.split_once("\r\n\r\n").unwrap().1.into()
    }
}

fn login(name: &str) -> Login {
    Login {
        identity: auth::Identity::generate(),
        name: name.into(),
        hub: None,
        account: None,
        password: None,
    }
}

/// The value of `line` (a name, with its labels) in `text`.
fn value(text: &str, line: &str) -> f64 {
    let found = text
        .lines()
        .find_map(|l| l.strip_prefix(line)?.strip_prefix(' '));
    found
        .unwrap_or_else(|| panic!("no {line} in {text}"))
        .parse()
        .unwrap()
}

#[test]
fn every_value_has_help_and_a_type_before_it() {
    let mut h = host();
    for _ in 0..40 {
        h.tick();
    }
    h.meter.metrics.saved.wrote(Duration::from_millis(3), true);
    let text = h.scrape();
    assert!(text.ends_with('\n'));
    let mut family = ("", "");
    let mut seen = std::collections::HashSet::new();
    let mut helped = "";
    for line in text.lines() {
        if let Some(help) = line.strip_prefix("# HELP ") {
            helped = help.split_once(' ').unwrap().0;
            assert!(seen.insert(helped), "{helped} twice");
        } else if let Some(of) = line.strip_prefix("# TYPE ") {
            family = of.split_once(' ').unwrap();
            assert_eq!(family.0, helped);
            let counts = family.1 == "counter";
            assert_eq!(counts, helped.ends_with("_total"), "{helped}");
        } else {
            let (name, value) = line.rsplit_once(' ').unwrap();
            assert!(value.parse::<f64>().unwrap() >= 0.0, "{line}");
            let name = name.split('{').next().unwrap();
            let part = name.strip_prefix(family.0).unwrap_or_else(|| {
                panic!("{line} among {}", family.0);
            });
            let parts: &[&str] = match family.1 {
                "histogram" => &["_bucket", "_sum", "_count"],
                _ => &[""],
            };
            assert!(parts.contains(&part), "{line}");
        }
    }
    assert_eq!(value(&text, "brickstead_tick_duration_seconds_count"), 40.0);
    assert!(
        value(
            &text,
            "brickstead_tick_step_seconds_total{step=\"animals\"}"
        ) > 0.0
    );
    assert!(value(&text, "brickstead_last_save_timestamp_seconds") > 1.7e9);
}

#[test]
fn a_tick_is_late_when_it_takes_longer_than_it_has() {
    let mut h = host();
    for took in [
        BUDGET,
        BUDGET + Duration::from_nanos(1),
        Duration::from_secs(3),
    ] {
        h.meter.tick(&h.server, took);
    }
    let text = h.scrape();
    let up_to = |le: &str| {
        let line = format!("brickstead_tick_duration_seconds_bucket{{le=\"{le}\"}}");
        value(&text, &line)
    };
    assert_eq!(up_to("0.025"), 0.0);
    assert_eq!(up_to("0.033333333"), 1.0);
    assert_eq!(up_to("0.05"), 2.0);
    assert_eq!(up_to("1"), 2.0);
    assert_eq!(up_to("+Inf"), 3.0);
    assert_eq!(value(&text, "brickstead_ticks_late_total"), 2.0);
}

#[test]
fn refusals_are_counted_by_why() {
    for (i, (why, _)) in Refusal::ALL.iter().enumerate() {
        assert_eq!(*why as usize, i);
    }
    let mut h = host();
    let refused = |h: &Hosted, why: &str| {
        let line = format!("brickstead_refusals_total{{reason=\"{why}\"}}");
        value(&h.scrape(), &line)
    };
    let ann = login("Ann");
    let _here = h.join(&ann).unwrap();
    assert!(h.join(&login("Ann")).is_err());
    assert_eq!(refused(&h, "name"), 1.0);
    h.server.max_players = 1;
    assert!(h.join(&login("Bob")).is_err());
    assert_eq!(refused(&h, "full"), 1.0);
    h.server.access.set_allowlist(true);
    assert!(h.join(&login("Bob")).is_err());
    assert_eq!(refused(&h, "not_allowed"), 1.0);
    h.server.console("bans add Ann");
    assert!(h.join(&ann).is_err());
    assert_eq!(refused(&h, "banned"), 1.0);
    h.meter
        .metrics
        .door
        .set_password(Some("open sesame".into()));
    h.server.access.set_allowlist(false);
    assert!(h.join(&login("Bob")).is_err());
    assert_eq!(refused(&h, "password"), 1.0);
    let text = h.scrape();
    assert_eq!(value(&text, "brickstead_joins_total"), 1.0);
    let all: Vec<_> = text
        .lines()
        .filter_map(|l| l.strip_prefix("brickstead_refusals_total{reason="))
        .filter(|l| !l.ends_with(" 0"))
        .collect();
    assert_eq!(all.len(), 5, "{all:?}");
    assert!(all.iter().all(|l| l.ends_with(" 1")), "{all:?}");
}

#[test]
fn nothing_says_who_is_there() {
    let mut h = host();
    let who = login("Zanzibar");
    let id = auth::offline_id(&who.identity.public());
    let joined = h.join(&who).unwrap();
    let hello = ClientMsg::Hello {
        gen_version: GEN_VERSION,
        player: [0; 16],
    };
    joined.end.send(hello).unwrap();
    joined.end.send(ClientMsg::Chat("xyzzy".into())).unwrap();
    let since = Instant::now();
    let mut text = h.scrape();
    while value(&text, "brickstead_players") < 1.0
        || value(&text, "brickstead_ping_seconds_count") < 1.0
        || value(&text, "brickstead_messages_total{direction=\"in\"}") < 2.0
        || value(&text, "brickstead_message_bytes_total{direction=\"out\"}") < 1.0
    {
        assert!(since.elapsed() < Duration::from_secs(20), "{text}");
        h.tick();
        text = h.scrape();
    }
    let key = auth::hex(&who.identity.public());
    for private in [
        "Zanzibar",
        "xyzzy",
        "127.0.0.1",
        "Secret Garden",
        &auth::uuid(&id),
        &key,
    ] {
        assert!(!text.contains(private), "{private} in {text}");
    }
    // (All the text there is from outside of the code is in labels.)
    let labels = text.lines().filter_map(|l| l.split_once('{'));
    for (name, rest) in labels.filter(|(name, _)| !name.contains("build_info")) {
        let label = rest.split('"').nth(1).unwrap();
        let word = label.chars().all(|c| c.is_ascii_lowercase() || c == '_');
        assert!(word || name.ends_with("_bucket"), "{name}: {label}");
    }
}

#[test]
fn only_metrics_are_served_and_only_to_be_read() {
    let h = host();
    let status = |request: &str| {
        let said = h.ask(format!("{request}\r\n\r\n").as_bytes());
        said.split(' ').nth(1).unwrap_or_default().to_string()
    };
    assert_eq!(status("GET / HTTP/1.1"), "404");
    assert_eq!(status("GET /../server-key HTTP/1.1"), "404");
    assert_eq!(status("POST /metrics HTTP/1.1"), "405");
    assert_eq!(status("GET /metrics?x=1 HTTP/1.0"), "200");
    assert_eq!(status("\u{1}\u{2}"), "405");
    let head = h.ask(b"HEAD /metrics HTTP/1.1\r\n\r\n");
    assert!(head.starts_with("HTTP/1.1 200") && head.ends_with("\r\n\r\n"));
}

#[test]
fn slow_huge_or_many_requests_do_no_harm() {
    let mut h = host();
    // One that never ends isn't read for long.
    let mut endless = TcpStream::connect(h.at).unwrap();
    let mut sent = 0;
    while sent < 100 << 20 && endless.write_all(&[b'x'; 1 << 16]).is_ok() {
        sent += 1 << 16;
    }
    assert!(sent < 100 << 20);
    // As many as there may be that say next to nothing, and more.
    let mut idle: Vec<TcpStream> = (0..60)
        .map(|_| {
            let mut s = TcpStream::connect(h.at).unwrap();
            let _ = s.write_all(b"GET /met");
            s
        })
        .collect();
    std::thread::sleep(Duration::from_millis(200));
    // Meanwhile the server ticks on.
    let start = Instant::now();
    for _ in 0..30 {
        h.tick();
    }
    assert!(start.elapsed() < Duration::from_secs(3));
    // Those there wasn't room for were hung up on at once, the rest in time.
    for s in &mut idle {
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let hung_up = match s.read(&mut [0; 10]) {
            Ok(n) => n == 0,
            Err(err) => err.kind() == std::io::ErrorKind::ConnectionReset,
        };
        assert!(hung_up);
    }
    assert!(start.elapsed() < Duration::from_secs(9));
    h.scrape();
}

/// Whoever reads them keeps no tick waiting.
#[test]
fn a_tick_goes_on_while_metrics_are_read() {
    let mut h = host();
    let metrics = h.meter.metrics.clone();
    let reading = metrics.load.lock().unwrap();
    for _ in 0..3 {
        h.meter.tick(&h.server, BUDGET);
    }
    assert_eq!(h.meter.left, 0);
    drop(reading);
    h.meter.tick(&h.server, BUDGET);
    assert_eq!(h.meter.left, TICK_HZ);
}

/// By hand, in a release build: what it adds to a tick.
#[test]
#[ignore]
fn what_metering_costs() {
    let mut h = host();
    let ends: Vec<_> = (0..40).map(|_| h.server.connect()).collect();
    for _ in 0..60 {
        h.tick();
    }
    let ns = |times: u32, f: &mut dyn FnMut()| {
        let start = Instant::now();
        (0..times).for_each(|_| f());
        start.elapsed().as_nanos() as f64 / times as f64
    };
    let meter = ns(300_000, &mut || h.meter.tick(&h.server, BUDGET));
    let look = ns(10_000, &mut || {
        h.meter.left = 0;
        h.meter.tick(&h.server, BUDGET);
    });
    let mut steps = brickstead_common::times::Steps::new(false, Duration::MAX);
    steps.add_up();
    let names = [
        "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r",
    ];
    let timing = ns(100_000, &mut || {
        steps.start();
        names.iter().for_each(|n| steps.done(n));
    });
    let text = ns(2000, &mut || drop(h.meter.metrics.text()));
    println!(
        "a tick {meter:.0} ns, looking the server over {look:.0}, {} steps {timing:.0}; the text {:.0} µs",
        names.len(),
        text / 1e3
    );
    drop(ends);
}
