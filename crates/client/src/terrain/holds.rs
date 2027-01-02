//! Changes between the world and constructs, held back to be shown whole.

use super::*;

/// How long a construct set down takes to glide into place (seconds).
pub const SETTLE_GLIDE: f64 = 0.25;
/// Longest a change is held back for the sections it touches (seconds).
pub(super) const HOLD_MAX: f64 = 1.0;

/// Bricks moving between the world and a construct (§6.2): the
/// construct's events, held back with the meshes of the sections the move
/// touched until all of those and it are meshed, then shown in one frame, so its
/// bricks are never drawn twice or not at all.
pub(super) struct Hold {
    /// Constructs whose events wait with it.
    pub ids: Set<u32>,
    /// Sections to be meshed before it's shown.
    pub waiting: Set<SectionPos>,
    /// Constructs that have yet to be meshed at all before it's shown.
    pub unmade: Set<u32>,
    /// Whether a construct broke up, or was made anew: it's shown till what
    /// there is instead can be.
    pub broke: bool,
    /// The sections' meshes so far, and the construct's events, in order.
    pub stash: Vec<TerrainEvent>,
    pub after: Vec<TerrainEvent>,
    /// Not shown before (a glide into place), and shown by then whatever.
    pub until: Instant,
    pub deadline: Instant,
}

impl Terrain {
    /// Hand on a construct's event, or hold it back with the rest of its
    /// held ones.
    pub(super) fn out(&mut self, event: TerrainEvent, emit: &mut impl FnMut(TerrainEvent)) {
        let held = event
            .construct()
            .and_then(|id| self.holds.iter().rposition(|h| h.ids.contains(&id)));
        match held {
            Some(i) => self.holds[i].after.push(event),
            None => emit(event),
        }
    }

    /// Hold construct `id`'s events back until the sections around
    /// `around` waiting to be meshed are, and at least `glide` seconds. Returns
    /// whether there's anything to hold them for.
    pub(super) fn hold(&mut self, id: u32, around: Option<WorldBox>, glide: f64) -> bool {
        let reach = light::REACH as i64 + MAX_BRICK_EXTENT as i64;
        let waiting: Set<SectionPos> = around
            .map(|b| {
                let (lo, hi) = (
                    SectionPos::containing(b.min - reach).0,
                    SectionPos::containing(b.max + reach).0,
                );
                self.unmeshed
                    .iter()
                    .chain(&self.meshing)
                    .copied()
                    .filter(|p| p.0.cmpge(lo).all() && p.0.cmple(hi).all())
                    .collect()
            })
            .unwrap_or_default();
        let held = self.holds.iter().any(|h| h.ids.contains(&id));
        if waiting.is_empty() && glide == 0.0 && !held {
            return false;
        }
        self.hold_for(id, waiting, glide);
        true
    }

    /// The same, for the sections `waiting`.
    pub(super) fn hold_for(&mut self, id: u32, waiting: Set<SectionPos>, glide: f64) {
        let now = Instant::now();
        // (Each is looked through for all that's told of constructs: with very
        // many, the last are shown together.)
        if self.holds.len() >= totals::HOLDS
            && let Some(last) = self.holds.last_mut()
        {
            last.ids.insert(id);
            last.waiting.extend(waiting);
            return;
        }
        self.holds.push(Hold {
            ids: Set::from_iter([id]),
            waiting,
            unmade: Set::default(),
            broke: false,
            stash: Vec::new(),
            after: Vec::new(),
            until: now + Duration::from_secs_f64(glide),
            deadline: now + Duration::from_secs_f64(glide) + self.hold_max,
        });
    }

    /// Changes waiting for the same section `pos` are shown together: its
    /// mesh has them all in it. (And those between them of the same
    /// constructs, whose events keep their order.)
    pub(super) fn join_holds(&mut self, pos: SectionPos) {
        self.join(|h| h.waiting.contains(&pos));
    }

    /// Those that came while one broke up are shown as it goes.
    pub(super) fn join_broken(&mut self) {
        let came = std::mem::take(&mut self.fresh);
        if self.holds.iter().any(|h| h.broke) {
            self.join(|h| h.broke || !h.ids.is_disjoint(&came));
            self.holds.iter_mut().for_each(|h| h.broke = false);
        }
    }

    fn join(&mut self, waits: impl Fn(&Hold) -> bool) {
        let Some(first) = self.holds.iter().position(&waits) else {
            return;
        };
        let last = self.holds.iter().rposition(&waits).expect("the first");
        let mut ids: Set<u32> = (self.holds.iter().filter(|h| waits(h)))
            .flat_map(|h| h.ids.iter().copied())
            .collect();
        // (One taken in may have others with it.)
        loop {
            let before = ids.len();
            for h in &self.holds[first..=last] {
                if !h.ids.is_disjoint(&ids) {
                    ids.extend(h.ids.iter().copied());
                }
            }
            if ids.len() == before {
                break;
            }
        }
        for i in (first + 1..=last).rev() {
            if self.holds[i].ids.is_disjoint(&ids) {
                continue;
            }
            // (The next one down that's joined has it added to its end.)
            let to = (first..i)
                .rfind(|&k| !self.holds[k].ids.is_disjoint(&ids))
                .expect("the first");
            let h = self.holds.remove(i);
            let into = &mut self.holds[to];
            into.ids.extend(h.ids);
            into.waiting.extend(h.waiting);
            into.unmade.extend(h.unmade);
            into.broke |= h.broke;
            into.stash.extend(h.stash);
            into.after.extend(h.after);
            into.until = into.until.max(h.until);
            into.deadline = into.deadline.max(h.deadline);
        }
    }

    /// Show what's been held long enough, in order.
    pub(super) fn release(&mut self, emit: &mut impl FnMut(TerrainEvent)) {
        let now = Instant::now();
        // Oldest first, and none past one still held for the same
        // construct.
        let mut blocked: Set<u32> = Set::default();
        let mut keep = Vec::new();
        for h in std::mem::take(&mut self.holds) {
            let waits = !h.waiting.is_empty() || !h.unmade.is_empty();
            let ready = (!waits && now >= h.until) || now >= h.deadline;
            if ready && h.ids.is_disjoint(&blocked) {
                self.look_whole = true;
                h.stash.into_iter().chain(h.after).for_each(&mut *emit);
            } else {
                blocked.extend(h.ids.iter().copied());
                keep.push(h);
            }
        }
        self.holds = keep;
    }
}
