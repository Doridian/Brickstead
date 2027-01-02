//! Runs a mod's code, a portion at a time. All of wasmi is in here, so that
//! another engine can take its place.
//!
//! What a mod's given costs is fuel: about one for each simple step, so that a
//! portion takes as long whatever's in it. Where it runs out the call waits,
//! and goes on from there as if nothing had been. So it does where it asks
//! something, which the game then answers with all of itself at hand, rather
//! than from within the engine.

use std::fmt;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};

use wasmi::errors::LimiterError;
use wasmi::{
    Caller, CompilationMode, Config, CustomFuelCosts, EnforcedLimits, Engine, ExternType, Linker,
    Memory, MemoryType, Module, OperatorCost, ResourceLimiter, Store, TypedFunc,
    TypedResumableCall, TypedResumableCallHostTrap, TypedResumableCallOutOfFuel, Val,
};

use super::MODULE;
use super::run::{Ask, Step};

/// What a mod's functions of the game's are found under. The number goes up if
/// they ever change so that older mods can't use them.
const GAME: &str = "brickstead_1";
/// The most fuel a mod gets at a time, and so the most that one step of its can
/// take. On a Ryzen 9 8945HS that's 0.01 to 0.14 ms for most of what there is, and
/// 0.5 for growing its memory, which is the worst; one in a thousand takes up to
/// 0.9 and 2.3 ms, and the longest was 2.4 (`what_a_portion_takes`).
pub(super) const PORTION: u64 = 50_000;
/// Bytes that are copied, filled or added for one fuel: 1.6 MB a portion.
const BYTES_PER_FUEL: u32 = 32;
/// What it may use up as it's put together, which isn't in a tick.
const MAKING: u64 = 4_000_000;
/// What it may have in memory, and in tables.
const MEMORY: usize = 64 << 20;
/// What all of a world's may have in memory between them.
const ALL: usize = 256 << 20;
const PAGE: usize = 1 << 16;
const TABLE: usize = 10_000;

impl fmt::Display for Ask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "a question was let be")
    }
}
impl wasmi::errors::HostError for Ask {}

enum At {
    Idle,
    Begins(u32),
    Spent(TypedResumableCallOutOfFuel<u64>),
    Asked(TypedResumableCallHostTrap<u64>, i64),
    Dead,
}

/// Memory for a mod, as much as it can ever have, so that none is moved when it
/// needs more. (The system only finds what's used.) Moved, that took up to 10 ms
/// of a tick with 16 MB, and over 20 in one go with 64.
///
/// The engine wants it for good, and it's given back all the same: that's what
/// the two `unsafe` are for. Both hold as long as who it's lent to goes first.
struct Room(AtomicPtr<u8>);

impl Room {
    fn new() -> Self {
        let all = Box::into_raw(vec![0u8; MEMORY].into_boxed_slice());
        Self(AtomicPtr::new(all.cast()))
    }

    fn all(&mut self) -> *mut [u8] {
        std::ptr::slice_from_raw_parts_mut(*self.0.get_mut(), MEMORY)
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        // SAFETY: it's the box it was made as, and the store it was lent to is
        // gone: that's made after it in `Machine::made`, and so dropped before
        // it there, and comes before it in `Machine`.
        drop(unsafe { Box::from_raw(self.all()) });
    }
}

/// How much memory a world's mods have.
#[derive(Clone, Default)]
pub(super) struct Pool(Arc<AtomicUsize>);

/// What a mod may have, and how much of the pool that is so far.
struct Limits {
    pool: Pool,
    has: usize,
}

impl ResourceLimiter for Limits {
    fn memory_growing(
        &mut self,
        _: usize,
        wants: usize,
        _: Option<usize>,
    ) -> Result<bool, LimiterError> {
        // (Asked again of the same once there's fuel for it, it's counted once.)
        let more = wants.saturating_sub(self.has);
        let fits = |n: usize| (n + more <= ALL).then_some(n + more);
        let of = Ordering::Relaxed;
        let may = wants <= MEMORY && self.pool.0.try_update(of, of, fits).is_ok();
        self.has += if may { more } else { 0 };
        Ok(may)
    }

    fn table_growing(
        &mut self,
        _: usize,
        wants: usize,
        _: Option<usize>,
    ) -> Result<bool, LimiterError> {
        Ok(wants <= TABLE)
    }

    fn instances(&self) -> usize {
        1
    }

    fn tables(&self) -> usize {
        100
    }

