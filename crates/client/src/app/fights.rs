//! What's seen and heard of shots and foes' blows, the flash and flying chips,
//! the bricks they crack and break, and what they throw. All of it follows
//! from what the server tells everybody near (`fauna::Blows`).

use brickstead_common::fauna::{Blow, Blows, BoltKind, How, On};
use brickstead_common::shape::Colour;
use glam::DVec3;

use super::App;
use crate::cracks::Cracks;
use crate::sound::Sound;
use crate::tools::struck;

/// So many sounds of theirs begin in a frame, the nearest.
const HEARD: usize = 6;
/// How far off (units) the ground's felt to shake.
const SHAKES: f64 = 900.0;

/// Seconds that goes on.
const SHAKEN: f64 = 0.45;

#[derive(Default)]
pub(super) struct Fights {
    pub cracks: Cracks,
    /// How hard the ground shakes yet.
    shake: f64,
}

impl Fights {
    /// How hard, 0 to 1, as `App::shaken` has it.
    pub fn shake(&self) -> f64 {
        self.shake
    }
}

impl App {
    /// What the last frame's blows do, and what those before go on doing.
    pub(super) fn show_fights(&mut self, dt: f64) {
        self.show_bolts(dt);
        self.show_shots();
        let Blows { fell, gave } = self.session.take_blows();
        let eye = self.camera.pos;
        let mut heard: Vec<(Sound, DVec3)> = Vec::new();
        for blow in &fell {
            if let Some(id) = blow.by {
                self.animals.lands(id, blow.how);
            }
            if let (How::Burst(kind), On::Bricks) = (blow.how, blow.on)
                && self.animals.thrown.burst(kind, blow.at())
            {
                self.bursts(kind, blow.at(), &mut heard);
            }
            let colour = self.falls_on(blow);
            self.particles.struck(blow, colour);
            heard.extend(sounds(blow, colour).into_iter().map(|s| (s, blow.at())));
            let near = 1.0 - blow.at().distance(eye) / SHAKES;
            let hard = match blow.how {
                How::Stomp | How::Burst(BoltKind::Boulder) => 0.9,
                How::Club => 0.35,
                _ => 0.0,
            };
            self.fights.shake = self.fights.shake.max(hard * near);
        }
        for given in &gave {
            let mut many = 0;
            for (at, colour) in given.bricks() {
                self.particles.gives(at, colour);
                many += 1;
            }
            let size = (0.3 + 0.1 * many as f32).min(1.0);
            heard.push((Sound::Break { size }, given.at()));
            if many > 5 {
                heard.push((Sound::Rockfall, given.at()));
            }
        }
        heard.sort_by(|a, b| {
            let far = |s: &(Sound, DVec3)| s.1.distance_squared(eye);
            far(a).total_cmp(&far(b))
        });
        for (sound, at) in heard.into_iter().take(HEARD) {
            self.audio.play_at(sound, at);
        }
        self.fights.shake = (self.fights.shake - dt / SHAKEN).max(0.0);
        if let Some(terrain) = self.session.terrain() {
            self.fights.cracks.step(dt, terrain, !gave.is_empty());
        }
    }

    fn show_shots(&mut self) {
        use brickstead_common::colour::COLOURS;
        use brickstead_common::protocol::Impact;
        let mut shots = std::mem::take(&mut self.session.shots);
        for shot in shots.drain(..) {
            let crate::session::Shot {
                who,
                from,
                to,
                hit,
                of,
            } = shot;
            let dir = (to - from).normalize_or_zero();
            if let Some(thing) = of {
                // (Then what flew here ended here, too, and was seen to.)
                if self.bolts.end(who, thing, to) && hit != Impact::Air {
                    self.bolt_ends(thing, to, dir);
                }
            } else if let Some(id) = who {
                let sound = if from.distance(self.camera.pos) > 1250. {
                    Sound::RifleFar
                } else {
                    Sound::RifleShot
                };
                self.audio.play_at(sound, from);
                let muzzle = self
                    .figures
                    .get(&id)
                    .and_then(|f| f.muzzle())
                    .unwrap_or(from + dir * 32.);
                self.particles.tracer(muzzle, to);
            } else if self.view != super::aim::View::First
                && !self.fly.gear.rifle.aiming()
                && let Some(muzzle) = self
                    .figures
                    .get(&super::OWN_FIGURE)
                    .and_then(|f| f.muzzle())
            {
                self.particles.tracer(muzzle, to);
            }
            let colour = match hit {
                Impact::Brick { colour, strength } => {
                    if strength.is_finite()
                        && strength > 0.
                        && let Some(t) = self.session.terrain()
                    {
                        self.fights.cracks.strike(
                            t,
                            to + dir * 0.1,
                            strength,
                            brickstead_common::rules::Crashes::Everything,
                        );
                    }
                    colour
                }
                Impact::Construct(colour) => colour,
                Impact::Air => continue,
                Impact::Foe | Impact::Player => brickstead_common::colour::DARK_GREY.0,
            };
            if of.is_none() && (colour as usize) < COLOURS.len() {
                self.particles.impact(to, dir, colour);
            }
        }
        self.session.shots = shots;
    }

