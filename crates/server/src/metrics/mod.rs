//! How a dedicated server's doing, for those who run it (§7.6): what's
//! counted all over the server ([`tally`]) and looked at once a second, as
//! text that Prometheus and OpenTelemetry's collector read, served at
//! `/metrics` ([`serve`]).
//!
//! It's for whoever may look at the server's machine, not for players, but
//! has nothing in it that says who's there: no names, ids, addresses or
//! chat. Whatever a label can be is one of a few words in the code.

use std::fmt::{Display, Write};
use std::net::SocketAddr;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Context;
use brickstead_common::auth::PROTOCOL;
use brickstead_worldgen::GEN_VERSION;

use crate::net::Door;
use crate::{Server, TICK_HZ};

mod serve;
pub mod tally;
#[cfg(test)]
mod tests;

use tally::{Histogram, Saved};

/// What a tick has.
const BUDGET: Duration = Duration::from_nanos(1_000_000_000 / TICK_HZ as u64);

/// Ticks of up to so long.
const TICKS: &[Duration] = &[
    Duration::from_millis(1),
    Duration::from_micros(2500),
    Duration::from_millis(5),
    Duration::from_millis(10),
    Duration::from_millis(15),
    Duration::from_millis(20),
    Duration::from_millis(25),
    BUDGET,
    Duration::from_millis(50),
    Duration::from_millis(100),
    Duration::from_millis(250),
    Duration::from_millis(1000),
];

/// What there was on the server when it was last looked at.
#[derive(Clone, Default)]
struct Load {
    players: usize,
    max_players: usize,
    sections: usize,
    unsaved: usize,
    terrain: usize,
    awake: usize,
    asleep: usize,
    animals: usize,
    foes: usize,
    /// How long each step of the ticks has taken in all.
    steps: Vec<(&'static str, Duration)>,
}

impl Server {
    /// (What there's a number of already, or few of: nothing here goes
    /// through the world.)
    fn how_much(&self) -> Load {
        let asleep = self.constructs.iter().filter(|c| c.asleep).count();
        let animals = &self.fauna.animals;
        let foes = animals.iter().filter(|a| a.species.hostile()).count();
        Load {
            players: self.players(),
            max_players: self.max_players,
            sections: self.loaded.len(),
            unsaved: self.unsaved.len(),
            terrain: self.ahead.as_ref().map_or(0, |a| a.asked()),
            awake: self.constructs.len() - asleep,
            asleep,
            animals: animals.len() - foes,
            foes,
            steps: self.times.sums().to_vec(),
        }
    }
}

/// All there is to tell.
pub struct Metrics {
    started: SystemTime,
    ticks: Histogram,
    /// The tick only ever tries to lock it.
    load: Mutex<Load>,
    door: Arc<Door>,
    saved: Arc<Saved>,
}

/// The ticking thread's end of it.
pub struct Meter {
    metrics: Arc<Metrics>,
    /// Ticks until the server's looked over again.
    left: u32,
}

impl Meter {
    /// Measure `server` from here on, and serve that at `at`.
    pub async fn start(
        at: SocketAddr,
        server: &mut Server,
        door: Arc<Door>,
        saved: Arc<Saved>,
    ) -> anyhow::Result<Self> {
        let listener = tokio::net::TcpListener::bind(at)
            .await
            .with_context(|| format!("serving metrics at {at}"))?;
        log::info!("metrics at http://{}/metrics", listener.local_addr()?);
        let meter = Self::new(server, door, saved);
        tokio::spawn(serve::run(listener, meter.metrics.clone()));
        Ok(meter)
    }

    fn new(server: &mut Server, door: Arc<Door>, saved: Arc<Saved>) -> Self {
        server.times.add_up();
        let metrics = Metrics {
            started: SystemTime::now(),
            ticks: Histogram::new(TICKS),
            load: Mutex::new(server.how_much()),
            door,
            saved,
        };
        Self {
            metrics: Arc::new(metrics),
            left: 0,
        }
    }

