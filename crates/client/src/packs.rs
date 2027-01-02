//! What the server's packs add (docs/packs.md): which things there are, and
//! their models and sounds, asked for one at a time once the land's there.
//! All of it comes from a stranger: `pack::checked` has been over the list
//! (`Session::hear`), and every file is what its hash says or isn't kept.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use brickstead_common::auth::Key;
use brickstead_common::colour::{is_crystal, is_glass};
use brickstead_common::pack::{BYTES, Bolt, Hash, Held, PIECE, Sounds, THINGS, hash, model};
use brickstead_common::shape::Colour;
use glam::Vec3;
use web_time::Instant;

use crate::avatar::Model;
use crate::mesh::{FreeQuad, SectionMesh};
use crate::renderer::Renderer;
use crate::session::Session;

/// So many bytes of files are kept of servers that were left, and of the one
/// that's joined: its packs may change.
const KEPT: usize = 8 * BYTES;
const HERE: usize = 2 * BYTES;
/// As many of the figures' parts are kept free: for each thing its model and
/// its bolt.
pub const PARTS: usize = 2 * THINGS;

/// A piece of a file, as it came.
pub struct Piece {
    pub of: Hash,
    pub at: u32,
    pub all: u32,
    pub bytes: Vec<u8>,
}

/// Every file that's wanted for these.
fn files(things: &[Arc<Held>], sounds: &[Sounds]) -> impl Iterator<Item = Hash> {
    let takes = sounds.iter().flat_map(|s| s.takes.iter().copied());
    things.iter().flat_map(|t| t.files()).chain(takes)
}

/// How often packs that change are taken, and how many of their things' models
/// are made in a frame: a server could have all of them change each frame.
const EVERY: Duration = Duration::from_secs(1);
const MADE: usize = 4;

/// Files, by their hashes.
type All = HashMap<Hash, Arc<[u8]>>;

/// The files there are of this server, each what its hash says, the one that's
/// coming, and those it sent wrong. What others sent is kept apart, for when
/// they're joined again: a server that wasn't asked for a file would know that
/// the player has been where there's the same pack.
#[derive(Default)]
pub struct Files {
    /// Whose they are, by its key. None: a world of one's own, which has them
    /// at hand.
    server: Option<Key>,
    all: All,
    /// Who was left last comes last.
    left: Vec<(Key, All)>,
    coming: Option<(Hash, Vec<u8>)>,
    spoilt: HashSet<Hash>,
}

impl Files {
    pub fn get(&self, of: &Hash) -> Option<&Arc<[u8]>> {
        self.all.get(of)
    }

    /// The server's left: put its files by, as far as there's room.
    fn leave(&mut self) {
        self.coming = None;
        self.spoilt.clear();
        let all = std::mem::take(&mut self.all);
        if let Some(server) = self.server.take().filter(|_| !all.is_empty()) {
            self.left.push((server, all));
        }
        while self.left.iter().map(|l| room(&l.1)).sum::<usize>() > KEPT {
            self.left.remove(0);
        }
    }

    /// It's the one with this key that's joined.
    fn meet(&mut self, server: Option<Key>) {
        if self.server == server {
            return;
        }
        self.leave();
        self.server = server;
        let known = self.left.iter().position(|l| Some(l.0) == server);
        if let Some(known) = known {
            self.all = self.left.remove(known).1;
        }
    }

    /// The next one to ask for of what `things` want, if it's time to.
    fn next(&mut self, things: &[Arc<Held>], sounds: &[Sounds]) -> Option<Hash> {
        if self.coming.is_some() {
            return None;
        }
        // (What's seen comes before what's heard.)
        let models = things.iter().map(|t| t.model);
        let mut wanted = models.chain(files(things, sounds));
        let next = wanted.find(|h| !self.all.contains_key(h) && !self.spoilt.contains(h))?;
        self.coming = Some((next, Vec::new()));
        Some(next)
    }

    /// A piece of the one that's coming. Anything else isn't wanted.
    fn take(&mut self, p: &Piece, things: &[Arc<Held>], sounds: &[Sounds]) {
        let Some((of, so_far)) = self.coming.as_mut().filter(|c| c.0 == p.of) else {
            return;
        };
        let all = p.all as usize;
        let fits = p.at as usize == so_far.len()
            && (1..=PIECE).contains(&p.bytes.len())
            && so_far.len() + p.bytes.len() <= all
            && all <= BYTES;
        if fits {
            so_far.extend_from_slice(&p.bytes);
            if so_far.len() < all {
                return;
            }
        }
        let of = *of;
        let file = std::mem::take(so_far);
        self.coming = None;
        // (It would come no better from this server another time.)
        if !fits || hash(&file) != of {
            log::warn!("a file of the server's packs isn't what it's said to be");
            self.spoilt.insert(of);
            return;
        }
        if room(&self.all) + file.len() > HERE {
            let wanted: Vec<Hash> = files(things, sounds).collect();
            self.all.retain(|h, _| wanted.contains(h));
        }
        if room(&self.all) + file.len() <= HERE {
            self.all.insert(of, file.into());
        }
    }
}

