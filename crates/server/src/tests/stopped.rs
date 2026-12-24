//! A world whose files are written one after the other, as the browser does,
//! stopped after each of them in turn: every loose thing is there once,
//! whatever has been put away, fetched and taken apart since the last save.

use std::collections::BTreeMap;

use superbrick_common::region::{MemBackend, MemFiles, SharedFiles};

use super::*;
use crate::saving::{CONSTRUCTS_FILE, away_file, read_away, read_constructs};

/// The files as they last.
type Disk = HashMap<String, Vec<u8>>;
/// Which things there are, each with the number it got when last changed.
type There = BTreeMap<u32, u64>;

/// Places so far apart that whoever's at one is near nothing at another.
const APART: f64 = 40_000.0;
const PLACES: u64 = 5;

fn open(disk: &Disk) -> (SharedFiles, Option<Box<dyn Saves>>) {
    let files = SharedFiles::default();
    files.lock().unwrap().files = disk.clone();
    let backend = MemBackend {
        files: files.clone(),
    };
    (files, Some(Box::new(RegionStore::new(backend))))
}

/// The things a world with those files starts with, none of them twice.
fn on(disk: &Disk) -> There {
    let reg = ShapeRegistry::builtin();
    let (_, mut saves) = open(disk);
    let others = read_constructs(&mut saves, &reg, 0);
    let away = read_away(&mut saves, &others);
    let mut out = There::new();
    for it in others.list.iter().chain(away.all()) {
        assert!(out.insert(it.id, it.tended).is_none(), "{} twice", it.id);
    }
    out
}

fn there(server: &Server) -> There {
    let near = server.constructs.iter().map(|c| (c.id, c.tended));
    let away = server.away.all().map(|it| (it.id, it.tended));
    near.chain(away).collect()
}

/// What went on, so that it's known all of it was tried.
#[derive(Default, Debug)]
struct Tried {
    stops: u32,
    failed: u32,
    /// Between two saves something was put away, fetched, taken apart just
    /// after that, and put away again just after that.
    put: u32,
    fetched: u32,
    gone: u32,
    again: u32,
}

struct Play {
    server: Server,
    files: SharedFiles,
    disk: Disk,
    /// Things as the files that last have them.
    was: There,
    /// Things as they were at each save since.
    saved: Vec<There>,
    /// How often anything's changed.
    changes: u64,
    /// Those fetched since the last save.
    fetched: Vec<u32>,
    random: u64,
}

impl Play {
    fn new(disk: Disk, random: u64, changes: u64) -> Self {
        let (files, saves) = open(&disk);
        let mut server = Server::new(1, saves);
        server.connect();
        Self {
            server,
            files,
            was: on(&disk),
            disk,
            saved: Vec::new(),
            changes,
            fetched: Vec::new(),
            random,
        }
    }

    fn below(&mut self, n: u64) -> u64 {
        self.random = superbrick_worldgen::noise::mix(self.random);
        self.random % n
    }

    fn place(&mut self) -> DVec3 {
        let k = self.below(PLACES) as f64;
        DVec3::new(k * APART, 5000.0, 0.0)
    }

