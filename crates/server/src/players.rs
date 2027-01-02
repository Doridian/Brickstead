//! Players: joining, what their clients say, and telling them of one
//! another.

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use brickstead_common::auth::Player;
use brickstead_common::goals::Feat;
use brickstead_common::lattice::{SECTION_SIZE, SectionPos};
use brickstead_common::layer::{self, Layer, Mask, Slab};
use brickstead_common::protocol::Weigh;
use brickstead_common::protocol::{
    self, ClientEnd, ClientMsg, EditOp, HandLight, Holding, PlayerId, PlayerNews, PlayerState,
    Posture, ServerEnd, ServerMsg, Sighting, sighted_every,
};
use brickstead_worldgen::GEN_VERSION;
use glam::{DVec3, I64Vec3, IVec2, IVec3};

use crate::mods::Did;
use crate::post::{Letter, Post};
use crate::roster::Line;
use crate::saving::Seen;
use crate::streaming::retarget;
use crate::survival::AtWork;
use crate::{
    CHAT_TICKS, LEAST_RADIUS, PLAYERS_INTERVAL, SPAWN_HEIGHT, STREAM_HEIGHT, STREAM_RADIUS, Server,
};

/// Of one player over the network, so many messages are heard in a tick at
/// most, and for so long: a game says a few a frame.
const MOST_HEARD: usize = 1000;
const HEARING: Duration = Duration::from_millis(8);
/// Whoever's fallen behind by so many messages is sent no more of the land
/// till they've caught up, and by so many isn't there any more. (They come
/// out of memory, and somebody might never take them.)
pub(crate) const BEHIND: usize = 4096;
pub(crate) const FAR_BEHIND: usize = 100_000;
/// Nor while so many bytes of land wait to go: whatever's said after them, as
/// what came of an edit, has to wait for them too.
pub(crate) const LAND_WAITING: usize = 64 << 10;

pub(crate) struct Client {
    pub end: ServerEnd,
    pub id: u32,
    /// Who they've proved to be, over the network. None is the player
    /// whose own computer this is, who needn't.
    pub proven: Option<Player>,
    pub ip: Option<IpAddr>,
    /// The network between, if there is any.
    pub line: Option<Arc<Line>>,
    /// What to call them.
    pub name: String,
    /// Lasting identity, once the client has said hello.
    pub player: Option<PlayerId>,
    /// Eye position, once the client has said.
    pub pos: Option<DVec3>,
    pub yaw: f32,
    pub pitch: f32,
    /// The tool in their hand.
    pub holding: Holding,
    pub fire: crate::shots::Fire,
    /// The file of a pack's they've asked for.
    pub getting: Option<crate::packs::Getting>,
    pub light: HandLight,
    /// Standing, crouched or lying down.
    pub posture: Posture,
    /// The others as they were last told of them, by id.
    pub players: Vec<Sighting>,
    /// The column round which they've been told what's lit (`lit.rs`); none:
    /// of all there is.
    pub lit_round: Option<IVec2>,
    /// Column the client is in, once it has said where it is.
    pub centre: Option<IVec2>,
    /// The section it's in.
    pub at: Option<IVec3>,
    /// The first and last sections they could get at from where they are,
    /// and one further to show those with.
    pub round: Option<(IVec3, IVec3)>,
    /// The layers it's near enough, up and down, to be sent, from the
    /// bottom up.
    pub near: Vec<Layer>,
    /// How far off columns are sent, and forgotten one further.
    pub radius: i32,
    /// Columns sent (completely or in part), and how much of each.
    pub sent: HashMap<Slab, Sent>,
    /// Columns still to send, nearest first.
    pub pending: Vec<Slab>,
    /// What they've been sent of what's changed far off.
    pub far: crate::far::Told,
    /// Not there any more: seen off at the end of the tick's messages.
    pub gone: bool,
    /// We hung up on them, and said why: nothing they still say counts.
    pub kicked: bool,
    /// The tick of the client's last chat line, against flooding.
    pub chatted: Option<u64>,
    /// The tick a place was last looked for to set something upright for them.
    pub righted: Option<u64>,
    /// The tick they last set down something copied.
    pub pasted: Option<u64>,
    /// What they're mining, and all else survival needs to know.
    pub at_work: AtWork,
    pub waiting: crate::waiting::Waiting,
    /// What they're building much at once.
    pub works: crate::works::Works,
    /// What their menus show of running the server.
    pub desk: crate::running::Desk,
    /// What's to be sent.
    pub out: Vec<ServerMsg>,
    /// How many bytes of land there are in that.
    pub land_out: usize,
    /// Who sends it, if they're not in this same process: then it's quick.
    pub post: Option<Post>,
}

