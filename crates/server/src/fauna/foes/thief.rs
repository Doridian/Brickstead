//! The snatchbox of the stores: a carton among cartons, on four little legs.
//! It doesn't hurt anybody. While it's looked at it's only a carton; while
//! it isn't it comes nearer, and whoever's close it jumps at, lid rattling
//! first, and takes some of what they've most of. Then it makes off with
//! that, and has to stop for breath now and then. Who beats it has it all
//! back. (What it took the server sees to: `crate::foes`.)

use super::*;

/// How long (ticks) its lid rattles before it snatches, and how near that
/// is (units).
const RATTLES: u64 = 24;
const ARMS: f64 = 62.0;
/// It goes on though it's seen from this near (units).
const DARES: f64 = 90.0;
/// How long (ticks) it runs at a time, and is out of breath after that.
const RUNS: (f64, f64) = (3.5, 5.0);
const BREATH: u64 = 2 * TICK_HZ as u64;
/// It's gone with what it has this long (ticks) after it took that, once it's
/// so far (units) from everybody, or nobody sees it.
const KEEPS: u64 = 40 * TICK_HZ as u64;
const AWAY: f64 = 1500.0;

impl Fauna {
    /// Nearer while nobody looks; and then at their bag.
    pub(super) fn snatchbox(&mut self, i: usize, g: &mut Group, w: &Watcher, now: Now) {
        if self.rests(i, now) {
            return;
        }
        let a = &self.animals[i];
        let far = (w.feet - a.at).with_y(0.0).length();
        let level = (w.feet.y - a.at.y).abs() < ways::HIGH_UP;
        if level && far < 400.0 {
            g.reaches(now);
        }
        let near = level && far < ARMS && self.in_sight(a.species, a.at, w);
        if near && self.is_ready(i, now) {
            self.wind_up(i, Blow::Snatch, w.feet, RATTLES, now);
            self.ready(i, now, (2.5, 3.5));
            return;
        }
        if near || far > DARES && self.looked_at(&self.animals[i]) {
            self.only_a_carton(i, now);
            return;
        }
        let a = &mut self.animals[i];
        a.act = Act::Stalk;
        go(a, w.feet, a.species.traits().run);
    }

    /// It sits there, shut.
    pub(super) fn only_a_carton(&mut self, i: usize, now: Now) {
        self.stands_still(i, now);
        self.animals[i].act = Act::Curl;
    }

    /// Its jump comes down: whoever's there is the lighter for it.
    pub(super) fn snatches(&mut self, i: usize, now: Now) {
        let a = &mut self.animals[i];
        act(a, Act::Strike, now, 12);
        halt(a);
        let (id, at) = (a.id, a.at + way::ahead(a.yaw) * 24.0);
        let near = |w: &&Watcher| {
            let d = w.feet - at;
            w.prey && d.with_y(0.0).length() < 40.0 && d.y.abs() < ways::HIGH_UP
        };
        if let Some(w) = self.watchers.iter().find(near) {
            let client = w.client;
            self.foes.deeds.push(Deed::Snatches { client, by: id });
        }
    }

    /// Foe `id` has got so much of a colour off somebody; or there was
    /// nothing to be had, and it leaves them alone for a while.
    pub(crate) fn has_snatched(&mut self, id: u16, what: Option<(u16, u32)>, now: Now) {
        let Some(&i) = self.slots.get(&id) else {
            return;
        };
        self.changes += 1;
        let (rev, runs) = (self.changes, self.rng.secs(RUNS.0, RUNS.1));
        let a = &mut self.animals[i];
        let Some(f) = &mut a.fight else { return };
        if what.is_some() {
            (f.took, f.since, f.ready) = (what, now.tick, now.tick + runs);
            // (It shows: there are bricks sticking out of it.)
            (a.variant, a.rev) = (1, rev);
            return;
        }
        if let Some(g) = self.groups.get_mut(&a.group) {
            (g.after, g.until) = (None, 0);
            g.calm_until = now.tick + self.rng.secs(LETS_BE.0, LETS_BE.1);
        }
    }

    /// Whether `i` has something, and makes off with it: away from whoever's
    /// nearest, till it's out of breath, or out of sight for good.
    pub(super) fn makes_off(&mut self, i: usize, now: Now) -> bool {
        let Some(f) = self.animals[i].fight.as_ref().filter(|f| f.took.is_some()) else {
            return false;
        };
        let (since, out) = (f.since, now.tick >= f.ready);
        if self.rests(i, now) {
            return true;
        }
        let at = self.animals[i].at;
        let nearest = (self.watchers.iter()).min_by_key(|w| w.feet.distance_squared(at) as i64);
        let Some(w) = nearest.cloned() else {
            return true;
        };
        let far = w.feet.distance(at);
        let seen = self
            .watchers
            .iter()
            .any(|w| w.feet.distance(at) < AWAY && self.in_sight(Species::Snatchbox, at, w));
        if !seen && now.tick > since + KEEPS {
            // (`foes_tick` takes it away: there's nobody to see it.)
            if let Some(f) = &mut self.animals[i].fight {
                f.gone = Some(now.tick);
            }
            return true;
        }
        if out {
            let runs = self.rng.secs(RUNS.0, RUNS.1);
            self.is_spent(i, now.tick + BREATH, now);
            if let Some(f) = &mut self.animals[i].fight {
                f.ready = now.tick + BREATH + runs;
            }
            return true;
        }
        let a = &self.animals[i];
        if a.aim.is_some() && a.stuck < 20 && a.act == Act::Flee {
            return true;
        }
        let away = (at - w.feet).with_y(0.0).normalize_or(DVec3::X);
        let to = self.somewhere(Species::Snatchbox, at, Some(away), (250.0, 500.0), |_| true);
        let a = &mut self.animals[i];
        match to {
            Some(to) if far < AWAY => {
                a.act = Act::Flee;
                go(a, to, a.species.traits().run);
            }
            _ => {
                halt(a);
                a.act = Act::Curl;
            }
        }
        true
    }
}
