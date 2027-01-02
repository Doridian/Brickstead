//! The mod's side: what it asks the game, and how it's called.

use std::cell::RefCell;

use crate::wire::{Block, Event, Field, Person, Reader, Record, Thing, Wish, read_all};

/// What the game answers. All take four numbers and give one, less than 0 if
/// there's no answer.
#[cfg(target_arch = "wasm32")]
mod game {
    #[link(wasm_import_module = "brickstead_1")]
    unsafe extern "C" {
        pub safe fn events(at: i64, room: i64, _: i64, _: i64) -> i64;
        pub safe fn log(at: i64, len: i64, _: i64, _: i64) -> i64;
        pub safe fn now(_: i64, _: i64, _: i64, _: i64) -> i64;
        pub safe fn shape(at: i64, len: i64, _: i64, _: i64) -> i64;
        pub safe fn shape_name(id: i64, out: i64, room: i64, _: i64) -> i64;
        pub safe fn height(id: i64, _: i64, _: i64, _: i64) -> i64;
        pub safe fn colour(at: i64, len: i64, _: i64, _: i64) -> i64;
        pub safe fn colour_name(id: i64, out: i64, room: i64, _: i64) -> i64;
        pub safe fn bricks_in(corners: i64, out: i64, room: i64, _: i64) -> i64;
        pub safe fn people(out: i64, room: i64, _: i64, _: i64) -> i64;
        pub safe fn name_of(player: i64, out: i64, room: i64, _: i64) -> i64;
        pub safe fn carries(player: i64, at: i64, len: i64, _: i64) -> i64;
        pub safe fn load(at: i64, len: i64, out: i64, room: i64) -> i64;
    }
}

/// (So that mods can be built and tested on their own, without the game.)
#[cfg(not(target_arch = "wasm32"))]
mod game {
    macro_rules! nobody {
        ($($f:ident)*) => {$(
            pub fn $f(_: i64, _: i64, _: i64, _: i64) -> i64 { -1 }
        )*};
    }
    nobody!(events log now shape shape_name height colour colour_name bricks_in people name_of carries load);
}

fn at<T>(of: &[T]) -> i64 {
    of.as_ptr() as usize as i64
}

/// What `ask` writes to the room it's given, and says how long it is.
fn filled(first: usize, ask: impl Fn(i64, i64) -> i64) -> Option<Vec<u8>> {
    let mut out = vec![0u8; first];
    loop {
        let n = usize::try_from(ask(out.as_mut_ptr() as usize as i64, out.len() as i64)).ok()?;
        if n <= out.len() {
            out.truncate(n);
            return Some(out);
        }
        out.resize(n, 0);
    }
}

fn text(ask: impl Fn(i64, i64) -> i64) -> Option<String> {
    String::from_utf8(filled(64, ask)?).ok()
}

/// The world, as a mod sees and changes it. What's asked is as it is now; what
/// is wished for is done after the call, and not at all if that goes wrong.
#[derive(Default)]
pub struct World {
    wishes: Vec<u8>,
}

impl World {
    /// Wish for something. (The functions below are for most of it.)
    pub fn wish(&mut self, wish: Wish) {
        wish.put(&mut self.wishes);
    }

    pub fn say(&mut self, line: impl Into<String>) {
        self.wish(Wish::Say { line: line.into() });
    }

    pub fn tell(&mut self, player: u64, line: impl Into<String>) {
        let line = line.into();
        self.wish(Wish::Tell { player, line });
    }

    /// Hear `Event::Timer` with `id` in so many ticks.
    pub fn wake(&mut self, id: u32, after: u32) {
        self.wish(Wish::Wake { id, after });
    }

    pub fn place(&mut self, tag: u32, block: Block) {
        self.wish(Wish::Place { tag, block });
    }

    pub fn take(&mut self, tag: u32, block: Block) {
        self.wish(Wish::Take { tag, block });
    }

    /// Put things in a player's bag, if there's room for all of them. Needs
    /// `items`, as all about bags does.
    pub fn give(&mut self, tag: u32, player: u64, thing: Thing) {
        let Thing { what, count } = thing;
        self.wish(Wish::Give {
            tag,
            player,
            what,
            count,
        });
    }

    /// Take things out of a player's bag, if all of them are there.
    pub fn collect(&mut self, tag: u32, player: u64, thing: Thing) {
        let Thing { what, count } = thing;
        self.wish(Wish::Collect {
            tag,
            player,
            what,
            count,
        });
    }

    /// Take `take` out of a player's bag and put `give` in: all of it or
    /// nothing. `Event::Traded` or `Event::Refused` says which.
    pub fn trade(&mut self, tag: u32, player: u64, take: &[Thing], give: &[Thing]) {
        self.trade_and_save(tag, player, (take, give), "", Vec::new());
    }

    /// The same, and if it's done `value` is saved as `key`. Only so does
    /// what's kept always agree with what's in the bag, even if the server's
    /// stopped in the midst of it.
    pub fn trade_and_save(
        &mut self,
        tag: u32,
        player: u64,
        (take, give): (&[Thing], &[Thing]),
        key: &str,
        value: impl Into<Vec<u8>>,
    ) {
        self.wish(Wish::Trade {
            tag,
            player,
            take: take.to_vec(),
            give: give.to_vec(),
            key: key.into(),
            value: value.into(),
        });
    }