/// What a client has of a slab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sent {
    /// All from this section up.
    DownTo(i32),
    /// These of a storey of the deep.
    Of(Mask),
}

/// How far (units) somebody could change the world from where their eye is,
/// and a bit to spare.
const ARM: f64 = 200.0;

/// Whether `msg` asks for something to be done in the world, which isn't for
/// those who only look on.
fn does_something(msg: &ClientMsg) -> bool {
    match msg {
        ClientMsg::Hello { .. }
        | ClientMsg::Chat(_)
        | ClientMsg::Want(_)
        | ClientMsg::Reach(_)
        | ClientMsg::Position(_)
        | ClientMsg::Keep(_)
        | ClientMsg::Look { .. }
        | ClientMsg::Hold(..)
        | ClientMsg::Pose(_)
        | ClientMsg::Leave
        // (Who may do what is seen to there.)
        | ClientMsg::Admin(_)
        | ClientMsg::Resend { .. } => false,
        ClientMsg::Greet { .. }
        | ClientMsg::Board(_)
        | ClientMsg::Rest(_)
        | ClientMsg::BoardConstruct { .. }
        | ClientMsg::Settle { .. }
        | ClientMsg::Cut { .. }
        | ClientMsg::Work(_)
        | ClientMsg::Untie { .. }
        | ClientMsg::Drive(_)
        | ClientMsg::Toggle(_)
        | ClientMsg::Push { .. }
        | ClientMsg::Edit(..)
        | ClientMsg::Mine(_)
        | ClientMsg::Hurt(..)
        | ClientMsg::Rise
        | ClientMsg::Make(_)
        | ClientMsg::Shoot(_)
        | ClientMsg::Hit(_)
        | ClientMsg::Touch(_)
        | ClientMsg::HitFoe(_) => true,
    }
}

impl Drop for Client {
    /// What was said to them last (why they're hung up on) still goes.
    fn drop(&mut self) {
        self.flush();
    }
}

impl Client {
    /// To go at the end of the tick, with all else there is by then: each
    /// client has a task to be woken for what comes.
    pub(crate) fn send(&mut self, msg: ServerMsg) {
        self.land_out += msg.land();
        self.out.push(msg);
    }

    /// Whether land, or a piece of a file, is still on its way to them.
    pub(crate) fn has_any_to_take(&self) -> bool {
        self.end.land_unsent() + self.land_out > 0 || self.end.unsent() > BEHIND
    }

    /// Whether there's no use in sending them more land yet.
    pub(crate) fn has_enough_to_take(&self) -> bool {
        let land = self.end.land_unsent() + self.land_out;
        self.proven.is_some() && (self.end.unsent() > BEHIND || land > LAND_WAITING)
    }

    /// What there is to send, for the thread that does (`post.rs`); none
    /// if it's to be sent from here.
    pub(crate) fn letter(&mut self) -> Option<Letter> {
        self.land_out = 0;
        self.post.as_ref()?;
        (!self.out.is_empty()).then(|| (self.end.sender(), std::mem::take(&mut self.out)))
    }

    /// Send what there is.
    pub(crate) fn flush(&mut self) {
        if let Some(letter) = self.letter()
            && let Some(post) = &self.post
        {
            post.send(vec![letter]);
        }
        for msg in self.out.drain(..) {
            if self.end.send(msg).is_err() {
                self.gone = true;
            }
        }
        if self.proven.is_some() && !self.gone && self.end.unsent() > FAR_BEHIND {
            log::info!("{} takes nothing any more: hung up", self.name);
            self.gone = true;
        }
    }

    /// Hang up on them, saying why.
    pub(crate) fn kick(&mut self, why: &str) {
        self.send(ServerMsg::Kicked(why.into()));
        self.gone = true;
        self.kicked = true;
    }

