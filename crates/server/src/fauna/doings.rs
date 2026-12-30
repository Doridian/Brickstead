//! What animals on four legs do about what they need (`needs.rs`): lie down
//! somewhere sensible, drink, creep up on something and run after it, and
//! play. As in `mind.rs`, the group makes up its mind (`plan_beast`,
//! `chase`) and each animal then does its part.
//!
//! Hunts are mostly for show: whoever's after something gives up when
//! they've all but got it. Only rabbits and squirrels are caught at times
//! (`catches`), without a mark on them: they're gone, and the hunter eats.

use brickstead_common::fauna::{Act, SPIN, Species};
use glam::DVec3;

use super::beasts::YAPPERS;
use super::kinds::Kind;
use super::mind::{act, catches, face, go, halt, hunts};
use super::way::{ahead, towards};
use super::{Fauna, Group, Hunt, Mode, Mood, Now, Peek, Spot, medium};
use crate::TICK_HZ;

/// As near (units) as `hunter` gets to `prey`.
fn misses(hunter: Species, prey: Species) -> f64 {
    (hunter.traits().long + prey.traits().long).max(32.0)
}

/// As near as it has to be to have it.
fn reaches(hunter: Species, prey: Species) -> f64 {
    0.5 * (hunter.traits().long + prey.traits().long) + 5.0
}

/// Whether there's something over one's head there.
fn covered(s: &Spot) -> bool {
    s.roof - s.ground < 700.0
}

impl Fauna {
    /// What a group on four legs does next, having nothing `pressing`, or
    /// that.
    pub(super) fn plan_beast(
        &mut self,
        g: &mut Group,
        lead: usize,
        at: DVec3,
        pressing: Option<Mood>,
        now: Now,
    ) {
        g.hunt = None;
        // (Lions roar.) A pack of coyotes is at it most from dusk on.
        let pack = g.species == Species::Coyote && g.members.len() >= YAPPERS;
        let dusk = pack && (0.74..0.95).contains(&now.day);
        let howls = g.species.ways().howls && (dusk || now.night());
        if howls
            && pressing.is_none()
            && g.mood != Mood::Howl
            && self.rng.chance(if dusk { 0.5 } else { 0.25 })
        {
            let long = if pack { (12.0, 20.0) } else { (7.0, 10.0) };
            let until = now.tick + self.rng.secs(long.0, long.1);
            g.turn_to(Mood::Howl, at, until);
            return;
        }
        if let Some(mood) = pressing {
            // They stay where they lie, if they're out of the wet there or
            // have looked for that already.
            let roofed = self.map.at(g.goal).is_some_and(|s| covered(&s));
            let goal =
                if (g.mood == mood || (g.mood.lies() && roofed)) && g.goal.distance(at) < 200.0 {
                    g.goal
                } else {
                    let far = if mood == Mood::Shelter { 1100.0 } else { 700.0 };
                    self.cover(g.species, at, far).unwrap_or(at)
                };
            g.turn_to(mood, goal, now.tick + self.rng.secs(15.0, 30.0));
            return;
        }
        let young = (g.members.iter())
            .filter_map(|m| self.slots.get(m))
            .any(|&i| self.animals[i].young);
        let rng = &mut self.rng;
        match g.needs.next(g.mood, young || g.species.ways().plays) {
            Mood::Drink => {
                if let Some((dry, water)) = self.bank(at, 700.0) {
                    let long = dry.distance(at) / g.species.traits().walk;
                    let until = now.tick + self.rng.secs(1.3 * long + 10.0, 1.3 * long + 18.0);
                    g.turn_to(Mood::Drink, dry, until);
                    g.water = water;
                    return;
                }
                // There's none about; there may be where they go next.
                g.needs.thirsty = 0.0;
            }
            Mood::Play => {
                g.turn_to(Mood::Play, at, now.tick + rng.secs(14.0, 28.0));
                return;
            }
            Mood::Rest => {
                g.turn_to(Mood::Rest, at, now.tick + rng.secs(10.0, 22.0));
                return;
            }
            Mood::Travel => {
                let far = g.species.ways().roams;
                let from = if at.distance(g.home) > 1700.0 {
                    g.home
                } else {
                    at
                };
                let open = |s: &Spot| s.water.is_none();
                if let Some(p) = self.somewhere(g.species, from, None, far, open) {
                    let long = 1.5 * p.distance(at) / g.species.traits().walk;
                    let until = now.tick + self.rng.secs(long, long + 3.0);
                    g.turn_to(Mood::Travel, p, until);
                    return;
                }
            }
            _ => {
                if now.tick >= g.hunts_at
                    && let Some(prey) = self.quarry(g.species, at)
                {
                    // (Cubs come along, but don't lead.)
                    if !self.animals[lead].young {
                        let until = now.tick + self.rng.secs(25.0, 40.0);
                        g.turn_to(Mood::Hunt, at, until);
                        g.hunt = Some(Hunt {
                            prey,
                            rush: false,
                            wins: false,
                            until,
                        });
                        return;
                    }
                }
            }
        }
        g.turn_to(Mood::Feed, at, now.tick + self.rng.secs(12.0, 26.0));
    }