/// How many bytes they are.
fn room(all: &All) -> usize {
    all.values().map(|f| f.len()).sum()
}

/// What's drawn and heard of the packs.
#[derive(Default)]
pub struct Packs {
    pub things: Vec<Arc<Held>>,
    /// Those their mods make.
    pub sounds: Vec<Sounds>,
    pub files: Files,
    /// What the renderer has for each thing: its model, and its bolt.
    drawn: Vec<Option<Drawn>>,
    /// When they were last others.
    changed: Option<Instant>,
}

type Drawn = (Hash, Option<Bolt>);

impl Packs {
    /// There's a new renderer, with none of the models.
    pub fn redraw(&mut self) {
        self.drawn.clear();
    }

    /// The world's left, and so is all its server had.
    pub fn leave(&mut self) {
        self.things.clear();
        self.sounds.clear();
        self.files.leave();
        self.changed = None;
        name_them(&[]);
    }

    /// What's new of them. Whether they're others than they were; `first` is
    /// where their meshes are among the figures' parts.
    pub fn step(&mut self, session: &mut Session, draw: Option<(&mut Renderer, usize)>) -> bool {
        self.files.meet(session.server.get().copied());
        let waits = self.changed.is_some_and(|t| t.elapsed() < EVERY);
        let new = if waits { None } else { session.take_things() };
        let same = |(new, sounds): &(Vec<Held>, Vec<Sounds>)| {
            new.iter().eq(self.things.iter().map(|t| &**t)) && *sounds == self.sounds
        };
        let new = new.filter(|n| !same(n));
        let changed = new.is_some();
        if let Some((new, sounds)) = new {
            name_them(&new);
            self.sounds = sounds;
            self.things = new.into_iter().map(Arc::new).collect();
            self.files.coming = None;
            self.changed = Some(Instant::now());
        }
        for piece in session.take_pieces() {
            self.files.take(&piece, &self.things, &self.sounds);
        }
        if session.has_loaded()
            && let Some(of) = self.files.next(&self.things, &self.sounds)
        {
            session.want(of);
        }
        let Some((renderer, first)) = draw else {
            return changed;
        };
        let mut made = 0;
        self.drawn.resize(THINGS, None);
        for ((k, t), drawn) in self.things.iter().enumerate().zip(&mut self.drawn) {
            let file = self.files.get(&t.model);
            let want = file.map(|_| (t.model, t.fires.as_ref().map(|f| f.bolt)));
            if *drawn == want || made == MADE {
                continue;
            }
            // (Without its file there's nothing, rather than another's.)
            let model = file.map_or_else(SectionMesh::default, |f| model_of(f));
            renderer.set_figure_part(first + 2 * k, &model);
            renderer.set_figure_part(first + 2 * k + 1, &bolt_of(t));
            *drawn = want;
            made += 1;
        }
        changed
    }
}

pub(crate) fn model_of(file: &[u8]) -> SectionMesh {
    let mut m = Model::default();
    for f in model::faces(file).unwrap_or_default() {
        m.face(f.corners, Colour(f.colour));
    }
    // (What's seen through goes last, and is drawn after all else.)
    let clear = |q: &FreeQuad| {
        let c = Colour(q.colour_edges as u16);
        is_glass(c) || is_crystal(c)
    };
    m.0.free.sort_by_key(clear);
    m.0.glass_free = m.0.free.iter().filter(|q| clear(q)).count() as u32;
    m.0
}

/// A bolt, which is as long as it is, its middle in the middle.
fn bolt_of(t: &Held) -> SectionMesh {
    let mut m = Model::default();
    if let Some(f) = &t.fires {
        let (half, r) = (f.bolt.long / 2.0, f.bolt.thick / 2.0);
        let v = |z: f32| Vec3::new(0.0, 0.0, z);
        let tip = (2.0 * r).min(half * 0.4);
        let line = [
            (-half, 0.3 * r),
            (tip - half, r),
            (half - tip, r),
            (half, 0.3 * r),
        ];
        m.tube(&line.map(|(z, r)| (v(z), r)), Colour(f.bolt.colour));
    }
    m.0
}

thread_local! {
    /// What things are called, by their names: the menus only have those.
    // (Packs and menus are both the main thread's.)
    static TITLES: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
}

fn name_them(things: &[Held]) {
    let titles = things.iter().map(|t| (t.name.clone(), t.title.clone()));
    TITLES.set(titles.collect());
}

/// What the thing of a pack's that's `name` is called.
pub fn title_of(name: &str) -> String {
    let named = |all: &Vec<(String, String)>| Some(all.iter().find(|t| t.0 == name)?.1.clone());
    let title = TITLES.with_borrow(named);
    // (Of a pack that isn't there any more.)
    title.unwrap_or_else(|| name.rsplit(':').next().unwrap_or(name).replace('_', " "))
}

#[cfg(test)]
pub(crate) mod tests;
