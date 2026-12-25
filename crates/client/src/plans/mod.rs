//! The player's plans (docs/building.md §2): those kept in files, what was
//! copied last, and the vehicles that come with the game.
//!
//! Files are read and written by other threads, and so is whatever goes with
//! how big a plan is worked out: the game asks each frame what's come of it
//! ([`Library::update`]).

use std::sync::Arc;

use glam::I64Vec3;
use superbrick_common::craft::{Craft, ready};
use superbrick_common::plan::{Bill, Plan, clean_name};
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::survival::bag::Bag;
use superbrick_common::survival::trowel;
use superbrick_common::threads::OnceLock;

pub mod frame;
pub mod later;
pub mod model;
pub mod pictures;
#[cfg(test)]
mod samples;
pub mod store;

use later::Later;

/// The shapes there are, for all threads that work on plans.
pub fn shapes() -> &'static ShapeRegistry {
    static SHAPES: OnceLock<ShapeRegistry> = OnceLock::new();
    SHAPES.get_or_init(ShapeRegistry::builtin)
}

/// The trowel that something of so many pieces takes, if there's none as good
/// in `bag`.
pub fn trowel_for(bag: &Bag, pieces: usize) -> Option<String> {
    let lacks = trowel::best(bag).most < pieces;
    let name = trowel::for_job(pieces).filter(|_| lacks)?.name?;
    Some(crate::ui::inventory::display_name(name))
}

/// Where a plan in the library is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Copied last, and not kept.
    Copied,
    /// From a file, or on its way to one.
    Kept,
    /// Comes with the game: which of `craft::ready`.
    Ready(usize),
}

/// A plan, and what's known of it.
#[derive(Clone)]
pub struct Entry {
    /// Its own as long as the game runs.
    pub id: u64,
    pub source: Source,
    pub plan: Arc<Plan>,
    /// The file it's in, once it is.
    pub file: Option<String>,
    pub size: I64Vec3,
    pub bill: Arc<Bill>,
    /// What was in its file that there's nothing of here, in words.
    pub missing: Vec<String>,
    /// Why it can't be set down loose, if it can't.
    pub not_loose: Option<&'static str>,
}

impl Entry {
    fn new(source: Source, plan: Plan, file: Option<String>, missing: Vec<String>) -> Self {
        let reg = shapes();
        Self {
            id: 0,
            source,
            size: plan.size(reg),
            bill: Arc::new(Bill::of(reg, &plan.bricks)),
            not_loose: plan.not_loose(reg),
            plan: Arc::new(plan),
            file,
            missing,
        }
    }

    /// Whether it can be called something else: its file is written anew
    /// then, and what isn't known here would be lost.
    pub fn can_rename(&self) -> bool {
        self.source == Source::Kept && self.file.is_some() && self.missing.is_empty()
    }
}

/// What the files had: the plans, and those that couldn't be read, and why.
type Found = (Vec<Entry>, Vec<(String, String)>);

/// What's come of something asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// This one's in the library.
    Added(u64),
    /// Something went wrong.
    Failed(String),
}

#[derive(Default)]
pub struct Library {
    /// What was copied, those kept by name, and those that are ready.
    entries: Vec<Entry>,
    last: u64,
    reading: Option<Later<Found>>,
    is_read: bool,
    /// Files that are no plans we can read. They're left as they are.
    pub unread: Vec<(String, String)>,
    /// Plans to come, with their files' contents if they're to be kept.
    coming: Vec<Later<(Entry, Vec<u8>)>>,
    writing: Vec<(u64, Later<Result<String, String>>)>,
    deleting: Vec<Later<Result<(), String>>>,
}