    /// How far down slab `col` is needed for the client to have what's
    /// round it, however deep it is: the section under the one it's in, and
    /// one more to mesh that with. `i32::MAX` away from it.
    pub(crate) fn down_to(&self, col: Slab) -> i32 {
        match self.at {
            Some(at)
                if Layer::of(at.y) == col.0
                    && (at.x - col.1.x).abs() <= 2
                    && (at.z - col.1.y).abs() <= 2 =>
            {
                at.y - 2
            }
            // (Up through the last of the deep into the ground.)
            Some(at) if Layer::of(at.y).is_deep() && self.has_round(col.1) => match self.round {
                Some((lo, hi)) if Layer::of(hi.y) == col.0 => lo.y,
                _ => i32::MAX,
            },
            _ => i32::MAX,
        }
    }

    /// Whether column `at` is in their `round`.
    fn has_round(&self, at: IVec2) -> bool {
        self.round
            .is_some_and(|(lo, hi)| (lo.x..=hi.x).contains(&at.x) && (lo.z..=hi.z).contains(&at.y))
    }

    /// The sections of a storey of the deep that are in their `round`: solid
    /// or not, they're what there is behind what's being dug.
    pub(crate) fn round_in(&self, storey: Layer, at: IVec2) -> Mask {
        match self.round {
            Some((lo, hi)) if self.has_round(at) => layer::mask(storey, lo.y, hi.y),
            _ => 0,
        }
    }
}

impl Server {
    /// Connect an in-process client: trusted to say who it is, and an op.
    /// Those from elsewhere [`join`](Self::join).
    pub fn connect(&mut self) -> ClientEnd {
        let (client, server) = protocol::in_process();
        self.join_here(server);
        client
    }

    /// Let in the game at the other end of `end`, in the same process.
    pub fn join_here(&mut self, end: ServerEnd) {
        self.add_client(end, None);
    }

    pub(crate) fn add_client(&mut self, end: ServerEnd, who: Option<(Player, IpAddr)>) {
        self.next_id += 1;
        let (proven, ip) = who.unzip();
        let post = (proven.is_some()).then(|| self.post.get_or_insert_with(Post::new).clone());
        self.clients.push(Client {
            end,
            id: self.next_id,
            name: proven
                .as_ref()
                .map_or_else(|| format!("player {}", self.next_id), |p| p.name.clone()),
            proven,
            ip,
            line: None,
            player: None,
            pos: None,
            yaw: 0.0,
            pitch: 0.0,
            holding: Holding::Nothing,
            fire: Default::default(),
            getting: None,
            light: HandLight::None,
            posture: Posture::default(),
            players: Vec::new(),
            lit_round: None,
            centre: None,
            at: None,
            round: None,
            near: Vec::new(),
            radius: STREAM_RADIUS,
            sent: HashMap::new(),
            pending: Vec::new(),
            far: Default::default(),
            gone: false,
            kicked: false,
            chatted: None,
            righted: None,
            pasted: None,
            at_work: AtWork::default(),
            waiting: Default::default(),
            works: Default::default(),
            desk: Default::default(),
            out: Vec::new(),
            land_out: 0,
            post,
        });
    }

    /// Where players start: above the ground at the origin.
    pub fn spawn(&self) -> DVec3 {
        let ground = self.wg.surface_height(0, 0);
        DVec3::new(0.0, (ground + SPAWN_HEIGHT) as f64, 0.0)
    }

    /// The same for client `i`, a step or more from anyone who's still
    /// there.
    pub(crate) fn free_spawn(&self, i: usize) -> DVec3 {
        let at = |x: i64, z: i64| {
            let y = self.wg.surface_height(x, z) + SPAWN_HEIGHT;
            DVec3::new(x as f64, y as f64, z as f64)
        };
        let taken = |p: DVec3| {
            let others = self
                .clients
                .iter()
                .enumerate()
                .filter(|(k, c)| *k != i && !c.gone && !self.spectates(*k));
            let mut eyes = others.filter_map(|(_, c)| c.pos);
            eyes.any(|q| (q - p).with_y(0.0).length() < 60.0)
        };
        // Round the usual place, further and further out.
        const ROUND: [(i64, i64); 8] = [
            (1, 0),
            (0, 1),
            (-1, 0),
            (0, -1),
            (1, 1),
            (-1, 1),
            (-1, -1),
            (1, -1),
        ];
        let around = (1..=4).flat_map(|r| ROUND.map(|(x, z)| at(80 * r * x, 80 * r * z)));
        std::iter::once(self.spawn())
            .chain(around)
            .find(|&p| !taken(p))
            .unwrap_or_else(|| self.spawn())
    }

