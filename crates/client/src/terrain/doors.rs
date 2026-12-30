//! Doors that somebody opens or shuts. The server takes one door out and puts
//! the other in; here it's seen to swing, and heard. While it does, its leaf
//! is drawn on its own (`mesh/turning.rs`), and turned by the renderer.

use std::time::Duration;

use brickstead_common::power::flipped;
use brickstead_common::world::Brick;

use super::*;

/// How long a leaf's drawn on its own: till it has swung, though it may take
/// a while to be meshed so.
const SWINGS: Duration = Duration::from_millis(1500);

#[derive(Default)]
pub(super) struct Doors {
    /// The door just taken out, if that's the last that was done.
    gone: Option<Brick>,
    /// Those that swing, and since when.
    swinging: Vec<(Instant, I64Vec3)>,
}

impl Terrain {
    /// The server has made `op`, to `brick`.
    pub(super) fn door_moved(&mut self, op: EditOp, brick: &Option<Brick>) {
        let reg = &self.ctx.reg;
        let gone = self.doors.gone.take();
        let door = brick.and_then(|b| Some((b, reg.get(b.kind.shape).filter(|s| s.is_door())?)));
        let Some((b, shape)) = door else {
            return;
        };
        if matches!(op, EditOp::Remove(_)) {
            self.doors.gone = Some(b);
            return;
        }
        let was = gone.and_then(|g| flipped(reg, &g));
        if was.is_none_or(|w| (w.kind, w.pos, w.orient) != (b.kind, b.pos, b.orient)) {
            return;
        }
        let open = shape.name == brickstead_common::shape::DOORS[1];
        let middle = shape.placed_bounds(b.orient);
        let middle = b.pos.as_dvec3() + (middle.min + middle.max).as_dvec3() / 2.0;
        self.news.doors.push((middle, open));
        self.doors.swinging.push((Instant::now(), b.pos));
        self.power.swing(b.pos, true);
    }

    /// Those that have swung are drawn with all else again.
    pub(super) fn doors_rest(&mut self) {
        let done = |d: &mut (Instant, I64Vec3)| d.0.elapsed() > SWINGS;
        let rested: Vec<_> = self.doors.swinging.extract_if(.., done).collect();
        for (_, p) in rested {
            // (Unless it's been used again since.)
            if !self.doors.swinging.iter().any(|d| d.1 == p) {
                self.power.swing(p, false);
                self.again(SectionPos::containing(p), None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use brickstead_common::orientation::Orientation;
    use brickstead_common::protocol::WireBrick;
    use brickstead_common::section::BrickFlags;
    use brickstead_common::shape::{BrickKind, Colour, DOORS};

    use super::*;

    /// Opening a door is news, once; building one or taking it out isn't.
    #[test]
    fn a_door_that_is_used_is_heard_of() {
        let mut t = Terrain::new(1);
        let shut = Brick {
            kind: BrickKind {
                shape: t.ctx.reg.by_name(DOORS[0]).unwrap(),
                colour: Colour(0),
            },
            pos: I64Vec3::new(40, 40_012, 40),
            orient: Orientation::yaw(1),
            flags: BrickFlags::default(),
            state: 0,
        };
        let open = flipped(&t.ctx.reg, &shut).unwrap();
        let section = SectionPos::containing(shut.pos);
        t.columns.insert(column(section), section.0.y);
        t.known.insert(section);
        let mut told = |op: EditOp| {
            let from_version = t.world.section(section).map_or(0, |s| s.version());
            let edit = ServerMsg::Edit {
                section,
                from_version,
                op,
                seq: None,
            };
            t.handle(edit, &mut |_| {});
            let doors = t.take_news().doors;
            doors.into_iter().map(|d| d.1).collect::<Vec<_>>()
        };
        let [shut, open] = [shut, open].map(|b| WireBrick::new(&b));
        assert_eq!(told(EditOp::Place(shut)), [false; 0]);
        assert_eq!(told(EditOp::Remove(shut)), [false; 0]);
        assert_eq!(told(EditOp::Place(open)), [true]);
        assert_eq!(told(EditOp::Remove(open)), [false; 0]);
        assert_eq!(told(EditOp::Place(shut)), [false]);
        assert_eq!(told(EditOp::Remove(shut)), [false; 0]);
        assert_eq!(told(EditOp::Place(shut)), [false; 0]);
    }
}