    /// `server` has had a tick, which took `took`.
    pub fn tick(&mut self, server: &Server, took: Duration) {
        self.metrics.ticks.add(took);
        self.left = self.left.saturating_sub(1);
        if self.left == 0
            // (If it's being read just now, the next tick will do.)
            && let Ok(mut load) = self.metrics.load.try_lock()
        {
            *load = server.how_much();
            self.left = TICK_HZ;
        }
    }
}

impl Metrics {
    /// All of it, in Prometheus's text format.
    fn text(&self) -> String {
        let mut t = Text::default();
        t.family("build_info", "gauge", "What's running: always 1.");
        let version = env!("CARGO_PKG_VERSION");
        t.line(format_args!(
            "brickstead_build_info{{version=\"{version}\",protocol=\"{PROTOCOL}\",\
             gen_version=\"{GEN_VERSION}\"}} 1"
        ));
        self.tell_ticks(&mut t);
        self.tell_load(&mut t);
        self.tell_traffic(&mut t);
        self.tell_saves(&mut t);
        self.tell_process(&mut t);
        t.0
    }

    fn tell_ticks(&self, t: &mut Text) {
        t.histogram(
            "tick_duration_seconds",
            "How long ticks took. There are to be 30 a second.",
            &self.ticks,
        );
        let (edges, all) = self.ticks.up_to();
        let in_time = edges.iter().find(|e| e.0 == BUDGET).map_or(0, |e| e.1);
        t.one(
            "ticks_late_total",
            "counter",
            "Ticks that took longer than the 33 ms they have.",
            all - in_time,
        );
    }

    fn tell_load(&self, t: &mut Text) {
        let load = self.load.lock().expect("not poisoned").clone();
        let steps = load.steps.iter();
        t.by(
            "tick_step_seconds_total",
            "counter",
            "How long each step of the ticks took, all ticks together.",
            "step",
            steps.map(|(name, all)| (name.replace(' ', "_"), all.as_secs_f64())),
        );
        let mut gauge = |name, help, n: usize| t.one(name, "gauge", help, n);
        gauge("players", "Players there.", load.players);
        gauge(
            "players_max",
            "Players there may be, beside ops.",
            load.max_players,
        );
        gauge(
            "sections_loaded",
            "Sections of the world in memory.",
            load.sections,
        );
        gauge(
            "sections_unsaved",
            "Sections changed since the last save.",
            load.unsaved,
        );
        gauge(
            "terrain_jobs_pending",
            "Pieces of land being made ahead, or waiting to be; 512 at most, but for how high land is.",
            load.terrain,
        );
        t.by(
            "constructs",
            "gauge",
            "Things made of bricks that are loose, vehicles too, where there are players.",
            "state",
            [("awake", load.awake), ("asleep", load.asleep)],
        );
        t.by(
            "animals",
            "gauge",
            "Animals and foes about.",
            "kind",
            [("animal", load.animals), ("foe", load.foes)],
        );
    }

    fn tell_traffic(&self, t: &mut Text) {
        let traffic = &self.door.traffic;
        t.one("joins_total", "counter", "Players let in.", traffic.joins());
        t.by(
            "refusals_total",
            "counter",
            "Those who weren't let in, by why. Failed are those who hung up, took too long or aren't a game.",
            "reason",
            traffic.refusals(),
        );
        let ways = [("in", &traffic.received), ("out", &traffic.sent)];
        t.by(
            "messages_total",
            "counter",
            "Messages from players (in) and to them (out).",
            "direction",
            ways.map(|(way, m)| (way, m.messages.load(Relaxed))),
        );
        t.by(
            "message_bytes_total",
            "counter",
            "Bytes of those messages, without what QUIC and the network add.",
            "direction",
            ways.map(|(way, m)| (way, m.bytes.load(Relaxed))),
        );
        t.histogram(
            "ping_seconds",
            "How long it takes to a player and back, of everybody there once a second.",
            &traffic.ping,
        );
    }

