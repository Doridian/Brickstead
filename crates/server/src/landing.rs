//! Setting a construct back into the world: onto the grid where it lies.

use std::collections::HashSet;

use glam::{DVec3, I64Vec3, IVec3};
use superbrick_common::cable::Cable;
use superbrick_common::connect;
use superbrick_common::lattice::{UNITS_PER_PLATE, UNITS_PER_STUD};
use superbrick_common::orientation::Orientation;
use superbrick_common::protocol::{EditOp, ServerMsg, WireBrick};
use superbrick_common::section::BrickFlags;
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::world::Brick;

use crate::Server;

/// How far from a construct a player may set it back into the world
/// (units, from its bounds).
pub(crate) const SETTLE_REACH: f64 = 800.0;
/// How far above its snapped place a landing construct may be lifted to
/// clear what it would overlap, or let down onto what's under it, in plates.
const LIFT_PLATES: i64 = 12;

/// Bricks turned together, and moved onto the stud grid.
pub(crate) struct Turned {
    pub bricks: Vec<Brick>,
    turn: Orientation,
    /// A point of them as they were, and where that is.
    from: I64Vec3,
    base: I64Vec3,
}

impl Turned {
    /// `bricks` by `turn`, so that the point `centre` of them is `at` (or as
    /// near to it as the grid has it).
    pub(crate) fn new(
        reg: &ShapeRegistry,
        bricks: &[Brick],
        (centre, at): (I64Vec3, DVec3),
        turn: Orientation,
    ) -> Self {
        let offset = |b: &Brick| {
            reg.get(b.kind.shape)
                .map_or(IVec3::ZERO, |s| s.placement_offset(b.orient))
                .as_i64vec3()
        };
        // Where the first brick's shape origin goes; the rest keep their
        // places relative to it, turned exactly.
        let first = bricks[0];
        let from = first.pos + offset(&first);
        let first = Brick {
            orient: first.orient.then(turn),
            ..first
        };
        let pos = at + turn.quat() * (from - centre).as_dvec3() - offset(&first).as_dvec3();
        let grid = DVec3::new(
            UNITS_PER_STUD as f64,
            UNITS_PER_PLATE as f64,
            UNITS_PER_STUD as f64,
        );
        let mut out = Self {
            bricks: Vec::new(),
            turn,
            from,
            base: ((pos / grid).round() * grid).as_i64vec3() + offset(&first),
        };
        out.bricks = (bricks.iter())
            .map(|b| {
                let moved = Brick {
                    orient: b.orient.then(turn),
                    flags: Default::default(),
                    ..*b
                };
                Brick {
                    pos: out.to(b.pos + offset(b)) - offset(&moved),
                    ..moved
                }
            })
            .collect();
        out
    }

    /// Where point `p` of them goes.
    pub(crate) fn to(&self, p: I64Vec3) -> I64Vec3 {
        self.base + self.turn.apply((p - self.from).as_ivec3()).as_i64vec3()
    }
}

impl Server {
    /// Client `i` asks to set construct `id` back into the world, where it
    /// is: it then connects and holds like anything built.
    pub(crate) fn settle(&mut self, i: usize, id: u32) {
        let Some(eye) = self.clients[i].pos else {
            return;
        };
        let Some(k) = self.constructs.iter().position(|c| c.id == id) else {
            return;
        };
        let c = &self.constructs[k];
        if c.ride.is_some() || c.rotor.is_some() || self.distance_to(c.body, eye) > SETTLE_REACH {
            return;
        }
        if !self.land(k) {
            let msg = "there's no room to set it down here".to_owned();
            self.clients[i].send(ServerMsg::Chat(msg));
        }
    }