    /// Hear what client `i` has said since: all of it, but of one over the
    /// network no more than there's time for, or nobody else would get any.
    /// The rest waits for the next tick.
    pub(crate) fn hear(&mut self, i: usize) {
        // (Theirs alone are timed: a browser's own world has no such clock.)
        let since = (self.clients[i].proven.is_some()).then(Instant::now);
        let mut heard = 0;
        while !self.clients[i].kicked {
            if since.is_some_and(|t| heard >= MOST_HEARD || t.elapsed() > HEARING) {
                break;
            }
            heard += 1;
            match self.clients[i].end.try_recv() {
                Ok(Some(msg)) => self.handle(i, msg),
                Ok(None) => break,
                Err(protocol::Disconnected) => {
                    self.clients[i].gone = true;
                    break;
                }
            }
        }
    }

    /// Forget who's gone, and tell the others. (Of whoever was kicked
    /// they've heard.)
    pub(crate) fn see_off(&mut self) {
        for i in 0..self.clients.len() {
            if self.clients[i].gone {
                self.stop_works(i);
            }
        }
        let gone: Vec<Client> = self.clients.extract_if(.., |c| c.gone).collect();
        for c in gone {
            self.comings += 1;
            self.release(c.id);
            self.mods_hear_left(c.player);
            if !c.kicked {
                log::info!("{} left", c.name);
                if c.player.is_some() {
                    self.chat(format!("{} left", c.name));
                }
            }
        }
    }