fn found(files: Vec<store::Read>) -> Found {
    let (mut plans, mut unread) = (Vec::new(), Vec::new());
    for (name, bytes) in files {
        let plan = bytes.and_then(|b| Plan::read(&b, shapes()).map_err(|e| e.to_string()));
        match plan {
            Ok((plan, missing)) => {
                let entry = Entry::new(Source::Kept, plan, Some(name), missing.say());
                plans.push(entry);
            }
            Err(why) => {
                log::warn!("{name}: {why}");
                unread.push((name, why));
            }
        }
    }
    let all = ready::vehicles(shapes(), I64Vec3::ZERO).into_iter();
    plans.extend(all.enumerate().map(|(k, (name, bricks, cables, _))| {
        let craft = Craft::new(&bricks, &cables);
        let mut name = name.to_string();
        if let Some(first) = name.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        let plan = Plan::of_craft(shapes(), &name, true, &craft);
        Entry::new(Source::Ready(k), plan, None, Vec::new())
    }));
    (plans, unread)
}

impl Library {
    pub fn all(&self) -> &[Entry] {
        &self.entries
    }

    pub fn get(&self, id: u64) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// What was copied last.
    pub fn copied(&self) -> Option<&Entry> {
        self.entries.iter().find(|e| e.source == Source::Copied)
    }

    /// The ready-made vehicle `k`.
    pub fn ready(&self, k: usize) -> Option<&Entry> {
        self.entries.iter().find(|e| e.source == Source::Ready(k))
    }

    /// Whether they've been read.
    pub fn is_read(&self) -> bool {
        self.is_read
    }

    /// Whether something's still being written or worked out.
    pub fn is_busy(&self) -> bool {
        !self.is_read || !self.coming.is_empty() || !self.writing.is_empty()
    }

    /// Whether something that was given is still to be added.
    pub fn is_adding(&self) -> bool {
        !self.coming.is_empty()
    }

    /// Whether something's on its way in, like what was just copied.
    pub fn is_coming(&self) -> bool {
        !self.is_read || !self.coming.is_empty()
    }

    /// Have the files read, if they haven't been.
    pub fn read(&mut self) {
        if !self.is_read && self.reading.is_none() {
            self.reading = Some(store::read_all(found));
        }
    }

    /// Have `plan` be what was copied last.
    pub fn copy(&mut self, plan: Plan) {
        self.read();
        self.coming.push(Later::of("copy", move || {
            (
                Entry::new(Source::Copied, plan, None, Vec::new()),
                Vec::new(),
            )
        }));
    }

    /// Keep `plan` in a file of its own. `missing`: what couldn't be made of
    /// where it's from, in words.
    pub fn keep(&mut self, plan: Plan, missing: Vec<String>) {
        self.read();
        self.coming.push(Later::of("plan", move || {
            let bytes = plan.write(shapes());
            (Entry::new(Source::Kept, plan, None, missing), bytes)
        }));
    }

