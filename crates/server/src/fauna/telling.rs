//! What players are told of the animals.

use glam::DVec3;
use superbrick_common::fauna::{Bond, Info, Known, News, Place, SEEN, crowd, told_every};
use superbrick_common::protocol::{PlayerId, ServerMsg};

use super::*;

/// What a client has been told.
#[derive(Default)]
pub(super) struct Told {
    known: Known,
    /// As of which `Fauna::changes` and `Fauna::leavings`.
    changes: u32,
    leavings: u32,
}

impl Fauna {
    /// What to tell player `client`, at `eye`, this time (every third
    /// tick): who's come into sight or changed, who's gone, and where those
    /// near are, less often further off and where there are many.
    pub fn tell(
        &mut self,
        client: u32,
        player: PlayerId,
        eye: DVec3,
        tick: u64,
    ) -> Option<ServerMsg> {
        let told = self.told.entry(client).or_default();
        let mut news = News::default();
        let crowd = crowd(told.known.len());
        news.set_crowd(crowd);
        for a in &self.animals {
            let far = a.at.distance_squared(eye);
            if far > (SEEN * 1.05).powi(2) {
                continue;
            }
            let far = far.sqrt();
            let every = told_every(far, crowd);
            // (A few that came together at a time.)
            let due = (tick / 3 + a.id as u64 / 8).is_multiple_of(every as u64);
            let changed = a.rev > told.changes;
            // What one's doing shows at once, near by.
            if !due && every > 2 && !changed {
                continue;
            }
            let to = Place::new(a.at, a.yaw, a.lean, a.act, a.afloat);
            match told.known.get(a.id) {
                Some(was) => {
                    if changed {
                        news.here.push(a.info(player));
                    }
                    let acts = (was.act, was.afloat) != (to.act, to.afloat);
                    if changed || acts || (due && !to.is_as(was, far)) {
                        told.known.write(&mut news, a.id, to);
                    }
                }
                None if far <= SEEN => {
                    news.here.push(a.info(player));
                    told.known.write(&mut news, a.id, to);
                }
                None => {}
            }
        }
        // Those gone, soon; those out of sight, now and then.
        if told.leavings != self.leavings || (tick / 3 + client as u64).is_multiple_of(8) {
            let (slots, animals) = (&self.slots, &self.animals);
            let near = |&i: &usize| animals[i].at.distance(eye) <= SEEN * 1.05;
            (told.known).forget(&mut news, |id| !slots.get(&id).is_some_and(near));
        }
        (told.changes, told.leavings) = (self.changes, self.leavings);
        (!news.is_empty()).then_some(ServerMsg::Animals(news))
    }
}

impl Animal {
    fn info(&self, to: PlayerId) -> Info {
        Info {
            id: self.id,
            species: self.species,
            variant: self.variant,
            young: self.young,
            bond: match &self.pet {
                None => Bond::Wild,
                Some(p) if p.owner == to => Bond::Yours,
                Some(_) => Bond::Theirs,
            },
            grade: self.grade(),
            name: self.pet.as_ref().and_then(|p| p.name.clone()),
        }
    }
}
