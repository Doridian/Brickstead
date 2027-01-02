//! Builds a tower where whoever asks for it stands: `/tower 20` is twenty
//! bricks high, `/tower down` takes the last one away again, from the top. It
//! goes on after a restart where it was.

use brickstead_mod::{Block, Event, Mod, PLATE, STUD, World};

const BRICK: i64 = 3 * PLATE;
const MOST: u32 = 100;
/// Bricks built at a time, and ticks from then to the next.
const AT_ONCE: u32 = 4;
const PAUSE: u32 = 3;

/// A tower: where its lowest brick is, how many it has, and how many it's to
/// have.
#[derive(Clone, Copy)]
struct Site {
    at: [i64; 3],
    has: u32,
    wants: u32,
}

struct Tower {
    site: Option<Site>,
    brick: Option<u16>,
    colours: Vec<u16>,
}

impl Tower {
    /// The `n`th brick of it.
    fn block(&self, site: &Site, n: u32) -> Option<Block> {
        let [x, y, z] = site.at;
        Some(Block {
            shape: self.brick?,
            colour: *self.colours.get(n as usize % self.colours.len().max(1))?,
            orient: 0,
            state: 0,
            pos: [x, y + n as i64 * BRICK, z],
        })
    }

    fn save(&self, world: &mut World) {
        let bytes = self.site.map_or(Vec::new(), |s| {
            let at = s.at.iter().flat_map(|v| v.to_le_bytes());
            let n = [s.has, s.wants].into_iter().flat_map(u32::to_le_bytes);
            at.chain(n).collect()
        });
        world.save("site", bytes);
    }

    fn command(&mut self, world: &mut World, player: u64, words: &str) {
        if let (Some(site), "down") = (&mut self.site, words) {
            site.wants = 0;
            world.wake(0, 1);
            return world.tell(player, "down it comes");
        }
        let high = match words.parse::<u32>() {
            Ok(n) if (1..=MOST).contains(&n) => n,
            _ => return world.tell(player, format!("/tower 1 to {MOST}, or /tower down")),
        };
        if self.site.is_some_and(|s| s.has != s.wants) {
            return world.tell(player, "one's being built: wait for it");
        }
        let Some(me) = world.people().into_iter().find(|p| p.id == player) else {
            return;
        };
        // On whatever's under a spot four studs from them.
        let [x, y, z] = me.pos.map(|v| v as i64);
        let (x, z) = ((x / STUD + 4) * STUD, (z / STUD) * STUD);
        let under = world.bricks_in([x, y - 200, z], [x + 2 * STUD, y, z + 2 * STUD]);
        let Some(top) = (under.iter().flatten())
            .map(|b| b.pos[1] + world.height(b.shape))
            .max()
        else {
            return world.tell(player, "there's nothing to build it on here");
        };
        self.site = Some(Site {
            at: [x, top, z],
            has: 0,
            wants: high,
        });
        world.tell(player, format!("{high} bricks, coming up"));
        world.wake(0, 1);
    }

    /// Get on with it.
    fn build(&mut self, world: &mut World) {
        let Some(mut site) = self.site else { return };
        for _ in 0..AT_ONCE {
            if site.has < site.wants {
                if let Some(b) = self.block(&site, site.has) {
                    world.place(site.has, b);
                }
                site.has += 1;
            } else if site.has > site.wants {
                site.has -= 1;
                if let Some(b) = self.block(&site, site.has) {
                    world.take(u32::MAX, b);
                }
            }
        }
        if site.has != site.wants {
            world.wake(0, PAUSE);
        }
        self.site = (site.wants > 0 || site.has > 0).then_some(site);
        self.save(world);
    }
}

impl Mod for Tower {
    fn start(world: &mut World, _saved_by: &str) -> Self {
        let kept = world.load("site").filter(|k| k.len() == 32);
        let site = kept.map(|k| {
            let long = |i: usize| i64::from_le_bytes(std::array::from_fn(|j| k[8 * i + j]));
            let short = |i: usize| u32::from_le_bytes(std::array::from_fn(|j| k[24 + 4 * i + j]));
            Site {
                at: [long(0), long(1), long(2)],
                has: short(0).min(MOST),
                wants: short(1).min(MOST),
            }
        });
        world.wake(0, 1);
        let colours = ["red", "yellow", "blue"];
        Tower {
            site,
            brick: world.shape("brick_2x2"),
            colours: colours.iter().filter_map(|c| world.colour(c)).collect(),
        }
    }

    fn hear(&mut self, world: &mut World, event: Event) {
        match event {
            Event::Command { player, words, .. } => self.command(world, player, words.trim()),
            Event::Timer { .. } => self.build(world),
            // Something's in the way: that's as high as it gets.
            Event::Refused { tag, why } if tag != u32::MAX => {
                if let Some(site) = self.site.as_mut().filter(|s| tag < s.has) {
                    world.log(&format!("brick {tag}: {why}"));
                    (site.has, site.wants) = (tag, tag);
                    self.save(world);
                }
            }
            _ => {}
        }
    }
}

brickstead_mod::run!(Tower);