    /// Something for `hunter` at `at` to go after.
    fn quarry(&self, hunter: Species, at: DVec3) -> Option<u16> {
        let far = hunter.ways().notices;
        (Species::ALL.into_iter())
            .filter(|&s| hunts(hunter, s) > 0.0)
            .flat_map(|s| self.peeks.near(s, at, far))
            .filter(|p| !p.pet)
            .filter(|p| p.mode == Mode::Foot || p.species == Species::Butterfly)
            .filter(|p| p.act != Act::Hide)
            .filter(|p| (p.at.y - at.y).abs() < 150.0)
            // (Those on the water are safe there, or up on something.)
            .filter(|p| {
                let low = |s: Spot| s.depth() < 5.0 && p.at.y < s.ground + 30.0;
                self.map.at(p.at).is_some_and(low)
            })
            .min_by(|a, b| (a.at.distance_squared(at)).total_cmp(&b.at.distance_squared(at)))
            .map(|p| p.id)
    }

    /// Those of the same group as `p`, and itself.
    fn group_of(&self, p: &Peek) -> impl Iterator<Item = &Peek> {
        let g = self.groups.get(&p.group);
        self.peers(g.map_or(&[], |g| &g.members))
    }

    /// The one of group `g` that has hold of `prey`, if one does.
    fn catcher(&self, g: &Group, prey: &Peek) -> Option<usize> {
        let near = reaches(g.species, prey.species);
        (g.members.iter())
            .filter_map(|m| self.slots.get(m).copied())
            .find(|&i| !self.animals[i].young && self.animals[i].at.distance(prey.at) < near)
    }

    /// How a hunt goes on, while there is one: up to it, after it, and home,
    /// mostly with nothing.
    pub(super) fn chase(&mut self, g: &mut Group, at: DVec3, now: Now) {
        let Some(mut h) = g.hunt else { return };
        let prey = (self.slots.get(&h.prey)).and_then(|&i| self.peeks.get(i).copied());
        let got = (prey.filter(|p| h.wins && p.id == h.prey && p.act != Act::Hide))
            .and_then(|p| self.catcher(g, &p));
        if let Some(i) = got
            && !self.caught.contains(&h.prey)
        {
            self.caught.push(h.prey);
            halt(&mut self.animals[i]);
            let long = self.rng.secs(8.0, 14.0);
            act(&mut self.animals[i], Act::Eat, now, long);
            g.turn_to(Mood::Rest, at, now.tick + long);
            g.hunt = None;
            g.needs.hungry = 0.0;
            g.hunts_at = now.tick + self.rng.secs(150.0, 300.0);
            return;
        }
        let over = match &prey {
            Some(p) if p.id == h.prey => {
                let d = p.at.distance(at);
                let fear = hunts(g.species, p.species);
                // Seen, or near enough.
                if !h.rush && (d < 0.55 * fear || p.act == Act::Flee) && d < 1.5 * fear {
                    h.rush = true;
                    let long = g.species.ways().sprint.0;
                    h.until = now.tick + self.rng.secs(long.0, long.1);
                    h.wins = !self.animals[self.slots[&p.id]].young
                        && self.rng.chance(catches(g.species, p.species));
                }
                let flies = p.species == Species::Butterfly;
                let away = p.mode != Mode::Foot && !flies;
                let wet = self.map.at(p.at).is_none_or(|s| s.depth() > 5.0);
                // (Down its hole.)
                let hidden = p.act == Act::Hide;
                away || wet
                    || hidden
                    || d > 1.3 * g.species.ways().notices
                    || (h.rush
                        && !h.wins
                        && (self.group_of(p))
                            .any(|o| o.at.distance(at) < misses(g.species, p.species)))
            }
            _ => true,
        };
        g.hunt = Some(h);
        if over || now.tick >= h.until {
            let ran = h.rush;
            // They sit down to get their breath back, and leave it at that.
            let long = g.species.ways().sprint.1;
            g.turn_to(Mood::Rest, at, now.tick + self.rng.secs(long.0, long.1));
            g.hunt = None;
            g.needs.hungry *= 0.3;
            g.hunts_at = now.tick + self.rng.secs(60.0, 150.0);
            if ran && (g.species == Species::Wolf || g.species.big_cat()) {
                self.leavings(at, now);
            }
        }
    }

