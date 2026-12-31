//! Forgetting what's far from everyone: as generated, it's looked at again
//! once someone comes back. Without this a server on which people get about
//! keeps the wires of all the land there is, and works them out for nobody.

use brickstead_common::lattice::SectionPos;
use brickstead_common::power::Role;
use brickstead_common::quick::Set;

use glam::I64Vec3;

use super::Grid;

impl Grid {
    /// Some of the sections looked at: others each `turn`, all of them in 64.
    pub fn some(&self, turn: usize) -> Vec<SectionPos> {
        self.sections.part(turn).keys().copied().collect()
    }

    /// How many sections it has looked at.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.sections.len()
    }

    /// Its lamps in section `pos` that are lit.
    pub fn lit_in(&self, pos: SectionPos) -> Vec<I64Vec3> {
        let parts = self.sections.get(&pos).into_iter().flatten();
        parts
            .filter_map(|&id| Some(self.slots[id as usize].as_ref()?.part.pos))
            .filter(|p| self.lit_lamps.contains(p))
            .collect()
    }

    /// Whether any lamp in section `pos` isn't lit.
    pub fn has_unlit(&self, pos: SectionPos) -> bool {
        let parts = self.sections.get(&pos).into_iter().flatten();
        parts
            .filter_map(|&id| self.slots[id as usize].as_ref())
            .any(|s| s.part.role == Role::Lamp && !self.lit_lamps.contains(&s.part.pos))
    }

    /// Whether there's nothing electrical in section `pos`.
    pub fn is_bare(&self, pos: SectionPos) -> bool {
        self.sections.get(&pos).is_none_or(Vec::is_empty)
    }

    /// The sections that have to go with `pos`: all that its networks have
    /// parts in, itself included. None if that can't be told now.
    pub fn along_with(&self, pos: SectionPos) -> Option<Vec<SectionPos>> {
        let mut all = vec![pos];
        let mut seen = Set::from_iter([pos]);
        let mut groups = Set::default();
        let mut k = 0;
        while let Some(at) = all.get(k) {
            k += 1;
            for &id in self.sections.get(at)? {
                let g = self.slots[id as usize].as_ref()?.group?;
                if !groups.insert(g) {
                    continue;
                }
                for &other in &self.groups[g as usize].as_ref()?.parts {
                    let at = self.slots[other as usize].as_ref()?.part.pos;
                    let at = SectionPos::containing(at);
                    // (A cable may be kept in another than it starts in.)
                    if !self.sections.get(&at)?.contains(&other) {
                        return None;
                    }
                    if seen.insert(at) {
                        all.push(at);
                    }
                }
            }
        }
        Some(all)
    }

    /// Forget `sections`, all that go together (`along_with`): as if they'd
    /// never been looked at.
    pub fn forget(&mut self, sections: &[SectionPos]) {
        let batteries: Vec<_> = (sections.iter())
            .filter_map(|p| self.sections.get(p))
            .flatten()
            .filter_map(|&id| self.slots[id as usize].as_ref())
            .filter(|s| matches!(s.part.role, Role::Battery(_)))
            .map(|s| s.part.pos)
            .collect();
        for &pos in sections {
            self.set_parts(pos, Vec::new());
            self.sections.remove(&pos);
        }
        // (The world's own come charged.)
        for p in batteries {
            self.fills.remove(&p);
        }
    }
}