    /// Put construct `i`'s bricks back into the world where its body is,
    /// turned to the nearest lattice orientation and moved onto the stud
    /// grid. Bricks that end up resting on something without connecting
    /// to it become anchors. False, leaving it be, if there's no room.
    pub(crate) fn land(&mut self, i: usize) -> bool {
        let c = &self.constructs[i];
        let (moved, rot) = self.physics.pose(c.body);
        let turn = Orientation::nearest(rot);
        let laid = Turned::new(&self.reg, &c.bricks, (c.centre, moved), turn);
        let landed = &laid.bricks;
        let Some(lift) = self.room_for(landed) else {
            return false;
        };
        let lift = I64Vec3::Y * lift;
        // (Held fast there, it needs none of the ropes it was tied up with.)
        self.take_berth(i);
        let c = self.constructs.remove(i);
        self.physics.remove_body(c.body);
        // Its cables, moved as its bricks are.
        let to = |p: I64Vec3| laid.to(p) + lift;
        let cables: Vec<Cable> = c
            .cables
            .iter()
            .map(|k| k.moved(to, |d| turn.apply_dir(d)))
            .collect();
        // Its batteries keep their charge where they land.
        let fills = c.fills_now();
        for (old, new) in c.bricks.iter().zip(landed) {
            if let Some(&f) = fills.get(&old.pos) {
                self.grid.put_fill(new.pos + lift, f);
            }
        }
        // Each edit sent as it's made, so each follows on from the last.
        let mut placed = Vec::new();
        for b in landed {
            let b = Brick {
                pos: b.pos + lift,
                ..*b
            };
            let reach = self.reach(&b);
            self.load_around(reach);
            self.flatten(&b);
            self.dry(&b);
            match self.world.place(&self.reg, b) {
                Ok(r) => {
                    placed.push(b);
                    let (section, from_version) = self.touched(r.section);
                    self.broadcast_edit(
                        section,
                        from_version,
                        EditOp::Place(WireBrick::new(&b)),
                        None,
                    );
                }
                Err(err) => log::warn!("construct {} brick lost on landing: {err:?}", c.id),
            }
        }
        self.put_cables(&cables);
        // Whatever doesn't connect to an anchor lies where it fell: the
        // bricks it rests on the ground with anchor it.
        for group in self.unheld(&placed) {
            // (Not what lies on the rest of it: that would hold itself up.)
            let own: HashSet<_> = group.iter().map(|b| b.key()).collect();
            for b in group {
                if self.lies_on(&b, |o| !own.contains(&o.key())) {
                    self.reflag(b, b.flags | BrickFlags::RESTING);
                }
            }
        }
        log::debug!(
            "construct {} landed: {} of {} bricks, turned {turn:?}",
            c.id,
            placed.len(),
            c.bricks.len()
        );
        // Drawn as centre + offset + rot (p - centre), a point p of it as
        // built lands at `to(p)`.
        let rot = turn.quat();
        let landed = (to(c.centre) - c.centre).as_dvec3();
        let landed = Some((landed, rot.as_quat().to_array()));
        for client in &mut self.clients {
            client.send(ServerMsg::ConstructGone { id: c.id, landed });
        }
        self.constructs_unsaved = true;
        // Anything still held by nothing (set down in mid-air) falls again.
        self.detach_unsupported(&placed, None);
        true
    }

    /// How far up (or down) `bricks` go to be clear of everything, and to
    /// lie on what's just under them, if a little will do.
    fn room_for(&mut self, bricks: &[Brick]) -> Option<i64> {
        let plate = UNITS_PER_PLATE as i64;
        let raised = |b: &Brick, up: i64| Brick {
            pos: b.pos + I64Vec3::Y * up,
            ..*b
        };
        let is_free = |s: &mut Self, up: i64| {
            bricks.iter().all(|b| {
                let b = raised(b, up);
                s.load_around(s.reach(&b));
                !s.in_the_way(&b)
            })
        };
        let lift = (0..=LIFT_PLATES)
            .map(|k| k * plate)
            .find(|&up| is_free(self, up))?;
        // (It lay tilted, or on the crest of a wave: turned upright, it
        // may touch nothing, and would come loose again.)
        let joins = |b: &Brick| connect::connects(&self.reg, &self.world, &raised(b, lift));
        if bricks.iter().any(joins) {
            return Some(lift);
        }
        for down in 0..=LIFT_PLATES {
            let up = lift - down * plate;
            let lies = |b: &Brick| self.lies_on(&raised(b, up), |_| true);
            if bricks.iter().any(lies) {
                return Some(up);
            }
            if !is_free(self, up - plate) {
                break;
            }
        }
        Some(lift)
    }
}