    /// Somewhere dry and out of the way near `at`: under a tree, for
    /// choice, or a roof.
    pub(super) fn cover(&mut self, species: Species, at: DVec3, far: f64) -> Option<DVec3> {
        // As far from the trunk as lets it turn round.
        let nose = species.body(Act::Idle, false).map_or(0.0, |b| b.nose);
        let off = (22.0 + species.traits().long).max(14.0 + nose);
        let near = |p: DVec3| p.distance_squared(at);
        let mut trunks: Vec<DVec3> = (self.map.near(at, 1))
            .flat_map(|t| t.trunks.iter().map(|t| t.0.as_dvec3()))
            .filter(|&p| near(p) < far * far)
            .collect();
        trunks.sort_unstable_by(|a, b| near(*a).total_cmp(&near(*b)));
        trunks.truncate(6);
        let by = |foot: DVec3| (0..4).map(move |k| foot + ahead(k as f64 * 1.571) * off);
        let mut all: Vec<DVec3> = trunks.into_iter().flat_map(by).collect();
        for _ in 0..16 {
            all.push(at + self.rng.way() * far * self.rng.unit());
        }
        let m = medium(species);
        let shy = species.traits().shy;
        (all.into_iter())
            .filter(|p| !self.watchers.iter().any(|w| w.feet.distance(*p) < shy))
            .filter_map(|p| Some((p, self.map.at(p)?)))
            .filter(|(_, s)| m.holds(s) && s.water.is_none() && covered(s))
            .filter(|(_, s)| (s.ground - at.y).abs() < 120.0)
            .map(|(p, s)| p.with_y(s.ground))
            .min_by(|a, b| near(*a).total_cmp(&near(*b)))
    }

