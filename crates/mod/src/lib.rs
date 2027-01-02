//! For writing mods: code in a pack that a server runs (docs/mods.md).
//!
//! ```ignore
//! use brickstead_mod::{Event, Mod, World};
//!
//! struct Hello;
//!
//! impl Mod for Hello {
//!     fn start(_: &mut World, _saved_by: &str) -> Self {
//!         Hello
//!     }
//!     fn hear(&mut self, world: &mut World, event: Event) {
//!         if let Event::Joined { name, .. } = event {
//!             world.say(format!("welcome, {name}"));
//!         }
//!     }
//! }
//!
//! brickstead_mod::run!(Hello);
//! ```

#[cfg(feature = "guest")]
mod guest;
pub mod wire;

#[cfg(feature = "guest")]
pub use guest::{Mod, World, hear, keep_panics};
pub use wire::{Block, Event, Person, Thing, Wish};

/// Units in a stud, and in a plate's height. A brick is three plates.
pub const STUD: i64 = 10;
pub const PLATE: i64 = 4;
/// Ticks in a second.
pub const SECOND: u32 = 30;
