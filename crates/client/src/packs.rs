//! What the server's packs add (docs/packs.md): which things there are, and
//! their models and sounds, asked for one at a time once the land's there.
//! All of it comes from a stranger: `pack::checked` has been over the list
//! (`Session::hear`), and every file is what its hash says or isn't kept.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use brickstead_common::colour::{is_crystal, is_glass};
use brickstead_common::pack::{BYTES, Bolt, Hash, Held, PIECE, THINGS, hash, model};
use brickstead_common::shape::Colour;
use glam::Vec3;
use web_time::Instant;

use crate::avatar::Model;
use crate::mesh::{FreeQuad, SectionMesh};
use crate::renderer::Renderer;
use crate::session::Session;

/// So many bytes of files are kept, for other worlds with the same packs.
const KEPT: usize = 8 * BYTES;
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

/// How often packs that change are taken, and how many of their things' models
/// are made in a frame: a server could have all of them change each frame.
const EVERY: Duration = Duration::from_secs(1);
const MADE: usize = 4;

/// The files there are, each what its hash says, whichever server sent it;
/// and of this server's the one that's coming, and those it sent wrong.
#[derive(Default)]
pub struct Files {
    all: HashMap<Hash, Arc<[u8]>>,
    coming: Option<(Hash, Vec<u8>)>,
    spoilt: HashSet<Hash>,
}

impl Files {
    pub fn get(&self, of: &Hash) -> Option<&Arc<[u8]>> {
        self.all.get(of)
    }

    /// Forget what's between us and this server.
    fn leave(&mut self) {
        self.coming = None;
        self.spoilt.clear();
    }

    fn room(&self) -> usize {
        self.all.values().map(|f| f.len()).sum()
    }

    /// The next one to ask for of what `things` want, if it's time to.
    fn next(&mut self, things: &[Arc<Held>]) -> Option<Hash> {
        if self.coming.is_some() {
            return None;
        }
        // (What's seen comes before what's heard.)
        let models = things.iter().map(|t| t.model);
        let mut wanted = models.chain(things.iter().flat_map(|t| t.files()));
        let next = wanted.find(|h| !self.all.contains_key(h) && !self.spoilt.contains(h))?;
        self.coming = Some((next, Vec::new()));
        Some(next)
    }

    /// A piece of the one that's coming. Anything else isn't wanted.
    fn take(&mut self, p: &Piece, things: &[Arc<Held>]) {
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
        if self.room() + file.len() > KEPT {
            let wanted: Vec<Hash> = things.iter().flat_map(|t| t.files()).collect();
            self.all.retain(|h, _| wanted.contains(h));
        }
        if self.room() + file.len() <= KEPT {
            self.all.insert(of, file.into());
        }
    }
}

/// What's drawn and heard of the packs.
#[derive(Default)]
pub struct Packs {
    pub things: Vec<Arc<Held>>,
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
        self.files.leave();
        self.changed = None;
        name_them(&[]);
    }

    /// What's new of them. Whether they're others than they were; `first` is
    /// where their meshes are among the figures' parts.
    pub fn step(&mut self, session: &mut Session, draw: Option<(&mut Renderer, usize)>) -> bool {
        let waits = self.changed.is_some_and(|t| t.elapsed() < EVERY);
        let new = if waits { None } else { session.take_things() };
        let same = |new: &Vec<Held>| new.iter().eq(self.things.iter().map(|t| &**t));
        let new = new.filter(|n| !same(n));
        let changed = new.is_some();
        if let Some(new) = new {
            name_them(&new);
            self.things = new.into_iter().map(Arc::new).collect();
            self.files.coming = None;
            self.changed = Some(Instant::now());
        }
        for piece in session.take_pieces() {
            self.files.take(&piece, &self.things);
        }
        if session.has_loaded()
            && let Some(of) = self.files.next(&self.things)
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

/// What things are called, by their names: the menus only have those.
static TITLES: RwLock<Vec<(String, String)>> = RwLock::new(Vec::new());

fn name_them(things: &[Held]) {
    let titles = things.iter().map(|t| (t.name.clone(), t.title.clone()));
    *TITLES.write().unwrap_or_else(PoisonError::into_inner) = titles.collect();
}

/// What the thing of a pack's that's `name` is called.
pub fn title_of(name: &str) -> String {
    let titles = TITLES.read().unwrap_or_else(PoisonError::into_inner);
    let title = titles.iter().find(|t| t.0 == name).map(|t| t.1.clone());
    // (Of a pack that isn't there any more.)
    title.unwrap_or_else(|| name.rsplit(':').next().unwrap_or(name).replace('_', " "))
}

#[cfg(test)]
pub(crate) mod tests;