    /// What packs' things fire.
    fn show_bolts(&mut self, dt: f64) {
        for end in self.bolts.step(dt, self.session.terrain()) {
            self.bolt_ends(end.thing, end.at, end.dir);
        }
        let mut fired = std::mem::take(&mut self.session.fired);
        for f in fired.drain(..) {
            let Some(held) = self.packs.things.get(f.thing as usize) else {
                continue;
            };
            let muzzle = self.figures.get(&f.who).and_then(|f| f.muzzle());
            // (They may be seen elsewhere than they are.)
            let near = muzzle.filter(|m| m.distance(f.from) < 100.0);
            let muzzle = near.unwrap_or(f.from + f.dir * 30.0);
            (self.bolts).add(Some(f.who), (f.thing, held), muzzle, (f.from, f.dir));
            self.leaves(held.clone(), muzzle, f.dir, Some(f.from));
        }
        self.session.fired = fired;
        for (which, at) in self.session.made.drain(..) {
            if let Some(sound) = self.packs.sounds.get(which as usize) {
                self.audio.play_given(sound, &self.packs.files, Some(at));
            }
        }
    }

    /// A bolt of `held` leaves `muzzle`: heard at `at`, or else by who fires.
    fn leaves(
        &mut self,
        held: std::sync::Arc<brickstead_common::pack::Held>,
        muzzle: DVec3,
        dir: DVec3,
        at: Option<DVec3>,
    ) {
        let Some(fires) = &held.fires else { return };
        self.particles.fizzes(muzzle, dir, fires.bolt.colour);
        if let Some(sound) = &fires.sound {
            self.audio.play_given(sound, &self.packs.files, at);
        }
    }

    /// What the player's own has fired, and how it is.
    fn fire_bolts(&mut self) {
        for thing in self.session.spent.drain(..) {
            self.fly.gear.blaster.spent(thing);
        }
        if std::mem::take(&mut self.fly.gear.blaster.steams)
            && let Some(steam) = self.fly.gear.blaster.steam()
        {
            self.audio.play_given(steam, &self.packs.files, None);
        }
        let shots = std::mem::take(&mut self.fly.gear.blaster.shots);
        let Some((thing, held)) = self.fly.gear.blaster.held().cloned() else {
            return;
        };
        let eye = self.camera.pos;
        let first = self.view == super::aim::View::First;
        for dir in shots {
            self.session.shoot(dir);
            let own = self.figures.get(&super::OWN_FIGURE);
            let muzzle = match first {
                true => self.fly.gear.blaster.muzzle(&self.view_camera()),
                false => own.and_then(|f| f.muzzle()),
            };
            let muzzle = muzzle.unwrap_or(eye + dir * 30.0);
            (self.bolts).add(None, (thing, &held), muzzle, (eye, dir));
            self.leaves(held.clone(), muzzle, dir, None);
        }
    }

    /// The packs the server has, as far as they've come, and what the player's
    /// fired of them.
    pub(super) fn hear_packs(&mut self) {
        let first = self.tool_parts + crate::tools::show::given();
        let draw = self.renderer.as_mut().map(|r| (r, first));
        if self.packs.step(&mut self.session, draw) {
            self.audio.forget_given();
            self.fly.gear.blaster.forget();
            self.bolts.clear();
        }
        self.fire_bolts();
    }

    /// A bolt of the packs' `thing` ends at `at`.
    fn bolt_ends(&mut self, thing: u8, at: DVec3, dir: DVec3) {
        let held = self.packs.things.get(thing as usize).cloned();
        let Some(fires) = held.as_ref().and_then(|h| h.fires.as_ref()) else {
            return;
        };
        (self.particles).bolt_ends(fires.hits.shows, at, dir, fires.bolt.colour);
        if let Some(sound) = &fires.hits.sound {
            self.audio.play_given(sound, &self.packs.files, Some(at));
        }
    }

    /// Something thrown bursts at `at`.
    pub(super) fn bursts(&mut self, kind: BoltKind, at: DVec3, heard: &mut Vec<(Sound, DVec3)>) {
        self.particles.bursts(kind, at);
        heard.push((crate::animals::burst_of(kind), at));
    }

    /// The colour of the bricks `blow` falls on, which crack if it's to break
    /// them.
    fn falls_on(&mut self, blow: &Blow) -> Option<u16> {
        let terrain = self.session.terrain().filter(|_| blow.on == On::Bricks)?;
        if blow.strength > 0.0 {
            let what = self.session.rules().ravages;
            let cracks = &mut self.fights.cracks;
            return cracks.strike(terrain, blow.at(), blow.strength, what);
        }
        let over = blow.at() + DVec3::Y * 20.0;
        let under = terrain.raycast_firm(over, DVec3::NEG_Y, 50.0);
        under.map(|u| u.0.kind.colour.0)
    }
}

/// What's heard of a blow besides whoever strikes it (`Animals::step`), and
/// what bursts.
fn sounds(blow: &Blow, colour: Option<u16>) -> Option<Sound> {
    match (blow.on, blow.how) {
        (On::Vehicle, _) => Some(Sound::IronHit),
        (On::Body, How::Rake) => Some(Sound::Scrape),
        (On::Body, How::Roll | How::Club) => Some(Sound::PawHit),
        (On::Body, How::Burst(_)) => Some(Sound::Pat),
        (On::Body, _) => None,
        (On::Bricks, How::Club | How::Burst(BoltKind::Ember)) if blow.strength > 0.0 => {
            // (On nothing it's only the burst.)
            let what = struck(Colour(colour?));
            Some(what.map_or(Sound::Glance, Sound::Pick))
        }
        (On::Bricks, How::Stomp) => Some(Sound::Rockfall),
        (On::Bricks, How::Burst(BoltKind::Boulder)) => Some(Sound::Slam),
        (On::Bricks, _) => None,
    }
}
