//! Setting a construct back into the world: onto the grid where it lies.

use glam::{DVec3, I64Vec3, IVec3};
use superbrick_common::cable::Cable;
use superbrick_common::connect;
use superbrick_common::lattice::{UNITS_PER_PLATE, UNITS_PER_STUD};
use superbrick_common::orientation::Orientation;
use superbrick_common::protocol::{EditOp, ServerMsg, WireBrick};
use superbrick_common::section::BrickFlags;
use superbrick_common::world::Brick;

use crate::Server;

/// How far from a construct a player may set it back into the world
/// (units, from its bounds).
pub(crate) const SETTLE_REACH: f64 = 800.0;
/// How far above its snapped place a landing construct may be lifted to
/// clear what it would overlap, in plates.
pub(crate) const LIFT_PLATES: i64 = 12;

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
        self.land(k);
    }

    /// Put construct `i`'s bricks back into the world where its body is,
    /// turned to the nearest lattice orientation and moved onto the stud
    /// grid. Bricks that end up resting on something without connecting
    /// to it become anchors.
    pub(crate) fn land(&mut self, i: usize) {
        // (Held fast there, it needs none of the ropes it was tied up with.)
        self.take_berth(i);
        let c = self.constructs.remove(i);
        let (moved, rot) = self.physics.pose(c.body);
        self.physics.remove_body(c.body);
        let turn = Orientation::nearest(rot);
        let reg = &self.reg;
        let offset = |b: &Brick| {
            reg.get(b.kind.shape)
                .map_or(IVec3::ZERO, |s| s.placement_offset(b.orient))
                .as_i64vec3()
        };
        // Where the first brick's shape origin goes; the rest keep their
        // places relative to it, turned exactly.
        let first = c.bricks[0];
        let anchor0 = first.pos + offset(&first);
        let to0 = moved + turn.quat() * (anchor0 - c.centre).as_dvec3();
        let orient0 = first.orient.then(turn);
        let pos0 = to0
            - offset(&Brick {
                orient: orient0,
                ..first
            })
            .as_dvec3();
        let grid = DVec3::new(
            UNITS_PER_STUD as f64,
            UNITS_PER_PLATE as f64,
            UNITS_PER_STUD as f64,
        );
        let pos0 = ((pos0 / grid).round() * grid).as_i64vec3();
        let base = pos0
            + offset(&Brick {
                orient: orient0,
                ..first
            });
        let landed: Vec<Brick> = c
            .bricks
            .iter()
            .map(|b| {
                let orient = b.orient.then(turn);
                let rel = turn.apply((b.pos + offset(b) - anchor0).as_ivec3());
                let moved = Brick {
                    orient,
                    flags: Default::default(),
                    ..*b
                };
                Brick {
                    pos: base + rel.as_i64vec3() - offset(&moved),
                    ..moved
                }
            })
            .collect();

        // Lift it clear of anything it would overlap, if a little will do.
        let lift = (0..=LIFT_PLATES)
            .map(|k| I64Vec3::new(0, k * UNITS_PER_PLATE as i64, 0))
            .find(|&up| {
                landed.iter().all(|b| {
                    let b = Brick {
                        pos: b.pos + up,
                        ..*b
                    };
                    let reach = self.reach(&b);
                    self.load_around(reach);
                    !self.in_the_way(&b)
                })
            })
            .unwrap_or(I64Vec3::ZERO);
        // Its cables, moved as its bricks are.
        let to = |p: I64Vec3| base + turn.apply((p - anchor0).as_ivec3()).as_i64vec3() + lift;
        let cables: Vec<Cable> = c
            .cables
            .iter()
            .map(|k| k.moved(to, |d| turn.apply_dir(d)))
            .collect();
        // Its batteries keep their charge where they land.
        let fills = c.fills_now();
        for (old, new) in c.bricks.iter().zip(&landed) {
            if let Some(&f) = fills.get(&old.pos) {
                self.grid.put_fill(new.pos + lift, f);
            }
        }
        // Each edit sent as it's made, so each follows on from the last.
        let mut placed = Vec::new();
        for b in &landed {
            let b = Brick {
                pos: b.pos + lift,
                ..*b
            };
            let reach = self.reach(&b);
            self.load_around(reach);
            self.flatten(&b);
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
        for group in connect::unsupported(&self.reg, &self.world, &placed) {
            for b in group {
                if self.rests_on_something(&b) {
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
        // built lands at base + lift + turn (p - anchor0).
        let rot = turn.quat();
        let landed = (base + lift - c.centre).as_dvec3() + rot * (c.centre - anchor0).as_dvec3();
        let landed = Some((landed, rot.as_quat().to_array()));
        for client in &mut self.clients {
            client.send(ServerMsg::ConstructGone { id: c.id, landed });
        }
        self.constructs_unsaved = true;
        // Anything still held by nothing (set down in mid-air) falls again.
        let placed: Vec<Brick> = placed
            .iter()
            .filter_map(|b| self.world.get(self.world.find(&self.reg, b.key())?))
            .collect();
        for group in connect::unsupported(&self.reg, &self.world, &placed) {
            self.lift_out(group, None);
        }
    }
}
