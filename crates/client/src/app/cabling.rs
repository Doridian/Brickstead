//! Stringing cables from one connector to another (§5.4).

use brickstead_common::cable::{self, Cable, CableKind};
use brickstead_common::orientation::Dir;
use brickstead_common::protocol::EditOp;
use glam::{DVec3, I64Vec3};

use super::App;
use crate::build::REACH;

/// Where a connector's cables can leave it, and which way.
pub(super) type Exits = Vec<(I64Vec3, Dir)>;

impl App {
    /// The kind of cable the selected piece strings, if it's a spool.
    pub(super) fn spool(&self) -> Option<CableKind> {
        if self.builder.empty() || self.session.looks_on() {
            return None;
        }
        let reg = self.session.terrain()?.registry();
        match reg.get(self.builder.shape())?.name.as_str() {
            "wire_spool" => Some(CableKind::Wire),
            "fiber_spool" => Some(CableKind::Fiber),
            "belt_spool" => Some(CableKind::Belt),
            "rope_spool" => Some(CableKind::Rope),
            "hose_spool" => Some(CableKind::Hose),
            _ => None,
        }
    }

    /// The connector at the crosshair that takes a `kind` cable: where its
    /// cables can leave it and which way.
    pub(super) fn aimed_connector(&self, kind: CableKind, eye: DVec3, dir: DVec3) -> Option<Exits> {
        let t = self.session.terrain()?;
        let (brick, _, at) = t.raycast(eye, dir, REACH)?;
        let mut exits = cable::exits_of(t.registry(), &brick, kind)?;
        if matches!(kind, CableKind::Rope | CableKind::Hose) {
            // It goes to the very stud, or side of a pipe, that's aimed at.
            let p = eye + dir * at;
            let far = |e: &(I64Vec3, Dir)| e.0.as_dvec3().distance_squared(p);
            exits.sort_by(|a, b| far(a).total_cmp(&far(b)));
            exits.truncate(1);
        }
        Some(exits)
    }

    /// The best cable to string between `from` and `to` (§5.4).
    pub(super) fn best_cable(
        &self,
        from: &[(I64Vec3, Dir)],
        to: &[(I64Vec3, Dir)],
        kind: CableKind,
    ) -> Result<Cable, cable::Refused> {
        let t = self.session.terrain().ok_or(cable::Refused::InTheWay)?;
        let (reg, world) = (t.registry(), t.world());
        // Rope and hoses come in the colour that's picked.
        let colour = match kind {
            CableKind::Rope | CableKind::Hose => {
                brickstead_common::shape::Colour(self.builder.colour())
            }
            _ => cable_colour(kind),
        };
        cable::string(from, to, kind, colour, |x, z, lo, hi| {
            cable::column_top(reg, world, x, z, lo, hi)
        })
    }

    /// The cable a right click would string now: from the first connector
    /// to the one aimed at, or else hanging to where the crosshair is.
    pub(super) fn cable_preview(&self, kind: CableKind, eye: DVec3, dir: DVec3) -> Option<Cable> {
        let (start, _) = self.cable_start.as_ref().filter(|s| s.1 == kind)?;
        let end = self.aimed_connector(kind, eye, dir).or_else(|| {
            let t = self.session.terrain()?;
            let (_, face, at) = t.raycast(eye, dir, REACH)?;
            let p = eye + dir * at;
            Some(vec![(p.round().as_i64vec3(), face)])
        })?;
        self.best_cable(start, &end, kind).ok()
    }

    /// Right click with a spool: start a cable at a connector, or finish
    /// it at another.
    pub(super) fn string_cable(&mut self, kind: CableKind) {
        let (eye, dir) = self.aim();
        let Some(end) = self.aimed_connector(kind, eye, dir) else {
            self.chat.push(match kind {
                CableKind::Wire => "wires plug into wire connectors".into(),
                CableKind::Fiber => "fibres go into fibre holders".into(),
                CableKind::Belt => "belts go round pulleys".into(),
                CableKind::Rope => "rope ties to studs".into(),
                CableKind::Hose => "hoses go on water pipes, pumps, valves and tanks".into(),
            });
            return;
        };
        let Some((start, _)) = self.cable_start.take().filter(|s| s.1 == kind) else {
            self.cable_start = Some((end, kind));
            return;
        };
        if start == end {
            return;
        }
        let c = match self.best_cable(&start, &end, kind) {
            Ok(c) => c,
            Err(why) => {
                self.chat.push(match why {
                    cable::Refused::TooFar if kind == CableKind::Belt => {
                        "a belt runs between pulleys side by side, turning about the same way, \
                         within 64 studs"
                            .into()
                    }
                    cable::Refused::TooFar => format!(
                        "that's too far: cables reach {} studs",
                        cable::MAX_LEN / brickstead_common::lattice::UNITS_PER_STUD as i64
                    ),
                    cable::Refused::InTheWay => {
                        "something's in the way: a cable can't be pulled up over it".into()
                    }
                });
                // Still holding the first end: try another.
                self.cable_start = Some((start, kind));
                return;
            }
        };
        self.edit(EditOp::Cable(c));
    }
}

/// What colour a new cable is: wires black, fibres (drawn lit or dark)
/// grey, belts dark grey rubber.
pub(super) fn cable_colour(kind: CableKind) -> brickstead_common::shape::Colour {
    match kind {
        CableKind::Wire => brickstead_common::colour::BLACK,
        CableKind::Fiber => brickstead_common::colour::LIGHT_GREY,
        CableKind::Belt => brickstead_common::colour::DARK_GREY,
        CableKind::Rope => brickstead_common::colour::TAN,
        CableKind::Hose => brickstead_common::colour::DARK_GREEN,
    }
}