    fn tell_saves(&self, t: &mut Text) {
        t.histogram(
            "save_duration_seconds",
            "How long it took to write what's changed to the disk (ticks don't wait for that).",
            &self.saved.took,
        );
        t.one(
            "save_failures_total",
            "counter",
            "Saves that couldn't all be written; they're tried again.",
            self.saved.failures.load(Relaxed),
        );
        // (None yet is no line: 0 would be in 1970.)
        if let Some(last) = self.saved.last() {
            t.one(
                "last_save_timestamp_seconds",
                "gauge",
                "When a save was last written in full, in Unix time.",
                last,
            );
        }
    }

    /// (These have the names they have for everything Prometheus looks at.)
    fn tell_process(&self, t: &mut Text) {
        let started = self.started.duration_since(UNIX_EPOCH).unwrap_or_default();
        t.plain(
            "process_start_time_seconds",
            "gauge",
            "When the server started, in Unix time.",
            started.as_secs_f64(),
        );
        #[cfg(target_os = "linux")]
        if let Some((memory, cpu)) = process() {
            t.plain(
                "process_resident_memory_bytes",
                "gauge",
                "Memory the server takes.",
                memory,
            );
            t.plain(
                "process_cpu_seconds_total",
                "counter",
                "CPU time the server has used, on all cores together.",
                cpu,
            );
        }
    }
}

/// How much memory (bytes) and CPU time (seconds) we've used.
#[cfg(target_os = "linux")]
fn process() -> Option<(u64, f64)> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let memory = status.lines().find_map(|l| l.strip_prefix("VmRSS:"))?;
    let kib: u64 = memory.trim().strip_suffix("kB")?.trim().parse().ok()?;
    // After the program's name, which may have anything in it, in the
    // hundredths of a second Linux tells everybody times in.
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let mut times = stat.rsplit_once(')')?.1.split_whitespace().skip(11);
    let mut next = || times.next()?.parse::<u64>().ok();
    Some((kib * 1024, (next()? + next()?) as f64 / 100.0))
}

/// Prometheus's text format, as it's written.
#[derive(Default)]
struct Text(String);

impl Text {
    fn line(&mut self, line: impl Display) {
        writeln!(self.0, "{line}").expect("a string takes it");
    }

    /// What `name` is, before its values. (Help has no line breaks or
    /// backslashes, and labels no quotes either: they're all from here.)
    fn family(&mut self, name: &str, kind: &str, help: &str) {
        self.line(format_args!("# HELP brickstead_{name} {help}"));
        self.line(format_args!("# TYPE brickstead_{name} {kind}"));
    }

    fn one(&mut self, name: &str, kind: &str, help: &str, value: impl Display) {
        self.plain(&format!("brickstead_{name}"), kind, help, value);
    }

    /// One whose name isn't only ours.
    fn plain(&mut self, name: &str, kind: &str, help: &str, value: impl Display) {
        self.line(format_args!("# HELP {name} {help}"));
        self.line(format_args!("# TYPE {name} {kind}"));
        self.line(format_args!("{name} {value}"));
    }

    /// One value for each of what `label` can be.
    fn by<L: Display, V: Display>(
        &mut self,
        name: &str,
        kind: &str,
        help: &str,
        label: &str,
        values: impl IntoIterator<Item = (L, V)>,
    ) {
        self.family(name, kind, help);
        for (of, value) in values {
            self.line(format_args!(
                "brickstead_{name}{{{label}=\"{of}\"}} {value}"
            ));
        }
    }

    fn histogram(&mut self, name: &str, help: &str, h: &Histogram) {
        self.family(name, "histogram", help);
        let (edges, all) = h.up_to();
        for (edge, n) in edges {
            let le = edge.as_secs_f64();
            self.line(format_args!("brickstead_{name}_bucket{{le=\"{le}\"}} {n}"));
        }
        self.line(format_args!(
            "brickstead_{name}_bucket{{le=\"+Inf\"}} {all}"
        ));
        let sum = h.sum().as_secs_f64();
        self.line(format_args!("brickstead_{name}_sum {sum}"));
        self.line(format_args!("brickstead_{name}_count {all}"));
    }
}