    pub(crate) fn handle(&mut self, i: usize, msg: ClientMsg) {
        let acts = matches!(
            msg,
            ClientMsg::Settle { .. }
                | ClientMsg::Cut { .. }
                | ClientMsg::Work(_)
                | ClientMsg::Untie { .. }
                | ClientMsg::Push { .. }
                | ClientMsg::Greet { .. }
                | ClientMsg::Touch(_)
        );
        if acts && !self.alive(i) {
            return;
        }
        let c = &self.clients[i];
        match &msg {
            // Over the network, once: it's answered with all there is.
            ClientMsg::Hello { .. } if c.proven.is_some() && c.player.is_some() => return,
            ClientMsg::Hello { .. } => {}
            // Nothing before hello from strangers.
            _ if c.proven.is_some() && c.player.is_none() => return,
            _ => {}
        }
        if does_something(&msg) && self.spectates(i) {
            // (They count on it if they hear nothing.)
            if let ClientMsg::Edit(seq, _) = msg {
                self.clients[i].send(ServerMsg::Rejected { seq });
            }
            return;
        }
        match msg {
            ClientMsg::Hello {
                gen_version,
                player,
            } => self.hello(i, gen_version, player),
            ClientMsg::Greet { animal } => {
                let now = self.fauna_now();
                if let Some(said) = self.fauna.greet(self.clients[i].id, animal, now) {
                    self.clients[i].send(ServerMsg::Chat(said));
                    self.did(i, Feat::Greeted);
                }
            }
            ClientMsg::Chat(text) => {
                let c = &mut self.clients[i];
                // Only from players who've said hello, at most a few a second.
                if c.player.is_none() || c.chatted.is_some_and(|t| self.ticks < t + CHAT_TICKS) {
                    return;
                }
                c.chatted = Some(self.ticks);
                let text: String = text
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(protocol::CHAT_MAX)
                    .collect();
                let text = text.trim();
                if let Some(command) = text.strip_prefix('/') {
                    self.command(i, command);
                } else if !text.is_empty() {
                    let line = format!("{}: {text}", c.name);
                    log::info!("{line}");
                    self.chat(line);
                }
            }
            ClientMsg::Reach(r) => {
                let c = &mut self.clients[i];
                let r = (r as i32).clamp(LEAST_RADIUS, STREAM_RADIUS);
                if std::mem::replace(&mut c.radius, r) != r {
                    // As if they'd just come there, once they next say where.
                    c.centre = None;
                }
            }
            ClientMsg::Position(p) => {
                if self.could_be(i, p) {
                    self.moved(i, p);
                }
            }
            ClientMsg::Keep(kept) => {
                if let Some(player) = self.clients[i].player
                    && kept.sane()
                    && self.kept.get(&player) != Some(&kept)
                {
                    self.kept.insert(player, kept);
                    self.seen_unsaved = true;
                }
            }
            ClientMsg::Look { yaw, pitch } => {
                if yaw.is_finite() && pitch.is_finite() {
                    let looks_on = self.spectates(i);
                    let c = &mut self.clients[i];
                    (c.yaw, c.pitch) = (yaw, pitch);
                    if !looks_on && let Some(seen) = c.player.and_then(|p| self.seen.get_mut(&p)) {
                        seen.yaw = yaw;
                        self.seen_unsaved = true;
                    }
                }
            }
            ClientMsg::Hold(holding, light) => {
                let c = &mut self.clients[i];
                c.light = light;
                let there = match holding {
                    Holding::Given { thing, .. } => (thing as usize) < self.packs.now.things.len(),
                    _ => true,
                };
                if there && c.pos.is_some_and(|eye| holding.sane(eye)) {
                    c.fire.hold(holding);
                    c.holding = holding;
                }
            }
            ClientMsg::Pose(posture) => self.clients[i].posture = posture,
            ClientMsg::Board(seat) => self.board(i, seat),
            ClientMsg::Rest(bed) => self.rest(i, bed),
            ClientMsg::BoardConstruct { id, seat } => self.board_construct(i, id, seat),
            ClientMsg::Settle { id } => self.settle(i, id),
            ClientMsg::Cut { id } => self.cut(i, id),
            ClientMsg::Untie { id, rope } => self.untie(i, id, rope),
            ClientMsg::Drive(input) => {
                let id = self.clients[i].id;
                let driven = self
                    .constructs
                    .iter_mut()
                    .find(|c| c.ride.as_ref().is_some_and(|r| r.client == id));
                if let Some(c) = driven {
                    c.input = input;
                }
            }
            ClientMsg::Leave => {
                let id = self.clients[i].id;
                self.release(id);
            }
            ClientMsg::Toggle(w) => {
                if !self.may_use(i, w.position()) {
                    return;
                }
                let was = self.brick_there(&w);
                if self.toggle(w) {
                    self.did(i, Feat::Switched);
                    let is = was.and_then(|b| brickstead_common::power::flipped(&self.reg, &b));
                    if let Some(b) = is {
                        self.mods_hear(i, Did::Used, &b);
                    }
                }
            }
            ClientMsg::Push { id, at, dir, speed } => {
                let at = DVec3::from_array(at);
                let dir = glam::Vec3::from_array(dir).as_dvec3();
                self.push(i, id, at, dir, speed);
            }

            ClientMsg::Resend { x, z, layer } => {
                let c = &mut self.clients[i];
                let col = (layer, IVec2::new(x, z));
                if c.sent.remove(&col).is_some() {
                    // Next in line.
                    c.pending.push(col);
                }
            }
            ClientMsg::Edit(seq, op) => self.asks(i, seq, op),
            ClientMsg::Mine(brick) => self.mine(i, brick),
            ClientMsg::Hurt(harm, halves) => self.hurt_self(i, harm, halves),
            ClientMsg::Rise => self.rise(i),
            ClientMsg::Make(shape) => self.make(i, shape),
            ClientMsg::Shoot(dir) => self.shoot(i, dir),
            ClientMsg::Hit(id) => self.hit(i, id),
            ClientMsg::HitFoe(id) => self.hit_foe(i, id),
            ClientMsg::Admin(ask) => self.run(i, ask),
            ClientMsg::Work(said) => self.hear_work(i, said),
            ClientMsg::Touch(touch) => self.touch(i, touch),
            ClientMsg::Want(file) => self.wants(i, file),
        }
    }

    /// Client `i` asks for edit `op`, their number `seq`: make it if it
    /// can be. False if not, which they're told.
    pub(crate) fn edit(&mut self, i: usize, seq: u32, op: EditOp) -> bool {
        let mut freed = Vec::new();
        let brick = match op {
            EditOp::Place(w) => w.brick(&self.reg).map(|b| (Did::Placed, b)),
            EditOp::Remove(w) => self.brick_there(&w).map(|b| (Did::Broke, b)),
            _ => None,
        };
        let applied = self.apply(op, &mut freed);
        log::debug!(
            "edit {op:?}: {}",
            if applied.is_some() {
                "applied"
            } else {
                "refused"
            }
        );
        let Some((section, from_version)) = applied else {
            self.clients[i].send(ServerMsg::Rejected { seq });
            return false;
        };
        self.broadcast_edit(section, from_version, op, Some((i, seq)));
        let cutter = self.clients[i].pos;
        self.detach_unsupported(freed, cutter);
        if let Some((did, b)) = brick {
            self.mods_hear(i, did, &b);
        }
        true
    }