    /// Call plan `id` something else.
    pub fn rename(&mut self, id: u64, name: &str) {
        let name = clean_name(name);
        let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) else {
            return;
        };
        if !entry.can_rename() || entry.plan.name == name {
            return;
        }
        let mut plan = (*entry.plan).clone();
        plan.name = name;
        let before = entry.file.take();
        entry.plan = Arc::new(plan);
        // (As long as it has no file it's not renamed again.)
        let slug = store::slug(&entry.plan.name);
        let bytes = entry.plan.write(shapes());
        self.writing.push((id, store::keep(slug, bytes, before)));
        self.sort();
    }

    /// Delete plan `id` for good.
    pub fn delete(&mut self, id: u64) {
        let Some(k) = self.entries.iter().position(|e| e.id == id) else {
            return;
        };
        if let Some(file) = &self.entries[k].file {
            self.deleting.push(store::delete(file));
            self.entries.remove(k);
        }
    }

    fn sort(&mut self) {
        self.entries.sort_by_cached_key(|e| match e.source {
            Source::Copied => (0, 0, String::new()),
            Source::Kept => (1, 0, e.plan.name.to_lowercase()),
            Source::Ready(k) => (2, k, String::new()),
        });
    }

    fn add(&mut self, mut entry: Entry) -> u64 {
        self.last += 1;
        entry.id = self.last;
        self.entries.push(entry);
        self.last
    }

    /// Have it be read, with these as if they'd been in files.
    #[cfg(test)]
    pub fn fill(&mut self, plans: Vec<Plan>) {
        let kept = plans.into_iter().map(|plan| {
            let file = store::slug(&plan.name);
            Entry::new(Source::Kept, plan, Some(file), Vec::new())
        });
        for e in kept.chain(found(Vec::new()).0) {
            self.add(e);
        }
        self.sort();
        self.is_read = true;
    }

    /// See what's come of all that was asked for.
    pub fn update(&mut self) -> Vec<News> {
        let mut news = Vec::new();
        if let Some(reading) = &self.reading {
            let found = reading.take();
            if found.is_some() || reading.is_over() {
                let (entries, unread) = found.unwrap_or_default();
                for e in entries {
                    self.add(e);
                }
                self.unread = unread;
                self.sort();
                self.reading = None;
                self.is_read = true;
            }
        }
        // (Not before the files are read, or it might be among them.)
        while self.is_read && !self.coming.is_empty() {
            let Some((entry, bytes)) = self.coming[0].take() else {
                if self.coming[0].is_over() {
                    self.coming.remove(0);
                    news.push(News::Failed("that didn't work out".into()));
                    continue;
                }
                break;
            };
            self.coming.remove(0);
            let is_kept = entry.source == Source::Kept;
            if !is_kept {
                self.entries.retain(|e| e.source != Source::Copied);
            }
            let slug = store::slug(&entry.plan.name);
            let id = self.add(entry);
            if is_kept {
                self.writing.push((id, store::keep(slug, bytes, None)));
                news.push(News::Added(id));
            }
            self.sort();
        }
        let (mut written, mut failed) = (Vec::new(), Vec::new());
        self.writing.retain(|(id, later)| {
            match later.take() {
                Some(Ok(file)) => written.push((*id, file)),
                Some(Err(why)) => failed.push(why),
                None => return !later.is_over(),
            }
            false
        });
        for (id, file) in written {
            if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
                e.file = Some(file);
            }
        }
        news.extend((failed.into_iter()).map(|why| News::Failed(format!("not saved: {why}"))));
        self.deleting.retain(|later| match later.take() {
            Some(Ok(())) => false,
            Some(Err(why)) => {
                news.push(News::Failed(format!("not deleted: {why}")));
                false
            }
            None => !later.is_over(),
        });
        news
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trowel_it_takes_is_told_till_there_is_one() {
        let mut bag = Bag::default();
        assert_eq!(trowel_for(&bag, 16), None, "that's done by hand");
        assert_eq!(trowel_for(&bag, 17).as_deref(), Some("trowel"));
        assert_eq!(trowel_for(&bag, 2000).as_deref(), Some("steel trowel"));
        bag.parts.insert("steel_trowel".into(), 1);
        assert_eq!(trowel_for(&bag, 2000), None);
    }

    #[test]
    fn a_file_that_is_no_plan_is_told_of_and_the_rest_are_there() {
        let reg = shapes();
        let (_, bricks, cables, _) = ready::vehicles(reg, I64Vec3::ZERO).swap_remove(1);
        let plan = Plan::of(reg, "Mine", true, &bricks, &cables);
        let (all, unread) = found(vec![
            ("a.sbplan".into(), Ok(b"junk".to_vec())),
            ("b.sbplan".into(), Ok(plan.write(reg))),
            ("c.sbplan".into(), Err("too big".into())),
        ]);
        assert_eq!(all[0].plan.name, "Mine");
        assert_eq!(all[0].file.as_deref(), Some("b.sbplan"));
        assert_eq!(all[0].not_loose, None);
        assert_eq!(all.len(), 1 + ready::NAMES.len());
        assert_eq!(all[1].plan.name, "Hovercraft");
        let names: Vec<_> = unread.iter().map(|u| u.0.as_str()).collect();
        assert_eq!(names, ["a.sbplan", "c.sbplan"]);
    }
}
