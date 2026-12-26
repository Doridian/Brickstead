//! How gear looks (`common/src/survival/gear.rs`): better tools and swords
//! in the hand, and armour worn over a figure, each grade in its colours.

use brickstead_common::colour as c;
use brickstead_common::pieces::gear::LOOKS;
use brickstead_common::shape::Colour;
use brickstead_common::survival::gear::{GRADES, Kit};
use brickstead_common::survival::material;
use glam::Vec3;

use super::show::{KIT, MINING, mining_tool};
use crate::avatar::{Model, armour};

/// A grade's models: the tools', a sword, and armour for each of a
/// figure's parts.
const SWORD: usize = MINING.len();
const ARMOUR: usize = SWORD + 1;
const EACH: usize = ARMOUR + 7;

/// Seconds a sword's out for a blow.
pub const OUT: f64 = 0.8;

const _: () = assert!(LOOKS.len() == GRADES as usize);

/// Where grade `grade`'s models start among [`parts`]; none for what
/// everyone has.
fn start(grade: u8) -> Option<usize> {
    let k = grade.min(GRADES).checked_sub(1)?;
    Some(k as usize * EACH)
}

/// The model (of [`parts`]) of `tool` at `grade`.
pub fn tool(tool: material::Tool, grade: u8) -> Option<usize> {
    let k = MINING.iter().position(|t| *t == tool)?;
    Some(start(grade)? + k)
}

pub fn sword(grade: u8) -> Option<usize> {
    Some(start(grade)? + SWORD)
}

/// Where the armour's models start that go over a figure's parts, among
/// all the tools' (`show::parts`).
pub fn worn(kit: Kit) -> Option<usize> {
    Some(KIT + start(kit.armour)? + ARMOUR)
}

pub(super) fn parts() -> Vec<Model> {
    let grade = |(_, main, trim): (&str, Colour, Colour)| {
        MINING
            .into_iter()
            .map(move |t| mining_tool(t, main, Some(trim)))
            .chain([blade(main, trim)])
            .chain(armour(main, trim))
            .collect::<Vec<_>>()
    };
    LOOKS.into_iter().flat_map(grade).collect()
}

/// A sword: its grip in the hand, its blade up, an edge towards -Z.
fn blade(main: Colour, trim: Colour) -> Model {
    let mut m = Model::default();
    let v = Vec3::new;
    m.tube(
        &[(v(0.0, -3.0, 0.0), 0.95), (v(0.0, 2.6, 0.0), 0.95)],
        c::BLACK,
    );
    m.tube(&[(v(0.0, -4.4, 0.0), 1.5), (v(0.0, -3.0, 0.0), 1.5)], trim);
    m.block(
        0.0,
        &[(2.6, 1.1, 4.4, 0.4, 0.0), (4.0, 1.1, 4.4, 0.4, 0.0)],
        trim,
    );
    m.block(
        0.0,
        &[
            (4.0, 0.6, 1.9, 0.3, 0.0),
            (19.0, 0.5, 1.6, 0.3, 0.0),
            (23.5, 0.15, 0.3, 0.05, 0.0),
        ],
        main,
    );
    m
}