    fn do_something(&mut self, tried: &mut Tried) {
        let at = self.place();
        self.changes += 1;
        let changes = self.changes;
        let any = self.below(self.server.constructs.len().max(1) as u64) as usize;
        match self.below(8) {
            // Somebody goes somewhere: things there are fetched.
            0..3 => {
                let before = self.server.constructs.len();
                self.server.clients[0].pos = Some(at);
                self.server.ticks = 6;
                self.server.tend_away();
                let new = self.server.constructs[before..].iter().map(|c| c.id);
                self.fetched.extend(new);
                tried.fetched += (self.server.constructs.len() - before) as u32;
            }
            // They've been there a while: all others are put away.
            3..5 => {
                let away = |s: &Server| s.away.all().map(|it| it.id).collect::<Vec<_>>();
                let before = away(&self.server);
                self.server.clients[0].pos = Some(at);
                self.server.ticks = 60;
                self.server.put_far_away();
                for id in away(&self.server) {
                    if !before.contains(&id) {
                        tried.put += 1;
                        tried.again += u32::from(self.fetched.contains(&id));
                    }
                }
            }
            // One's taken apart.
            5 if any < self.server.constructs.len() => {
                let c = self.server.constructs.remove(any);
                self.server.take_away(&c);
                self.server.constructs_unsaved = true;
                tried.gone += u32::from(self.fetched.contains(&c.id));
            }
            // One's taken elsewhere.
            6 if any < self.server.constructs.len() => {
                let c = &mut self.server.constructs[any];
                c.tended = changes;
                let rot = glam::DQuat::IDENTITY;
                self.server.physics.place_asleep(c.body, at, rot);
                self.server.constructs_unsaved = true;
            }
            _ if there(&self.server).len() < 8 => {
                let red = superbrick_common::colour::RED;
                let id = Orientation::IDENTITY;
                let b = piece(&self.server.reg, "brick_2x4", red, id, at.as_i64vec3());
                let k = (self.server).add_construct(vec![b], Vec::new(), HashMap::new(), None);
                self.server.constructs[k].tended = changes;
            }
            _ => {}
        }
    }

    /// Write what's changed, as `web/save.rs` does, some of it maybe not:
    /// after each file the world could be opened, and has each thing once,
    /// as it was at one of the saves since.
    fn copy(&mut self, tried: &mut Tried) {
        let is = self.saved.last().expect("it was saved").clone();
        let names = self.files.lock().unwrap().take_dirty();
        let fails = (self.below(3) == 0).then(|| self.below(names.len().max(1) as u64) as usize);
        let mut left: Vec<String> = Vec::new();
        let was = std::mem::take(&mut self.was);
        for (k, name) in names.into_iter().enumerate() {
            if Some(k) == fails || MemFiles::waits(&name, &left) {
                left.push(name);
                tried.failed += 1;
                continue;
            }
            let data = self.files.lock().unwrap().files[&name].clone();
            self.disk.insert(name.clone(), data);
            tried.stops += 1;
            let now = on(&self.disk);
            for (id, version) in &now {
                let mut known = self.saved.iter().chain([&was]);
                let known = known.any(|then| then.get(id) == Some(version));
                assert!(known, "{id} is back, after {name}");
            }
            let stays = |id: &&u32| self.saved.iter().all(|then| then.contains_key(id));
            for id in was.keys().filter(stays) {
                assert!(now.contains_key(id), "{id} is lost, after {name}");
            }
        }
        if left.is_empty() {
            assert_eq!(on(&self.disk), is);
            self.saved.clear();
        }
        self.was = on(&self.disk);
        self.files.lock().unwrap().copied(left);
    }
}

#[test]
fn a_world_stopped_between_any_two_files_has_every_loose_thing_once() {
    let mut names = [CONSTRUCTS_FILE.to_owned(), away_file(0), away_file(63)];
    names.sort();
    assert_eq!(names[2], CONSTRUCTS_FILE, "it's copied last");
    let mut tried = Tried::default();
    for seed in 0..8 {
        let mut play = Play::new(Disk::new(), seed, 0);
        for _ in 0..150 {
            for _ in 0..play.below(8) {
                play.do_something(&mut tried);
            }
            play.server.save();
            play.fetched.clear();
            play.saved.push(there(&play.server));
            // (Saved again before that's written, sometimes.)
            if play.below(3) > 0 {
                play.copy(&mut tried);
            }
            // Stopped, and opened again as it is then.
            if play.below(6) == 0 {
                play = Play::new(play.disk, play.random, play.changes);
            }
        }
    }
    println!("{tried:?}");
    let all = [tried.failed, tried.put, tried.fetched];
    let all = all.into_iter().chain([tried.gone, tried.again]);
    assert!(all.min() > Some(50), "{tried:?}");
}
