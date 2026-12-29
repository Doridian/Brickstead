//! Dev aid (docs/development.md): a wall, and foes that go for somebody
//! behind it, for looking at and measuring what their blows are like.
//! `BRICKSTEAD_FOES="wrecker,30"` has thirty of them come, once somebody's
//! there; with `,me` there's no wall, and they go for that player, who has to
//! be in survival.

use brickstead_common::colour::{
    BLUE, LIME, METAL, ORANGE, PLANKS, RED, ROCK, TURF, WHITE, YELLOW,
};
use brickstead_common::fauna::Species;
use brickstead_common::orientation::Orientation;
use brickstead_common::rules::Crashes;
use brickstead_common::section::BrickFlags;
use brickstead_common::shape::{BrickKind, Colour};
use brickstead_common::world::Brick;
use glam::{DVec3, I64Vec3};

use crate::edits::Changing;
use crate::fauna::Fauna;
use crate::{Server, TICK_HZ};

/// Nobody's client: whom they go for if it's no player.
const NOBODY: u32 = u32::MAX;
/// How far before whoever's there it is, and how far below their eye (units).
const BEFORE: f64 = 330.0;
const BELOW: i64 = 140;
/// The same if it's them they go for, who falls onto it.
const BEFORE_ME: f64 = 60.0;
const BELOW_ME: i64 = 80;
/// Seconds till they come: the world's loaded by then.
const LOADS: u64 = 8;

pub(crate) struct Staged {
    species: Species,
    many: usize,
    /// They go for the player.
    me: bool,
    /// The middle of the floor, once it's there, and the tick they come.
    at: Option<(DVec3, u64)>,
}

/// What this run is asked for, if it is.
pub(crate) fn asked() -> Option<Staged> {
    let said = std::env::var("BRICKSTEAD_FOES").ok()?;
    let mut said = said.split(',').map(str::trim);
    let name = said.next()?.to_lowercase();
    let hostile = Species::ALL.into_iter().filter(|s| s.hostile());
    let species = { hostile }.find(|s| format!("{s:?}").to_lowercase() == name)?;
    Some(Staged {
        species,
        many: said.next().and_then(|n| n.parse().ok()).unwrap_or(1),
        me: said.next() == Some("me"),
        at: None,
    })
}

impl Server {
    /// Before the animals' tick.
    pub(crate) fn stage(&mut self) {
        let Some(mut staged) = self.staged.take() else {
            return;
        };
        if let Some((at, from)) = staged.at {
            if self.ticks >= from {
                self.set_on_stage(&staged, at);
            }
        } else if let Some(c) = self.clients.iter().find(|c| c.pos.is_some()) {
            let eye = c.pos.unwrap_or_default();
            let ahead = crate::fauna::way::ahead(c.yaw as f64);
            let mut rules = self.rules;
            (rules.ravages, rules.danger) = (Crashes::Everything, false);
            self.set_rules(rules);
            let (before, below) = if staged.me {
                (BEFORE_ME, BELOW_ME)
            } else {
                (BEFORE, BELOW)
            };
            let mid = (eye + ahead * before).round().as_i64vec3();
            let mid = I64Vec3::new(mid.x / 10 * 10, (mid.y - below) / 4 * 4, mid.z / 10 * 10);
            self.build_stage(mid, !staged.me);
            let from = self.ticks + LOADS * TICK_HZ as u64;
            staged.at = Some((mid.as_dvec3() + DVec3::Y * 4.0, from));
        }
        self.staged = Some(staged);
    }

    fn set_on_stage(&mut self, staged: &Staged, at: DVec3) {
        self.fauna.foes.staged = true;
        let whom = if staged.me {
            self.clients.first().map_or(NOBODY, |c| c.id)
        } else {
            let feet = at + DVec3::Z * 60.0;
            let mut w = Fauna::watcher(NOBODY, [0xff; 16], feet, std::f64::consts::PI);
            w.prey = true;
            self.fauna.see(w, 1.0 / TICK_HZ as f64, self.ticks);
            NOBODY
        };
        // (They stay, however hurt.)
        for life in self.lives.all.values_mut() {
            life.health = Default::default();
        }
        let now = self.fauna_now();
        let there = self.fauna.foes_about();
        if there < staged.many {
            // In rows across, behind the wall.
            let (row, k) = (there / 12, there % 12);
            let x = k.div_ceil(2) as f64 * if k.is_multiple_of(2) { 50.0 } else { -50.0 };
            let p = at + DVec3::new(x, 0.0, -260.0 - 40.0 * row as f64);
            if let Some(g) = self.fauna.settle(now, staged.species, 0, p) {
                self.fauna.set_on(g, whom, now);
            }
        }
        if self.ticks.is_multiple_of(30) {
            self.fauna.all_set_on(whom, now);
        }
    }

    /// A floor round `mid`, and perhaps a wall across it of all sorts.
    fn build_stage(&mut self, mid: I64Vec3, wall: bool) {
        const SORTS: [Colour; 8] = [RED, ROCK, YELLOW, PLANKS, WHITE, BLUE, ORANGE, METAL];
        let mut at_once = Changing::default();
        let mut put = |s: &mut Self, name: &str, colour, off: I64Vec3, natural: bool| {
            let Some(shape) = s.reg.by_name(name) else {
                return;
            };
            let b = Brick {
                kind: BrickKind { shape, colour },
                pos: mid + off,
                orient: Orientation::IDENTITY,
                flags: if natural {
                    BrickFlags::NATURAL
                } else {
                    BrickFlags::default()
                },
                state: 0,
            };
            s.load_around(s.reach(&b));
            // (Where there's something already, that will do.)
            let _ = s.put_one_in(b, &mut at_once);
        };
        for x in -8..8 {
            for z in -8..8 {
                let c = if (x + z) % 2 == 0 { TURF } else { LIME };
                put(self, "plate_8x8", c, I64Vec3::new(x * 80, 0, z * 80), true);
            }
        }
        for up in 0..if wall { 9 } else { 0 } {
            for k in -20..20 {
                let c = SORTS[((k + 20) / 5) as usize % SORTS.len()];
                let along = k * 20 + up % 2 * 10;
                let off = I64Vec3::new(along, 4 + up * 12, -80);
                put(self, "brick_2x2", c, off, false);
            }
        }
        self.all_changed(at_once);
    }
}
