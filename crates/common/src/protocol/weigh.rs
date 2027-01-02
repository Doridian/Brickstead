//! How much room messages take up while they wait to be taken.

use super::{ClientMsg, SectionData, ServerMsg};

/// Of some messages it matters how big they are.
pub trait Weigh: Sized {
    /// How many bytes of land there are in it, or 0: what there can be much of
    /// at once, and can wait.
    fn land(&self) -> usize {
        0
    }

    /// Some how many bytes of memory it takes up.
    fn room(&self) -> usize {
        size_of::<Self>()
    }
}

impl Weigh for ClientMsg {}

fn all<T>(list: &[T]) -> usize {
    size_of_val(list)
}

impl Weigh for ServerMsg {
    fn land(&self) -> usize {
        match self {
            ServerMsg::Section {
                data: SectionData::Full(blob),
                ..
            } => blob.len(),
            // (Files wait for land, and a slow line has one piece at a time.)
            ServerMsg::Piece { bytes, .. } => bytes.len(),
            ServerMsg::Far { shown, .. } => shown.as_ref().map_or(0, Vec::len),
            _ => 0,
        }
    }

    fn room(&self) -> usize {
        let more = match self {
            ServerMsg::Section { .. } | ServerMsg::Far { .. } | ServerMsg::Piece { .. } => {
                self.land()
            }
            ServerMsg::Players(p) => all(&p.here) + all(&p.gone),
            ServerMsg::Edits { ops, .. } => all(ops),
            ServerMsg::Water { columns, .. } => {
                let of = columns.iter().map(|c| all(&c.spans) + all(&c.runs));
                all(columns) + of.sum::<usize>()
            }
            ServerMsg::ConstructSpawn { bricks, cables, .. } => all(bricks) + all(cables),
            ServerMsg::Moored { ropes, .. } => all(ropes),
            ServerMsg::ConstructsMove(moved) => all(moved),
            ServerMsg::Chat(line) | ServerMsg::Done(line) | ServerMsg::Kicked(line) => line.len(),
            ServerMsg::Names(names) => all(names) + names.iter().map(|n| n.1.len()).sum::<usize>(),
            ServerMsg::ConstructLit {
                lamps,
                pipes,
                batteries,
                looks,
                ..
            } => all(lamps) + all(pipes) + all(batteries) + all(looks),
            ServerMsg::Lit {
                lamps_on,
                lamps_off,
                pipes,
                spins,
                batteries,
                looks,
                ..
            } => {
                let lamps = all(lamps_on) + all(lamps_off);
                lamps + all(pipes) + all(spins) + all(batteries) + all(looks)
            }
            ServerMsg::Waves(pushes) => all(pushes),
            ServerMsg::Animals(news) => all(&news.here) + all(&news.gone) + news.told(),
            ServerMsg::Bands(news) => news.room(),
            ServerMsg::Here { all: here, .. } => all(here),
            ServerMsg::Beams(beams) => all(beams),
            ServerMsg::Circuits { dead, back, blown } => all(dead) + all(back) + all(blown),
            ServerMsg::Welcome { kept, .. } => kept.as_ref().map_or(0, |k| {
                let pages = &k.hotbar.pages;
                all(pages) + pages.iter().map(|p| all(p)).sum::<usize>()
            }),
            // (Its trees' leaves are two thirds full or so.)
            ServerMsg::Bag(bag) => 16 * bag.stuff.len() + 48 * bag.parts.len(),
            ServerMsg::People(people) => all(&people.some),
            ServerMsg::Goals(goals) => all(goals),
            ServerMsg::Dropped(bags) => all(bags),
            ServerMsg::Dedicated(rules) => all(rules),
            ServerMsg::Blows(blows) => blows.room(),
            ServerMsg::Packs(things) => {
                all(things) + things.iter().map(|t| t.room()).sum::<usize>()
            }
            ServerMsg::PackSounds(sounds) => {
                all(sounds) + sounds.iter().map(|s| all(&s.takes)).sum::<usize>()
            }
            // (There are no lists in the others.)
            _ => 0,
        };
        size_of::<Self>() + more
    }
}