    /// Client `i` says who they are: tell them all there is, and others that
    /// they're here.
    fn hello(&mut self, i: usize, gen_version: u16, player: PlayerId) {
        if gen_version != GEN_VERSION {
            // What it generates itself (`SectionData::Pristine`) won't be
            // the land there is here.
            log::warn!("client has generator v{gen_version}, server v{GEN_VERSION}");
        }
        let player = match &self.clients[i].proven {
            Some(p) => p.id,
            None => player,
        };
        let seen = self.seen.get(&player).copied();
        log::info!(
            "{} joined{}",
            self.clients[i].name,
            if seen.is_some() { " again" } else { "" }
        );
        let again = self.clients[i].player.replace(player).is_some();
        let (seed, day) = (self.seed, self.days());
        if let Some(s) = seen {
            self.clients[i].yaw = s.yaw;
        }
        let spawn = seen.map_or_else(|| self.free_spawn(i), |s| DVec3::from_array(s.pos));
        // (Before all else: how they read the rest goes by it.)
        if !self.packs.now.things.is_empty() {
            let things = self.packs.now.things.clone();
            self.clients[i].send(ServerMsg::Packs(things));
        }
        if let Some(sounds) = self.packs.now.told_sounds() {
            self.clients[i].send(sounds);
        }
        let freed = seen.and_then(|_| self.out_of_the_rock(i, spawn));
        let spawn = freed.unwrap_or(spawn);
        self.clients[i].send(ServerMsg::Welcome {
            seed,
            gen_version: GEN_VERSION,
            spawn,
            yaw: seen.map(|s| s.yaw),
            kept: self.kept.get(&player).cloned(),
            day,
        });
        let rules = self.rules_for(i);
        self.clients[i].send(ServerMsg::Rules(rules));
        if freed.is_some() {
            let line = "there's rock where you were: you've been brought out of it";
            self.clients[i].send(ServerMsg::Chat(line.into()));
        }
        if rules.survival() {
            // They're there whatever they say next.
            self.moved(i, spawn);
        }
        self.tell_desk(i);
        self.tell_life(i);
        let weather = self.weather();
        self.clients[i].send(weather);
        let all = |set: &brickstead_common::quick::Set<I64Vec3>| {
            set.iter().map(|p| p.to_array()).collect()
        };
        let lit = ServerMsg::Lit {
            reset: true,
            lamps_on: all(self.grid.lit_lamps()),
            lamps_off: Vec::new(),
            pipes: self
                .grid
                .lit_pipes()
                .iter()
                .map(|(p, &l)| (p.to_array(), l))
                .collect(),
            spins: self
                .grid
                .spinning()
                .iter()
                .map(|(p, &w)| (p.to_array(), w))
                .collect(),
            batteries: self
                .grid
                .levels()
                .iter()
                .map(|(p, &l)| (p.to_array(), l))
                .collect(),
            looks: self
                .grid
                .looks()
                .iter()
                .map(|(p, l)| (p.to_array(), l.0))
                .collect(),
        };
        self.clients[i].send(lit);
        self.clients[i].lit_round = None;
        self.clients[i].send(self.beams.all());
        self.clients[i].send(self.breakers.all());
        for c in &self.constructs {
            for msg in c.spawned_msgs(&self.physics) {
                self.clients[i].send(msg);
            }
        }
        let names = self
            .clients
            .iter()
            .filter(|c| c.player.is_some() && !c.gone)
            .map(|c| (c.id, c.name.clone()))
            .collect();
        self.clients[i].send(ServerMsg::Names(names));
        if !again {
            let (id, name) = (self.clients[i].id, self.clients[i].name.clone());
            for c in &mut self.clients {
                if c.player.is_some() && !c.gone && c.id != id {
                    c.send(ServerMsg::Names(vec![(id, name.clone())]));
                }
            }
            self.chat(format!("{name} joined"));
            self.mods_hear_joined(i);
        }
    }