    fn memories(&self) -> usize {
        1
    }
}

impl Drop for Limits {
    fn drop(&mut self) {
        self.pool.0.fetch_sub(self.has, Ordering::Relaxed);
    }
}

/// A mod's code with its memory.
pub(super) struct Machine {
    // (Dropped in this order: the store has the room.)
    at: At,
    store: Store<Limits>,
    _room: Room,
    memory: Memory,
    hear: TypedFunc<u32, u64>,
}

fn engine() -> Engine {
    let mut ops = OperatorCost {
        memory_grow: 255,
        table_grow: 255,
        ..Default::default()
    };
    for some in [
        &mut ops.memory_fill,
        &mut ops.memory_copy,
        &mut ops.memory_init,
        &mut ops.table_fill,
        &mut ops.table_copy,
        &mut ops.table_init,
    ] {
        *some = 8;
    }
    for slow in [
        &mut ops.f32_sqrt,
        &mut ops.f64_sqrt,
        &mut ops.f32_div,
        &mut ops.f64_div,
        &mut ops.i32_div_s,
        &mut ops.i32_div_u,
        &mut ops.i32_rem_s,
        &mut ops.i32_rem_u,
        &mut ops.i64_div_s,
        &mut ops.i64_div_u,
        &mut ops.i64_rem_s,
        &mut ops.i64_rem_u,
        &mut ops.f32_ceil,
        &mut ops.f32_floor,
        &mut ops.f32_trunc,
        &mut ops.f32_nearest,
        &mut ops.f64_ceil,
        &mut ops.f64_floor,
        &mut ops.f64_trunc,
        &mut ops.f64_nearest,
    ] {
        *slow = 4;
    }
    let mut config = Config::default();
    config
        .consume_fuel(true)
        .compilation_mode(CompilationMode::Eager)
        .enforced_limits(EnforcedLimits::strict())
        .operator_cost(ops)
        .fuel_cost(CustomFuelCosts {
            bytes_copied_per_fuel: BYTES_PER_FUEL,
            fuel_per_bytes_translated: 7,
            fuel_per_bytes_validated: 2,
        })
        // What no mod needs isn't there to have mistakes in.
        .wasm_tail_call(false)
        .wasm_multi_memory(false)
        .wasm_custom_page_sizes(false)
        .wasm_wide_arithmetic(false);
    Engine::new(&config)
}

/// What `run` gives. A module that the engine has a mistake about, and panics
/// over, is the mod's end and not the server's.
fn held<T>(run: impl FnOnce() -> T) -> Result<T, String> {
    let went = std::panic::catch_unwind(AssertUnwindSafe(run));
    went.map_err(|_| "the engine can't make sense of it".into())
}

impl Machine {
    /// Read a module, which may ask `questions`, and has its memory of `pool`. (It takes a while: some
    /// 100 ms for a large one.)
    pub fn new(wasm: &[u8], questions: &[&str], pool: &Pool) -> Result<Self, String> {
        held(|| Self::made(wasm, questions, pool))?
    }

