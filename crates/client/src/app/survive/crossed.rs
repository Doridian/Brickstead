//! Players in one place in survival, at random and with the network slow:
//! building, mining, undoing, setting down, dying, leaving, and the server
//! started again. What there was of each colour there still is, and all know
//! what they carry.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::time::Duration;

use brickstead_common::colour::{
    BARK, BLACK, COPPER, CRYSTAL_BLUE, GLASS, GOLD, LEAF, METAL, PLANKS, RED, ROCK,
};
use brickstead_common::goals::GOALS;
use brickstead_common::lattice::WorldBox;
use brickstead_common::orientation::Orientation;
use brickstead_common::protocol::{ClientEnd, ClientMsg, ServerEnd, ServerMsg, in_process};
use brickstead_common::rules::{Death, Mode, Rules};
use brickstead_common::section::BrickFlags;
use brickstead_server::behind::Behind;
use brickstead_server::{Saves, Server};
use brickstead_worldgen::GEN_VERSION;
use glam::I64Vec3;

use super::*;
use crate::camera::Camera;
use crate::session::Session;

const COLOURS_HAD: [Colour; 10] = [
    RED, ROCK, PLANKS, BARK, METAL, COPPER, GOLD, GLASS, LEAF, BLACK,
];
const PIECES: [&str; 13] = [
    "brick_1x1",
    "brick_2x4",
    "plate_1x2",
    "plate_2x4",
    "slope_2x2",
    "motor",
    "switch_off",
    "wire_connector",
    "gate_and",
    "bed_2x6",
    "seat_2x2",
    "torch",
    "torch_on_wall",
];
/// (With no boats near where one starts, which come and go.)
const WORLD: u64 = 1;
/// How far round there they are at it (units).
const ROUND: i64 = 150;
const TICK: f32 = 1.0 / brickstead_server::TICK_HZ as f32;

/// How much there is of each colour, a part counting as what it's made of.
type Worth = BTreeMap<u16, i64>;

/// What colour `c` counts as: recipes take one wood for another.
fn counted(c: Colour) -> u16 {
    match wanted(c) {
        Some("wood") => PLANKS.0,
        Some(_) => CRYSTAL_BLUE.0,
        _ => c.0,
    }
}

/// What `n` of a piece give when they're taken down.
fn add_piece(to: &mut Worth, reg: &ShapeRegistry, kind: BrickKind, n: u32) {
    if let Cost::Recipe(all) = cost(reg.get(kind.shape).unwrap()) {
        for (c, amount) in all {
            *to.entry(counted(c)).or_default() += (amount * n) as i64;
        }
        return;
    }
    let mut bag = Bag::default();
    bag.gather(reg, kind);
    for (c, amount) in bag.stuff {
        *to.entry(counted(Colour(c))).or_default() += (amount * n) as i64;
    }
}

fn add_bag(to: &mut Worth, reg: &ShapeRegistry, bag: &Bag) {
    for (&c, &n) in &bag.stuff {
        *to.entry(counted(Colour(c))).or_default() += n as i64;
    }
    for (name, &n) in &bag.parts {
        let shape = reg.by_name(name).unwrap();
        add_piece(to, reg, BrickKind { shape, colour: RED }, n);
    }
}

/// Random numbers, the same each time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % n
    }

    fn of<T: Copy>(&mut self, all: &[T]) -> Option<T> {
        (!all.is_empty()).then(|| all[self.roll(all.len())])
    }

    fn within(&mut self, r: i64) -> i64 {
        self.roll(2 * r as usize + 1) as i64 - r
    }
}

struct Player {
    id: u8,
    app: App,
    /// The other ends: of what the game says, and what the server hears.
    game: ServerEnd,
    server: ClientEnd,
    /// On their way, and the tick they arrive in.
    out: VecDeque<(u32, ClientMsg)>,
    came: VecDeque<(u32, ServerMsg)>,
    /// How often they did each thing, for the test to be worth something.
    did: BTreeMap<&'static str, u32>,
    town: HashSet<BrickKey>,
}

impl Player {
    fn join(server: &mut Server, id: u8) -> Self {
        let at = DVec3::Y * 500.0;
        let mut app = App::new(
            Default::default(),
            Session::idle(),
            (at, Camera::new(at)),
            1,
        );
        let (game, end) = Self::link(&mut app, server, id);
        Self {
            id,
            app,
            game,
            server: end,
            out: VecDeque::new(),
            came: VecDeque::new(),
            did: BTreeMap::new(),
            town: HashSet::new(),
        }
    }

