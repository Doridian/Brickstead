//! How much a server may have the game keep: ten times what's been counted in
//! real worlds, or more. A server with more is left (`session/room.rs`).

use super::*;

/// The most bricks and cables in one construct, and sections it may be in. (The
/// largest plan has 20,000 bricks; what's as long as a vehicle may be goes
/// through some 15 sections.)
const BRICKS: usize = 200_000;
const CABLES: usize = 20_000;
const SECTIONS: usize = 4096;
/// Most edits that come as one: a server sends 4096.
const EDITS: usize = 40_960;
/// More changes than this aren't held back each on their own (`holds.rs`).
pub(super) const HOLDS: usize = 256;

/// What there is of something, and the most there may be.
#[derive(Clone, Copy, Debug)]
pub struct Total {
    pub what: &'static str,
    pub is: usize,
    pub most: usize,
}

impl Terrain {
    /// What of `msg` is more than any one thing may be.
    pub fn beyond(&self, msg: &ServerMsg) -> Option<&'static str> {
        match msg {
            ServerMsg::ConstructSpawn { bricks, cables, .. } => {
                if bricks.len() > BRICKS || cables.len() > CABLES {
                    return Some("too big a construct");
                }
                let at = bricks.iter().map(|b| I64Vec3::from_array(b.pos));
                let mut sections: Set<SectionPos> = Set::default();
                for p in at
                    .map(SectionPos::containing)
                    .chain(cables.iter().map(Cable::section))
                {
                    sections.insert(p);
                    if sections.len() > SECTIONS {
                        return Some("too wide a construct");
                    }
                }
                None
            }
            ServerMsg::Edits { ops, .. } if ops.len() > EDITS => Some("too many changes at once"),
            _ => None,
        }
    }

    /// All there is that a server has more of whenever it says so.
    // (In the comments, the most that was counted on joining `town_world` and
    // `torn_city_world`, and of constructs in the server's tests as well. Of
    // those without, there were none there.)
    pub fn totals(&self) -> Vec<Total> {
        let loose = |of: fn(&Loose) -> usize| self.constructs.values().map(of).sum::<usize>();
        let waiting = self.incoming.iter().map(|(_, data)| match data {
            SectionData::Full(blob) => blob.len(),
            SectionData::Pristine { .. } => 0,
        });
        let sections = self.known.len() + self.incoming.len() + self.loading.len();
        let bricks = self.world.sections().map(|(_, s)| s.len()).sum();
        let edits = self.pending_edits.values().map(Vec::len).sum();
        let (afar, packed) = self.builds.size();
        let all = [
            // 239. (Everybody's told of all in the world, and debris stays
            // unless a server says otherwise: an old one may have thousands.)
            ("constructs", self.constructs.len(), 20_000),
            // 2,000, or a plan of 20,000
            ("loose bricks", loose(|c| c.bricks), 1_000_000),
            // 271
            ("sections of constructs", loose(|c| c.sections), 40_000),
            // 423
            ("loose cables", loose(|c| c.cables.len()), 50_000),
            // 10
            ("ropes", loose(|c| c.ropes.len()), 20_000),
            // 306
            ("lights of constructs", loose(|c| c.said.len()), 1_000_000),
            // 149 a layer
            ("columns", self.columns.len(), 20_000),
            // 926. (As many columns of all the deep would be 3,600.)
            ("sections", sections, 40_000),
            ("bytes of sections on their way", waiting.sum(), 256 << 20),
            // 6,100,000
            ("bricks", bricks, 60_000_000),
            ("changes to sections on their way", edits, 1_000_000),
            // 2,392
            ("lamps and the like", self.power.len(), 500_000),
            // 360
            ("parts that turn", self.spins.len(), 100_000),
            ("dead circuits", self.power.dead(), 50_000),
            ("beams", self.beams.len(), 50_000),
            // 72
            ("sections far off", afar, 500_000),
            // 300,000
            ("bytes of sections far off", packed, 512 << 20),
        ];
        all.map(|(what, is, most)| Total { what, is, most }).into()
    }
}