    pub fn save(&mut self, key: &str, value: impl Into<Vec<u8>>) {
        let (key, value) = (key.into(), value.into());
        self.wish(Wish::Save { key, value });
    }

    /// What was saved as `key`, in calls before this one.
    pub fn load(&self, key: &str) -> Option<Vec<u8>> {
        filled(256, |out, room| {
            game::load(at(key.as_bytes()), key.len() as i64, out, room)
        })
    }

    /// Write a line to the server's log.
    pub fn log(&self, line: &str) {
        game::log(at(line.as_bytes()), line.len() as i64, 0, 0);
    }

    /// How many ticks the world has run.
    pub fn now(&self) -> u64 {
        game::now(0, 0, 0, 0).max(0) as u64
    }

    /// The shape called `name`, as `brick_2x4`.
    pub fn shape(&self, name: &str) -> Option<u16> {
        let n = game::shape(at(name.as_bytes()), name.len() as i64, 0, 0);
        u16::try_from(n).ok()
    }

    pub fn shape_name(&self, shape: u16) -> Option<String> {
        text(|out, room| game::shape_name(shape.into(), out, room, 0))
    }

    /// How high a shape is, upright, in units.
    pub fn height(&self, shape: u16) -> i64 {
        game::height(shape.into(), 0, 0, 0).max(0)
    }

    pub fn colour(&self, name: &str) -> Option<u16> {
        let n = game::colour(at(name.as_bytes()), name.len() as i64, 0, 0);
        u16::try_from(n).ok()
    }

    pub fn colour_name(&self, colour: u16) -> Option<String> {
        text(|out, room| game::colour_name(colour.into(), out, room, 0))
    }

    /// The bricks that have some part between these corners (units), which are
    /// at most 640 apart each way. None if the server hasn't all of that land
    /// at hand, which it has round players.
    pub fn bricks_in(&self, min: [i64; 3], max: [i64; 3]) -> Option<Vec<Block>> {
        let corners = [min, max].concat();
        let all = filled(16 * Block::SIZE, |out, room| {
            game::bricks_in(at(&corners), out, room, 0)
        })?;
        Some(list(&all))
    }

    /// Everybody here. Needs the right `players`.
    pub fn people(&self) -> Vec<Person> {
        let all = filled(16 * Person::SIZE, |out, room| game::people(out, room, 0, 0));
        list(&all.unwrap_or_default())
    }

    /// Those here whose eyes are within `far` units.
    pub fn people_near(&self, p: [f64; 3], far: f64) -> Vec<Person> {
        let off = |q: &Person| (0..3).map(|k| (q.pos[k] - p[k]).powi(2)).sum::<f64>();
        let mut all = self.people();
        all.retain(|q| off(q) <= far * far);
        all
    }

    /// What a player who's here is called. Needs `players`.
    pub fn name_of(&self, player: u64) -> Option<String> {
        text(|out, room| game::name_of(player as i64, out, room, 0))
    }

    /// How many of a part, or how much of a colour, a player has in their bag,
    /// before anything that's wished for in this call. Needs `items`.
    pub fn carries(&self, player: u64, what: &str) -> u32 {
        let (p, n) = (at(what.as_bytes()), what.len() as i64);
        game::carries(player as i64, p, n, 0).clamp(0, u32::MAX as i64) as u32
    }
}

fn list<T: Field>(bytes: &[u8]) -> Vec<T> {
    let mut from = Reader::new(bytes);
    std::iter::from_fn(|| T::take(&mut from)).collect()
}

/// A mod: made when it starts, and told what happens.
pub trait Mod {
    /// `saved_by` is the version of the pack that last saved something, or
    /// nothing: what older ones saved may need to be read another way.
    fn start(world: &mut World, saved_by: &str) -> Self;
    fn hear(&mut self, world: &mut World, event: Event);
}

thread_local! {
    /// What was last wished for, which the game reads after the call.
    static WISHES: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Take in what the game has to tell, `n` bytes of it. Where the wishes are:
/// their address and, in the lower half, their length. (For `run!`.)
pub fn hear<M: Mod>(of: &RefCell<Option<M>>, n: u32) -> u64 {
    let told = filled(n as usize, |out, room| game::events(out, room, 0, 0));
    let mut world = World::default();
    let all = read_all(&told.unwrap_or_default(), usize::MAX).unwrap_or_default();
    for event in all {
        let mut of = of.borrow_mut();
        match (event, &mut *of) {
            (Event::Started { saved_by }, of) => *of = Some(M::start(&mut world, &saved_by)),
            (event, Some(it)) => it.hear(&mut world, event),
            (_, None) => {}
        }
    }
    WISHES.with_borrow_mut(|w| {
        *w = world.wishes;
        (at(w) as u64) << 32 | w.len() as u64
    })
}

/// Have panics say in the server's log what went wrong. (For `run!`.)
pub fn keep_panics() {
    std::panic::set_hook(Box::new(|why| World::default().log(&why.to_string())));
}

/// Make the type that's a [`Mod`] what the game runs.
#[macro_export]
macro_rules! run {
    ($t:ty) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn brickstead_hear(n: u32) -> u64 {
            thread_local! {
                static IT: std::cell::RefCell<Option<$t>> = {
                    $crate::keep_panics();
                    std::cell::RefCell::new(None)
                };
            }
            IT.with(|it| $crate::hear(it, n))
        }
    };
}