    fn link(app: &mut App, server: &mut Server, id: u8) -> (ServerEnd, ClientEnd) {
        let end = server.connect();
        let hello = ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: [id; 16],
        };
        end.send(hello).unwrap();
        end.send(ClientMsg::Reach(4)).unwrap();
        let (ours, game) = in_process();
        app.start(Session::blank(Some(ours)), None);
        (game, end)
    }

    /// The connection's lost, with all that was on its way, and they come
    /// back.
    fn again(&mut self, server: &mut Server) {
        (self.game, self.server) = Self::link(&mut self.app, server, self.id);
        self.out.clear();
        self.came.clear();
    }

    /// Everything up to `tick` arrives; what's said takes `late` ticks.
    fn step(&mut self, tick: u32, late: u32) {
        while let Ok(Some(m)) = self.server.try_recv() {
            self.came.push_back((tick + late, m));
        }
        while self.came.front().is_some_and(|m| m.0 <= tick) {
            self.game.send(self.came.pop_front().unwrap().1).unwrap();
        }
        self.app.take_spawn(Instant::now());
        self.app.hear_server();
        self.app.survive(TICK);
        if let Some(m) = &self.app.survive.mining {
            let at = m.brick.pos.as_dvec3();
            self.app.strike(at, TICK);
        }
        while let Ok(Some(m)) = self.game.try_recv() {
            self.out.push_back((tick + late, m));
        }
        while self.out.front().is_some_and(|m| m.0 <= tick) {
            self.server.send(self.out.pop_front().unwrap().1).unwrap();
        }
    }

    fn is_quiet(&self) -> bool {
        self.came.is_empty()
            && self.out.is_empty()
            && self.app.survive.mining.is_none()
            && self.app.session.is_loaded()
    }

    /// What stands here that isn't the land's, up to `far` off.
    fn standing(&self, far: i64) -> Vec<Brick> {
        let t = self.app.session.terrain().unwrap();
        let mid = self.app.spawn.as_i64vec3().with_x(0).with_z(0);
        let round = WorldBox {
            min: mid - I64Vec3::new(far, 1000, far),
            max: mid + I64Vec3::new(far, 1000, far),
        };
        let mut out = Vec::new();
        t.world().query(t.registry(), round, |_, b| {
            // (Plants in the way of anything are lost.)
            let soft = t.registry().get(b.kind.shape).unwrap().is_soft();
            if !soft && !b.flags.contains(BrickFlags::NATURAL) {
                out.push(b);
            }
        });
        out.sort_by_key(|b| (b.pos.to_array(), b.kind.shape.0));
        out
    }

    /// The same, but for the town that's there anyway.
    fn built(&self) -> Vec<Brick> {
        let mut all = self.standing(2 * ROUND);
        all.retain(|b| !self.town.contains(&b.key()));
        all
    }

    /// Somewhere near for a piece of `kind`, on the ground or on what's been
    /// built.
    fn place_for(&self, dice: &mut Dice, built: &[Brick], kind: BrickKind) -> Option<EditOp> {
        let t = self.app.session.terrain()?;
        for _ in 0..40 {
            let on = match dice.of(built).filter(|_| dice.roll(4) > 0) {
                Some(b) => b.pos,
                None => {
                    let (x, z) = (dice.within(ROUND), dice.within(ROUND));
                    let from = DVec3::new(x as f64, self.app.spawn.y + 200.0, z as f64);
                    let (.., far) = t.raycast_firm(from, DVec3::NEG_Y, 1000.0)?;
                    I64Vec3::new(x, (from.y - far).round() as i64, z)
                }
            };
            let by = I64Vec3::new(dice.within(4), dice.within(3), dice.within(4));
            let grid = I64Vec3::new(10, 4, 10);
            let w = WireBrick {
                shape: kind.shape.0,
                colour: kind.colour.0,
                pos: ((on.div_euclid(grid) + by) * grid).to_array(),
                orient: Orientation::yaw(dice.roll(4) as u8).index(),
                state: 0,
            };
            if w.brick(t.registry()).is_some_and(|b| t.can_place(&b)) {
                return Some(EditOp::Place(w));
            }
        }
        None
    }

    fn build(&mut self, dice: &mut Dice, piece: &str) -> bool {
        let reg = self.app.session.terrain().unwrap().registry();
        let kind = BrickKind {
            shape: reg.by_name(piece).unwrap(),
            colour: dice.of(&COLOURS_HAD).unwrap(),
        };
        let op = self.place_for(dice, &self.built(), kind);
        let op = op.filter(|op| self.app.can_do(*op));
        if let Some(op) = op {
            self.app.edit(op);
        }
        op.is_some()
    }

    /// Do something, at random.
    fn act(&mut self, dice: &mut Dice) {
        if self.app.session.terrain().is_none() || self.app.survive.mining.is_some() {
            return;
        }
        if self.app.is_dead() {
            self.app.get_up();
            return;
        }
        let what = match dice.roll(40) {
            0..=15 => {
                let piece = dice.of(&PIECES).unwrap();
                if !self.build(dice, piece) {
                    return;
                }
                "build"
            }
            16..=25 => {
                let Some(b) = dice.of(&self.built()) else {
                    return;
                };
                self.app.start_mining(b);
                "mine"
            }
            26..=28 => {
                let just = |b: &Brick| self.app.just_built(&WireBrick::new(b));
                let all: Vec<_> = self.built().into_iter().filter(just).collect();
                let Some(b) = dice.of(&all) else {
                    return;
                };
                self.app.edit(EditOp::Remove(WireBrick::new(&b)));
                "take down"
            }
            29..=32 => {
                self.app.undo(dice.roll(3) == 0);
                "undo"
            }
            33..=36 => {
                let loose = self.app.session.terrain().unwrap().loose();
                let ids: Vec<u32> = loose.iter().map(|c| c.0).collect();
                let Some(id) = dice.of(&ids) else {
                    return;
                };
                self.app.session.settle(id);
                "set down"
            }
            37 => {
                let reg = self.app.session.terrain().unwrap().registry();
                let tool = dice
                    .of(&["glider", "compass", "ice_picks", "flashlight"])
                    .unwrap();
                self.app.session.make(reg.by_name(tool).unwrap());
                "make"
            }
            38 if dice.roll(3) == 0 => {
                self.app.session.hurt(Harm::Fall, 40);
                "die"
            }
            _ => return,
        };
        *self.did.entry(what).or_default() += 1;
    }

    /// All there is in the world that they see, and in their bag.
    fn worth(&self) -> (Worth, Worth) {
        let t = self.app.session.terrain().unwrap();
        let (mut world, mut bag) = (Worth::new(), Worth::new());
        // (Falling, it may have rolled some way. Further off boats come in.)
        let near = |b: &Brick| b.pos.x.abs().max(b.pos.z.abs()) < 8 * ROUND;
        let loose = t.loose().into_iter().flat_map(|c| c.1).filter(near);
        for b in self.standing(8 * ROUND).into_iter().chain(loose) {
            add_piece(&mut world, t.registry(), b.kind, 1);
        }
        add_bag(&mut bag, t.registry(), self.app.session.bag());
        (world, bag)
    }
}