    fn made(wasm: &[u8], questions: &[&str], pool: &Pool) -> Result<Self, String> {
        if wasm.len() > MODULE {
            return Err(format!("it's larger than {} MB", MODULE >> 20));
        }
        let engine = engine();
        let module = Module::new(&engine, wasm).map_err(|e| e.to_string())?;
        let (pool, has) = (pool.clone(), 0);
        let limits = Limits { pool, has };
        // (Before the store: it has to be there till that's gone.)
        let mut room = Room::new();
        let mut store = Store::new(&engine, limits);
        store.limiter(|limits| limits);
        let mut linker = Linker::new(&engine);
        for (k, name) in questions.iter().enumerate() {
            let ask = move |_: Caller<'_, Limits>, a: i64, b: i64, c: i64, d: i64| {
                Err::<i64, _>(wasmi::Error::host(Ask(k, [a, b, c, d])))
            };
            linker
                .func_wrap(GAME, name, ask)
                .map_err(|e| e.to_string())?;
        }
        let wanted = module.imports().find_map(|i| match i.ty() {
            ExternType::Memory(m) => Some(*m),
            _ => None,
        });
        let pages = wanted
            .and_then(|m| u32::try_from(m.minimum()).ok())
            .ok_or("it has a memory of its own: build it with --import-memory (docs/mods.md)")?;
        let most = (MEMORY / PAGE) as u32;
        let ty = MemoryType::new(pages, Some(most.max(pages)));
        // SAFETY: it's lent this once, to a store that goes before it does.
        let lent = unsafe { &mut *room.all() };
        let memory = Memory::new_static(&mut store, ty, lent);
        let memory = memory.map_err(|_| {
            let (one, all) = (MEMORY >> 20, ALL >> 20);
            format!("there's no memory for it: {one} MB for each mod, and {all} for all of them")
        })?;
        linker
            .define("env", "memory", memory)
            .map_err(|e| e.to_string())?;
        if module.exports().any(|e| e.name() == "_start") {
            return Err("it's a program: a mod is a library (docs/mods.md)".into());
        }
        // For its data, and for what runs as it's put together: compilers have
        // it clear the memory it's given. (It can't ask anything there.)
        store.set_fuel(MAKING).map_err(|e| e.to_string())?;
        let made = linker.instantiate_and_start(&mut store, &module);
        let made = made.map_err(|e| e.to_string())?;
        let hear = made
            .get_typed_func(&store, "brickstead_hear")
            .map_err(|_| "it has no brickstead_hear: see docs/mods.md")?;
        Ok(Self {
            at: At::Idle,
            store,
            _room: room,
            memory,
            hear,
        })
    }

    /// Begin the call, with this number.
    pub fn begin(&mut self, n: u32) {
        debug_assert!(self.is_idle());
        self.at = At::Begins(n);
    }

    pub fn is_idle(&self) -> bool {
        matches!(self.at, At::Idle)
    }

    /// Answer what it asked.
    pub fn answer(&mut self, with: i64) {
        if let At::Asked(_, answer) = &mut self.at {
            *answer = with;
        }
    }

    /// Go on with the call for at most `fuel`. How far it gets, and how much of
    /// it is left.
    pub fn go_on(&mut self, fuel: u64) -> (Step, u64) {
        let wanted = match &self.at {
            At::Spent(call) => call.required_fuel(),
            _ => 0,
        };
        if wanted > PORTION {
            self.at = At::Dead;
            let what = "it copied, filled or asked for more than 1.5 MB at once";
            return (Step::Dies(what.into()), fuel);
        }
        if fuel < wanted {
            return (Step::Spent, fuel);
        }
        if self.store.set_fuel(fuel).is_err() {
            return (Step::Dies("there's no fuel".into()), fuel);
        }
        // (Nothing's asked of it again if it panics: it's left dead.)
        let went = held(|| match std::mem::replace(&mut self.at, At::Dead) {
            At::Begins(n) => self.hear.call_resumable(&mut self.store, n),
            At::Spent(call) => call.resume(&mut self.store),
            At::Asked(call, answer) => call.resume(&mut self.store, &[Val::I64(answer)]),
            At::Idle | At::Dead => Err(wasmi::Error::new("there's no call")),
        });
        let went = match went {
            Ok(went) => went,
            Err(why) => return (Step::Dies(why), 0),
        };
        let left = self.store.get_fuel().unwrap_or(0);
        let step = match went {
            Ok(TypedResumableCall::Finished(n)) => {
                self.at = At::Idle;
                Step::Done(n)
            }
            Ok(TypedResumableCall::OutOfFuel(call)) => {
                self.at = At::Spent(call);
                Step::Spent
            }
            Ok(TypedResumableCall::HostTrap(call)) => match call.host_error().downcast_ref() {
                Some(&ask) => {
                    self.at = At::Asked(call, -1);
                    Step::Asks(ask)
                }
                None => Step::Dies(call.host_error().to_string()),
            },
            Err(e) => Step::Dies(e.to_string()),
        };
        (step, left)
    }

    /// The `n` bytes at `at` of its memory, if it has those.
    pub fn read(&self, at: i64, n: i64) -> Option<&[u8]> {
        let (at, n) = (usize::try_from(at).ok()?, usize::try_from(n).ok()?);
        self.memory.data(&self.store).get(at..at.checked_add(n)?)
    }

    /// Write `bytes` there. Whether it has that.
    pub fn write(&mut self, at: i64, bytes: &[u8]) -> bool {
        let Ok(at) = usize::try_from(at) else {
            return false;
        };
        let end = at.saturating_add(bytes.len());
        let room = self.memory.data_mut(&mut self.store).get_mut(at..end);
        room.map(|r| r.copy_from_slice(bytes)).is_some()
    }
}

#[cfg(test)]
pub(super) mod tests;