    /// Client `i` is at `p` (their eye).
    pub(crate) fn moved(&mut self, i: usize, p: DVec3) {
        let s = SectionPos::containing(p.floor().as_i64vec3()).0;
        let centre = IVec2::new(s.x, s.z);
        let looks_on = self.spectates(i);
        let c = &mut self.clients[i];
        c.pos = Some(p);
        // (Those who only look on come back to where they began.)
        if let Some(player) = c.player.filter(|_| !looks_on) {
            let yaw = c.yaw;
            // (Where their eye is standing there, as they'll do
            // when they come back.)
            let up = Posture::Standing.eye() - c.posture.eye();
            let p = p + DVec3::Y * up;
            self.seen.insert(
                player,
                Seen {
                    pos: p.to_array(),
                    yaw,
                },
            );
            self.seen_unsaved = true;
        }
        let c = &mut self.clients[i];
        // Kept a little further off than they're sent from, so
        // hovering at the edge doesn't send them over and over.
        const SLACK: f64 = SECTION_SIZE as f64;
        let near: Vec<Layer> = Layer::near(p.y, STREAM_HEIGHT + SLACK)
            .filter(|l| {
                let slack = if c.near.contains(l) { SLACK } else { 0.0 };
                l.distance(p.y) < l.within(p.y, STREAM_HEIGHT) + slack
            })
            .collect();
        if c.centre != Some(centre) || c.near != near {
            c.centre = Some(centre);
            c.near = near;
            retarget(c, centre, p.y);
        }
        let section = |p: DVec3| SectionPos::containing(p.floor().as_i64vec3()).0;
        let round = (section(p - ARM) - 1, section(p + ARM) + 1);
        let moved = c.at.replace(s) != Some(s);
        if c.round.replace(round) != Some(round) || moved {
            self.follow_down(i);
        }
        if moved {
            self.make_round(s);
        }
    }

    /// Send a chat line to every player.
    pub(crate) fn chat(&mut self, line: String) {
        for c in &mut self.clients {
            if c.player.is_some() && !c.gone {
                c.send(ServerMsg::Chat(line.clone()));
            }
        }
    }

    /// Tell each client what's new of everyone else: of those who only look
    /// on, just the others who do.
    pub(crate) fn send_players(&mut self) {
        let seated: HashSet<u32> = (self.constructs.iter())
            .filter_map(|k| Some(k.ride.as_ref()?.client))
            .collect();
        let looks_on: Vec<bool> = (0..self.clients.len()).map(|i| self.spectates(i)).collect();
        // (By id, as clients are: whoever comes is the last.)
        let all: Vec<(bool, DVec3, Sighting)> = (0..self.clients.len())
            // (Who's died isn't there till they get up.)
            .filter(|&i| self.alive(i))
            .filter_map(|i| {
                let c = &self.clients[i];
                let state = PlayerState {
                    id: c.id,
                    pos: c.pos?,
                    yaw: c.yaw,
                    pitch: c.pitch,
                    holding: c.holding,
                    light: c.light,
                    posture: c.posture,
                    seated: seated.contains(&c.id),
                    kit: self.kit(i),
                };
                Some((looks_on[i], state.pos, Sighting::new(&state)))
            })
            .collect();
        let now = self.ticks / PLAYERS_INTERVAL;
        for (c, sees_all) in self.clients.iter_mut().zip(looks_on) {
            let mut news = PlayerNews::default();
            let mut told = std::mem::take(&mut c.players).into_iter().peekable();
            let mut known = Vec::with_capacity(all.len());
            for (hidden, pos, p) in &all {
                if p.id == c.id || (*hidden && !sees_all) {
                    continue;
                }
                while let Some(gone) = told.next_if(|t| t.id < p.id) {
                    news.gone.push(gone.id);
                }
                let before = told.next_if(|t| t.id == p.id);
                let waits = before.filter(|t| {
                    let far = c.pos.map_or(0.0, |at| at.distance(*pos));
                    // (Not all in the same turn.)
                    let turn = now.wrapping_add(p.id as u64);
                    t == p
                        || p.only_moved(t)
                            && !turn.is_multiple_of(sighted_every(far, c.holding) as u64)
                });
                if waits.is_none() {
                    news.here.push(*p);
                }
                known.push(waits.unwrap_or(*p));
            }
            news.gone.extend(told.map(|t| t.id));
            c.players = known;
            if !news.is_empty() {
                c.send(ServerMsg::Players(news));
            }
        }
    }
}
