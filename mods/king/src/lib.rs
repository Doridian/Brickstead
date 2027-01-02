//! King of the Hill. An op stands somewhere and writes `/king start`; whoever's
//! alone near there gets a point a second, and who has 60 first wins. How often
//! everybody has won is kept with the world.

use std::collections::BTreeMap;

use brickstead_mod::{Event, Mod, SECOND, STUD, World};

/// How near one has to be, and how many points win.
const NEAR: f64 = (6 * STUD) as f64;
const WINS: u32 = 60;
/// Seconds from one line with the scores to the next.
const TOLD: u32 = 15;

struct Game {
    hill: [f64; 3],
    points: BTreeMap<u64, u32>,
    king: Option<u64>,
    secs: u32,
}

struct King {
    game: Option<Game>,
}

impl King {
    fn command(&mut self, world: &mut World, player: u64, op: bool, words: &str) {
        match words {
            "start" | "stop" if !op => world.tell(player, "ask an op to start or stop a game"),
            "start" => {
                let here = world.people().into_iter().find(|p| p.id == player);
                let Some(here) = here else { return };
                self.game = Some(Game {
                    hill: here.pos,
                    points: BTreeMap::new(),
                    king: None,
                    secs: 0,
                });
                let name = world.name_of(player).unwrap_or_default();
                world.say(format!(
                    "King of the Hill: be alone where {name} stands. {WINS} seconds of that win"
                ));
                world.wake(0, SECOND);
            }
            "stop" => {
                if self.game.take().is_some() {
                    world.say("King of the Hill is over, and nobody won");
                }
            }
            "" => {
                let n = wins(world, player);
                let now = match &self.game {
                    Some(g) => scores(world, g),
                    None => "there's no game now: /king start".into(),
                };
                world.tell(player, format!("{now}. You have won {n} times"));
            }
            _ => world.tell(player, "/king, /king start or /king stop"),
        }
    }

    /// A second's gone by.
    fn second(&mut self, world: &mut World) {
        let Some(game) = &mut self.game else { return };
        world.wake(0, SECOND);
        game.secs += 1;
        let near = world.people_near(game.hill, NEAR);
        let near: Vec<u64> = (near.iter())
            .filter(|p| p.alive && !p.spectates)
            .map(|p| p.id)
            .collect();
        let king = match near[..] {
            [one] => Some(one),
            _ => None,
        };
        if king != game.king {
            game.king = king;
            if let Some(name) = king.and_then(|k| world.name_of(k)) {
                world.say(format!("{name} has the hill"));
            }
        }
        if let Some(king) = king {
            let points = game.points.entry(king).or_default();
            *points += 1;
            if *points >= WINS {
                let n = wins(world, king) + 1;
                world.save(&format!("{king:x}"), n.to_le_bytes());
                let name = world.name_of(king).unwrap_or_default();
                world.say(format!("{name} is King of the Hill, for the {n}. time"));
                self.game = None;
                return;
            }
        }
        if game.secs.is_multiple_of(TOLD) {
            let line = scores(world, game);
            world.say(line);
        }
    }
}

/// How often this one has won.
fn wins(world: &World, player: u64) -> u32 {
    let kept = world.load(&format!("{player:x}"));
    let bytes = kept.and_then(|k| k.try_into().ok());
    bytes.map_or(0, u32::from_le_bytes)
}

fn scores(world: &World, game: &Game) -> String {
    let mut all: Vec<_> = game.points.iter().collect();
    all.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
    let called = |id| {
        world
            .name_of(id)
            .unwrap_or_else(|| "somebody who left".into())
    };
    let all: Vec<_> = (all.iter().take(5))
        .map(|(id, n)| format!("{} {n}", called(**id)))
        .collect();
    match all.is_empty() {
        true => format!("nobody has a point yet, {WINS} win"),
        false => format!("{} of {WINS}", all.join(", ")),
    }
}

impl Mod for King {
    fn start(_: &mut World, _saved_by: &str) -> Self {
        King { game: None }
    }

    fn hear(&mut self, world: &mut World, event: Event) {
        match event {
            Event::Command { player, op, words } => self.command(world, player, op, words.trim()),
            Event::Timer { .. } => self.second(world),
            _ => {}
        }
    }
}

brickstead_mod::run!(King);
