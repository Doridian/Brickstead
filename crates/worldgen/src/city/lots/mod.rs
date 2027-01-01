//! What stands on a city's lots. A block of houses is two rows of lots back
//! to back, each facing its street. What a lot is for, how high it's built
//! and in which colours are settled when the block is planned (`divide`):
//! enough to draw it from far away (`Lot::masses`). Its bricks are laid when
//! it's come near (`build`), facing low z and then turned to the street.
//!
//! All in studs, but heights, which are in units.

use glam::I64Vec3;

use super::plan::Rect;
use super::{Site, below, region};
use crate::features::{Build, Piece};
use crate::harbour::Frame;
use crate::noise::{chance, pick, range, rnd};
use crate::noise::{hash2, mix};
use crate::towns::{self, STOREY, TILES};
use crate::{COURSE, PLATE, STUD, WorldGen};
use brickstead_common::colour;
use brickstead_common::shape::Colour;

mod build;
mod gut;
mod look;
mod rooms;
mod walls;

pub use build::*;
pub use gut::*;
pub use look::*;
pub use rooms::{Bridge, bridges};
use rooms::{Core, Inside, tiles};
use walls::*;

const LOOK_SALT: u64 = 0xc171_0000_0000_0096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Tower,
    /// Wall to wall with those beside it.
    Offices,
    Shop,
    /// One of a row of narrow houses.
    Terrace,
    /// In a garden of its own.
    House,
    /// A long block of flats on a lawn.
    Flats,
    /// A hall with chimneys or tanks.
    Works,
    /// Containers, and a crane where it's big enough.
    Yard,
    Church,
    Bank,
    Parking,
}

/// How a building's walls are glazed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    /// Windows two studs wide every four.
    Pairs,
    /// A band of glass right round each storey.
    Ribbon,
    /// Hardly anything but glass.
    Curtain,
    /// Windows three studs wide every six.
    Wide,
}

#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub wall: Colour,
    pub glass: Colour,
    pub trim: Colour,
    pub face: Face,
}

#[derive(Clone, Debug)]
pub struct Lot {
    pub at: Rect,
    /// Quarter turns from facing low z.
    pub turn: u8,
    /// The ground, all of it level.
    pub y: i64,
    pub what: What,
    pub storeys: i64,
    look: Look,
    /// In a ruined city of the depths: with nothing left in it.
    below: bool,
    pub hash: u64,
}
