//! Code shared between client and server: world data, brick
//! definitions, simulation and the network protocol.
//!
//! See `docs/tech-design.md` for the design behind these modules.

pub mod auth;
pub mod beam;
pub mod cable;
pub mod circuit;
pub mod colour;
pub mod compress;
pub mod connect;
pub mod craft;
pub mod encode;
pub mod far;
pub mod fauna;
pub mod footing;
pub mod goals;
pub mod hub;
pub mod kinetic;
pub mod lattice;
pub mod layer;
pub mod ldraw;
pub mod machine;
pub mod migrate;
pub mod orientation;
pub mod pack;
pub mod pieces;
pub mod plan;
pub mod plumb;
pub mod power;
pub mod protocol;
pub mod quick;
pub mod rail;
pub mod region;
pub mod rules;
pub mod runoff;
pub mod season;
pub mod section;
pub mod seed;
pub mod shape;
pub mod sky;
pub mod slide;
pub mod sunlight;
pub mod survival;
pub mod threads;
pub mod times;
pub mod water;
pub mod weather;
pub mod world;

/// Name shown in window titles and logs.
pub const GAME_NAME: &str = "Brickstead";
