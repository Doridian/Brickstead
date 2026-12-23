//! What players are told of the animals.

use glam::DVec3;
use superbrick_common::fauna::{Bond, Info, Move, SEEN};
use superbrick_common::protocol::{PlayerId, ServerMsg};

use super::*;

/// What a client has been told of an animal: where it was, and its `rev`.
pub(super) type Told = HashMap<u16, (Move, DVec3, u8)>;

impl Fauna {
    /// What to tell player `client`, at `eye`, this time (every third
    /// tick): who's come into sight or changed, who's gone, and where those
    /// near are, less often further off.
    pub fn tell(
        &mut self,
        client: u32,
        player: PlayerId,
        eye: DVec3,
        tick: u64,
    ) -> Option<ServerMsg> {
        let from = eye.floor().as_i64vec3();
        let told = self.told.entry(client).or_default();
        let (mut here, mut gone, mut moves) = (Vec::new(), Vec::new(), Vec::new());
        let mut seen = 0;
        for a in &self.animals {
            let far = a.at.distance(eye);
            let had = told.get(&a.id);
            if far > if had.is_some() { SEEN * 1.05 } else { SEEN } {
                continue;
            }
            seen += 1;
            let m = Move::new(a.id, a.at, from, a.yaw, a.act, a.afloat).leaning(a.lean);
            let every = superbrick_common::fauna::told_every(far) as u64;
            match had {
                Some(&(was, at, rev)) => {
                    if rev != a.rev {
                        here.push(a.info(player));
                    }
                    let moved = at.distance_squared(a.at) > 0.2 * 0.2
                        || (was.yaw, was.lean, was.act, was.afloat)
                            != (m.yaw, m.lean, m.act, m.afloat);
                    let due = (tick / 3 + a.id as u64).is_multiple_of(every);
                    if (moved && due) || rev != a.rev {
                        moves.push(m);
                        told.insert(a.id, (m, a.at, a.rev));
                    }
                }
                None => {
                    here.push(a.info(player));
                    moves.push(m);
                    told.insert(a.id, (m, a.at, a.rev));
                }
            }
        }
        if told.len() > seen {
            let slots = &self.slots;
            let animals = &self.animals;
            told.retain(|id, _| {
                let near = |&i: &usize| animals[i].at.distance(eye) <= SEEN * 1.05;
                let keep = slots.get(id).is_some_and(near);
                if !keep {
                    gone.push(*id);
                }
                keep
            });
        }
        (!here.is_empty() || !gone.is_empty() || !moves.is_empty()).then(|| ServerMsg::Animals {
            from: from.to_array(),
            here,
            gone,
            moves,
        })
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
            name: self.pet.as_ref().and_then(|p| p.name.clone()),
        }
    }
}