    /// Where animal `i` lies when its group lies down: round the first of
    /// them, not on anyone, and under cover if they want that.
    fn bed(&self, i: usize, g: &Group) -> DVec3 {
        let a = &self.animals[i];
        if a.rank == 0 {
            return g.goal;
        }
        let long = a.species.traits().long;
        let m = medium(a.species);
        let others: Vec<DVec3> = (g.members.iter().take(a.rank as usize))
            .filter_map(|m| self.peeks.get(*self.slots.get(m)?))
            .map(|p| p.at)
            .collect();
        let round = if a.young { 1.5 } else { 2.0 } * long;
        let spots = |rings: &'static [f64]| {
            rings.iter().flat_map(move |r| {
                (0..12).map(move |k| {
                    g.goal + ahead((2 * a.rank as u32 + k) as f64 * 0.524) * r * round
                })
            })
        };
        // (Further off if that's still under the same tree.)
        const BY: &[f64] = &[1.0, 1.35, 1.7];
        const UNDER: &[f64] = &[1.0, 1.35, 1.7, 2.2, 2.8];
        // (With room to turn round, if there's such a place.)
        let look = super::Look::new(&self.map, g.goal.y);
        let body = a.body();
        let room = |p: &DVec3| (body.as_ref()).is_none_or(|b| super::body::roomy(&look, b, *p));
        let good = |p: &DVec3, dry: bool| {
            let fits = |s: Spot| m.holds(&s) && s.depth() <= 0.0 && (!dry || covered(&s));
            self.map.at(*p).is_some_and(fits)
                && !others.iter().any(|o| o.distance(*p) < 0.7 * round)
        };
        let dry = self.map.at(g.goal).is_some_and(|s| covered(&s));
        (spots(UNDER).find(|p| dry && good(p, true) && room(p)))
            .or_else(|| spots(UNDER).find(|p| dry && good(p, true)))
            .or_else(|| spots(BY).find(|p| good(p, false) && room(p)))
            .or_else(|| spots(BY).find(|p| good(p, false)))
            .unwrap_or(a.at)
    }

    /// Down, close to each other: to rest, to sleep, or till it stops
    /// raining.
    pub(super) fn lie_down(&mut self, i: usize, g: &Group, now: Now) {
        let a = &self.animals[i];
        let (rank, long, at) = (a.rank as usize, a.species.traits().long, a.at);
        let mut down = matches!(a.act, Act::Sit | Act::Sleep | Act::Huddle | Act::Wash);
        // Sat down short of the tree, by whoever was in the way: up again,
        // if there's still room under it.
        let dry = |p: DVec3| self.map.at(p).is_some_and(|s| covered(&s));
        if down && g.mood == Mood::Shelter && now.tick >= a.until && !dry(at) {
            down = !dry(self.bed(i, g));
        }
        // Once it's down it stays there.
        if !(down && at.distance(g.goal) < 5.0 * long + 40.0) && a.stuck < 20 {
            // (Where that is, is thought about on setting off, and now and
            // then.)
            let own = match a.aim {
                Some(aim) if !self.rng.chance(0.2) => aim,
                _ => self.bed(i, g),
            };
            let a = &mut self.animals[i];
            if (own - at).with_y(0.0).length() > 10.0 {
                a.act = Act::Idle;
                let pace = if g.mood == Mood::Shelter { 1.8 } else { 0.8 };
                go(a, own, pace * a.species.traits().walk);
                return;
            }
        }
        let a = &mut self.animals[i];
        if down && now.tick < a.until {
            // (Up again for the rain, though, or to shut its eyes.)
            let wet = g.mood == Mood::Shelter && a.act == Act::Sleep;
            if !wet {
                return;
            }
        }
        halt(a);
        let grown = (g.members.iter())
            .filter_map(|m| self.slots.get(m))
            .filter(|&&i| !self.animals[i].young)
            .count();
        let (what, long) = match g.mood {
            // First it only sits, everyone for as long as they like.
            _ if !down => (Act::Sit, (1.5, 7.0)),
            // In a pack or a herd one by turns stays up.
            Mood::Sleep if grown > 2 && (now.tick / 1200) as usize % grown == rank => {
                (Act::Sit, (6.0, 12.0))
            }
            Mood::Sleep => (Act::Sleep, (15.0, 40.0)),
            Mood::Shelter if self.rng.chance(0.75) => (Act::Huddle, (6.0, 15.0)),
            _ if self.rng.chance(0.3) => (Act::Wash, (3.0, 6.0)),
            _ => (Act::Sit, (5.0, 14.0)),
        };
        let long = self.rng.secs(long.0, long.1);
        act(&mut self.animals[i], what, now, long);
    }

    /// Side by side along the water, heads down.
    pub(super) fn drink(&mut self, i: usize, g: &Group, now: Now) {
        use Species::*;
        let a = &self.animals[i];
        let (at, species) = (a.at, a.species);
        let t = species.traits();
        let out = (g.water - g.goal).with_y(0.0).normalize_or(DVec3::X);
        // The first in the middle, the others by turns left and right.
        let k = a.rank.div_ceil(2) as f64 * if a.rank.is_multiple_of(2) { 1.0 } else { -1.0 };
        let own = g.goal + out.cross(DVec3::Y) * k * (1.9 * t.long + 6.0);
        // Up to where it's wet.
        let mut edge = own;
        for r in -8..=8 {
            let p = own + out * 10.0 * r as f64;
            match self.map.at(p) {
                Some(s) if s.water.is_none() => edge = p,
                _ if r > -8 => break,
                _ => {}
            }
        }
        // (Its head reaches over it.)
        let edge = edge - out * 0.45 * t.long;
        let a = &mut self.animals[i];
        if (edge - at).with_y(0.0).length() > 14.0 && a.stuck < 20 {
            if a.aim.is_none_or(|p| p.distance(edge) > 20.0) || a.act != Act::Idle {
                a.act = Act::Idle;
                go(a, edge, t.walk);
            }
            return;
        }
        face(a, at + out);
        if now.tick < a.until {
            return;
        }
        let what = match species {
            Raccoon => [Act::Wash, Act::Wash, Act::Drink, Act::Alert],
            Bear => [Act::Swat, Act::Swat, Act::Drink, Act::Alert],
            _ => [Act::Drink, Act::Drink, Act::Drink, Act::Alert],
        };
        let what = what[self.rng.below(4)];
        let long = if what == Act::Alert {
            (1.0, 2.5)
        } else {
            (3.0, 6.0)
        };
        let long = self.rng.secs(long.0, long.1);
        act(a, what, now, long);
    }

    /// Up to it low and slow, stopping now and then; then all after it. A
    /// pack spreads out.
    pub(super) fn hunt(&mut self, i: usize, g: &Group, now: Now) {
        let prey = g.hunt.and_then(|h| Some((h, *self.slots.get(&h.prey)?)));
        let Some((h, mut p)) = prey.and_then(|(h, k)| Some((h, *self.peeks.get(k)?))) else {
            return;
        };
        let a = &self.animals[i];
        if h.rush && !h.wins {
            // After whichever of them's nearest by now, not over it.
            let family = self.group_of(&p);
            let off = |o: &&Peek| o.at.distance_squared(a.at);
            let near = family.min_by(|x, y| off(x).total_cmp(&off(y)));
            p = near.copied().unwrap_or(p);
        }
        let (at, rank, id) = (a.at, a.rank as f64, a.id as u64);
        let t = a.species.traits();
        if a.young {
            self.trail(i, g);
            return;
        }
        let d = (p.at - at).with_y(0.0);
        let far = d.length();
        let small = p.species.traits().tall < 20.0;
        let miss = misses(a.species, p.species);
        let a = &mut self.animals[i];
        if h.rush && h.wins {
            // Right at where it'll be, and faster than it.
            a.act = Act::Idle;
            let lead = (far / t.run).min(0.4);
            go(
                a,
                p.at + ahead(p.yaw) * p.speed * lead,
                1.3 * t.run.max(p.speed),
            );
            return;
        }
        if h.rush {
            if small && far < 60.0 && far > miss {
                // A jump, and it's gone.
                face(a, p.at);
                a.aim = Some(at + d.normalize_or_zero() * (far - 0.7 * miss).max(4.0));
                a.pace = t.run;
                act(a, Act::Pounce, now, 17);
                return;
            }
            a.act = Act::Idle;
            if far < miss {
                // It's run right at them: out of its way.
                go(a, at - d.normalize_or_zero() * 60.0, 0.6 * t.run);
                return;
            }
            if far < 1.5 * miss {
                face(a, p.at);
                return;
            }
            // Never quite up to it, however slow it is.
            let side = d.normalize_or_zero().cross(DVec3::Y) * a.side * 22.0 * rank;
            let to = p.at + side - d.normalize_or_zero() * miss;
            let pace = p.speed + 1.5 * (far - 2.0 * miss);
            go(a, to, pace.clamp(0.5 * t.walk, 0.97 * t.run));
            return;
        }
        a.act = Act::Stalk;
        // Still for a moment, each at another time.
        if (now.tick / 45 + id).is_multiple_of(4) {
            face(a, p.at);
            return;
        }
        let round = (0.5 * rank.min(3.0) * a.side).clamp(-1.2, 1.2);
        let from = ahead(towards(-d) + round);
        let to = p.at + from * 0.8 * far;
        // In no hurry about it while it's far off.
        go(a, to, t.walk * if far > 250.0 { 1.0 } else { 0.75 });
    }

    /// A game: two and two, one after the other, over and over; by itself,
    /// with whatever there is.
    pub(super) fn play(&mut self, i: usize, g: &Group, now: Now) {
        let a = &self.animals[i];
        let (at, id, young) = (a.at, a.id, a.young);
        let t = a.species.traits();
        // Among grown ones it's only the young who play.
        let peek = |m: &u16| self.peeks.get(*self.slots.get(m)?).copied();
        let all: Vec<Peek> = (g.members.iter())
            .filter_map(peek)
            .filter(|p| p.young == young)
            .collect();
        let me = all.iter().position(|p| p.id == id).unwrap_or(0);
        // (Who's left over joins the pair before.)
        let other = all.get(me ^ 1).or(all.get(me.wrapping_sub(1))).copied();
        // Round the grown one, or where they began.
        let lead = g.members.first().and_then(peek).filter(|_| young);
        let mid = lead.map_or(g.goal, |p| p.at);
        let small = if young { 0.5 } else { 1.0 };
        let reach = small * t.long;
        // By turns, the other after the one.
        let (round, beat) = ((now.tick / 120), now.tick % 120);
        let after = (round + me as u64).is_multiple_of(2);
        let far = other.map_or(0.0, |o| o.at.distance(at));
        let a = &mut self.animals[i];
        let Some(o) = other else {
            // A leaf, its own tail, nothing at all.
            let what = self.rng.below(7);
            let hoofed = a.species.hoofed();
            let on = at + self.rng.way() * 3.0 * reach;
            match what {
                0 => act(a, Act::Swat, now, 40),
                1 => act(a, Act::Roll, now, 50),
                2 => {
                    face(a, on);
                    act(a, Act::Bow, now, 25);
                }
                3 if hoofed => act(a, Act::Hop, now, 45),
                3 => act(a, Act::Spin, now, spins()),
                4 => act(a, Act::Hop, now, 45),
                _ if at.distance(mid) > 120.0 => {
                    a.act = Act::Idle;
                    go(a, mid, 0.5 * t.run);
                    a.until = now.tick + 20;
                }
                _ => {
                    a.aim = Some(on);
                    a.pace = 0.5 * t.run;
                    act(a, Act::Pounce, now, 17);
                }
            }
            return;
        };
        // Every other time a pair don't run from each other, but box.
        let boxes = (round / 2) % 2 == 1 && all.len() > me ^ 1;
        if boxes && (25..105).contains(&beat) {
            face(a, o.at);
            if far < 1.5 * reach + 8.0 {
                halt(a);
                act(a, Act::Spar, now, 8);
            } else {
                a.act = Act::Idle;
                go(a, o.at, 0.5 * t.run);
            }
            return;
        }
        if after {
            if beat < 25 && far < 200.0 {
                // Come on, then!
                face(a, o.at);
                act(a, Act::Bow, now, 20);
            } else if far < 2.6 * reach + 10.0 {
                face(a, o.at);
                a.aim = Some(at + (o.at - at).with_y(0.0) * 0.4);
                a.pace = 0.5 * t.run;
                act(a, Act::Pounce, now, 17);
            } else {
                a.act = Act::Idle;
                go(a, o.at, 0.62 * t.run);
            }
        } else if o.act == Act::Pounce && far < 3.0 * reach + 12.0 {
            // Got!
            halt(a);
            act(a, Act::Roll, now, 45);
        } else if beat < 25 {
            // Off in a moment.
            face(a, o.at);
            a.act = Act::Alert;
        } else {
            // Round and round.
            let turn = towards((at - mid).with_y(0.0)) + 0.9 * a.side;
            a.act = Act::Idle;
            go(a, mid + ahead(turn) * (4.0 * reach + 30.0), 0.55 * t.run);
        }
    }
}

/// How many ticks one's after its own tail.
pub(super) fn spins() -> u64 {
    (SPIN * TICK_HZ as f64) as u64
}