struct Game {
    server: Server,
    all: Vec<Player>,
    tick: u32,
    began: Instant,
}

impl Game {
    fn step(&mut self, mut late: impl FnMut(&Player) -> u32) {
        self.tick += 1;
        self.server.tick();
        for p in &mut self.all {
            let late = late(p);
            // (In order, whatever takes longer.)
            let from = |q: Option<u32>| q.map_or(0, |t| t.saturating_sub(self.tick));
            let late = late.max(from(p.came.back().map(|m| m.0)));
            let late = late.max(from(p.out.back().map(|m| m.0)));
            p.step(self.tick, late);
        }
    }

    /// Till nothing's on its way any more.
    fn settle(&mut self) {
        let mut quiet = 0;
        while quiet < 30 {
            self.step(|_| 0);
            quiet = if self.all.iter().all(Player::is_quiet) {
                quiet + 1
            } else {
                0
            };
            assert!(self.began.elapsed() < Duration::from_secs(600), "stuck");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// All that was given to them for their goals.
    fn gifts(&self) -> Worth {
        let (mut sum, reg) = (Worth::new(), ShapeRegistry::builtin());
        for p in &self.all {
            let goals = p.app.session.goals();
            for goal in GOALS.iter().filter(|g| goals.is_done(g)) {
                add_bag(&mut sum, &reg, &goal.gift());
            }
        }
        sum
    }

    /// All there is, once everyone's got up and has fetched their bag.
    fn worth(&mut self, when: &str) -> Worth {
        self.settle();
        for _ in 0..60 {
            self.all.iter_mut().for_each(|p| p.app.get_up());
            self.step(|_| 0);
        }
        for k in 0..self.all.len() {
            for at in self.all[k].app.session.dropped().to_vec() {
                self.all[k].app.camera.pos = at + DVec3::Y * 56.0;
                let there = ClientMsg::Position(at + DVec3::Y * 56.0);
                self.all[k].server.send(there).unwrap();
                (0..15).for_each(|_| self.step(|_| 0));
            }
        }
        self.settle();
        assert_eq!(self.all[0].app.session.dropped(), [], "{when}: left lying");
        let (world, mut sum) = self.all[0].worth();
        for (c, n) in &world {
            *sum.entry(*c).or_default() += n;
        }
        for p in &self.all[1..] {
            let (theirs, bag) = p.worth();
            assert_eq!(theirs, world, "{when}: {} sees another world", p.id);
            for (c, n) in bag {
                *sum.entry(c).or_default() += n;
            }
        }
        sum
    }
}

/// With `breaking`, for a minute or so: small bits are cleared after two.
fn live_together(seed: u64, rounds: u32, breaking: bool) {
    let name = format!("brickstead-crossed-{seed}-{}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    let saves = || -> Option<Box<dyn Saves>> { Some(Box::new(Behind::open(&dir).unwrap())) };
    let mut dice = Dice(seed);
    let mut server = Server::new(WORLD, saves());
    let all = (1..4).map(|id| Player::join(&mut server, id)).collect();
    let mut g = Game {
        server,
        all,
        tick: 0,
        began: Instant::now(),
    };
    g.settle();
    let town: HashSet<_> = g.all[0].built().iter().map(|b| b.key()).collect();
    g.all.iter_mut().for_each(|p| p.town = town.clone());
    // What they'll live on.
    let mut heap = 0;
    while heap < 90 {
        heap += u32::from(g.all[0].build(&mut dice, "brick_2x4"));
        g.step(|_| 0);
    }
    g.server.set_rules(Rules {
        breaking,
        death: Death::Drop,
        ..Rules::new(Mode::Survival)
    });
    println!("built after {:?}", g.began.elapsed());
    let mut had = g.worth("before");
    // (On a slow machine a storm may have come by till here: what they got
    // for that they have.)
    for (c, n) in g.gifts() {
        *had.entry(c).or_default() -= n;
    }
    for round in 0..rounds {
        for k in 0..g.all.len() {
            if dice.roll(3) == 0 {
                g.all[k].act(&mut dice);
            }
            if dice.roll(400) == 0 {
                g.all[k].again(&mut g.server);
            }
        }
        g.step(|_| 1 + dice.roll(8) as u32);
        if round == rounds / 2 {
            // Stopped with all that's going on, and started again.
            g.server = Server::new(WORLD, None);
            g.server = Server::new(WORLD, saves());
            for p in &mut g.all {
                p.again(&mut g.server);
            }
        }
    }
    println!("lived after {:?}", g.began.elapsed());
    let has = g.worth("after");
    // (Given to them for their goals.)
    for (c, n) in g.gifts() {
        *had.entry(c).or_default() += n;
    }
    let did: Vec<_> = g.all.iter().map(|p| &p.did).collect();
    println!("seed {seed}, {:?}: {did:?}", g.began.elapsed());
    assert_eq!(has, had, "seed {seed}");
    // And what they think they carry is what they do.
    let bags = |g: &Game| -> Vec<Bag> {
        let bag = |p: &Player| p.app.session.bag().clone();
        g.all.iter().map(bag).collect()
    };
    let same = (0..5).any(|_| {
        let (thought, given) = (bags(&g), g.gifts());
        for p in &mut g.all {
            p.again(&mut g.server);
        }
        g.settle();
        // (Looked at again if a storm came by meanwhile, and they got that
        // goal's gift for it.)
        let same = g.gifts() == given;
        assert!(!same || bags(&g) == thought, "seed {seed}: {thought:?}");
        same
    });
    assert!(same, "seed {seed}: goals all the time");
    drop(g);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn nothing_is_made_or_lost_among_players_at_once() {
    live_together(5, 500, true);
}

/// With `SEED` that one only.
#[test]
#[ignore = "takes long"]
fn nothing_is_made_or_lost_among_players_for_long() {
    let from = std::env::var("SEED").ok().and_then(|s| s.parse().ok());
    let mut failed = Vec::new();
    for seed in from.map_or(1..21, |s| s..s + 1) {
        if std::panic::catch_unwind(|| {
            live_together(seed, 1000, true);
            live_together(seed, 6000, false);
        })
        .is_err()
        {
            failed.push(seed);
        }
    }
    assert!(failed.is_empty(), "{failed:?}");
}
