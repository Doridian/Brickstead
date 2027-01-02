//! Special pieces that aren't boxes: round bricks and cones, domes,
//! flowers, leaves, crystals, coral, seaweed, coins and bars, tiles and
//! the like. Most are found out in the world (and picked up with a middle
//! click) rather than in the hotbar.
//!
//! Round shapes are octagons whose corners sit on whole units: a ring is
//! traced around a centre with its straight sides chamfered.

use glam::IVec3;

use crate::circuit::BREAKERS;
use crate::colour as c;
use crate::lattice::{UNITS_PER_BRICK, UNITS_PER_PLATE, UNITS_PER_STUD, UnitBox};
use crate::orientation::Dir;
use crate::shape::{
    BrickShape, Colour, Connector, ConnectorKind, Cue, Look, Paint, ShapeFace, Signal, Sway,
};

mod building;
mod electric;
mod formed;
pub mod gear;
mod machines;
mod plants;
mod plumbing;
pub mod rails;
mod shapes;
mod slides;
#[cfg(test)]
mod tests;
mod tools;

use electric::*;
use machines::*;
use plants::*;
use shapes::*;
use tools::*;

const S: i32 = UNITS_PER_STUD;
const P: i32 = UNITS_PER_PLATE;
const B: i32 = UNITS_PER_BRICK;

/// Every special piece, to register after the plain bricks.
pub fn all() -> Vec<BrickShape> {
    let mut all = vec![
        round_brick("round_brick_1x1", 1, B),
        round_brick("round_plate_1x1", 1, P),
        round_brick("round_brick_2x2", 2, B),
        round_brick("round_plate_2x2", 2, P),
        cone("cone_1x1", 1, B, 2),
        cone("cone_2x2", 2, 2 * B, 0),
        cone("cone_4x4", 4, 4 * B, 0),
        dome("dome_2x2", 2, B),
        dome("dome_4x4", 4, 2 * B),
        dish("dish_4x4", 4),
        soft(flower("flower"), Sway::Up),
        soft(palm_leaf("palm_leaf"), Sway::Out),
        soft(tuft("plant"), Sway::Up),
        soft(seaweed("seaweed"), Sway::Up),
        coral_fan("coral_fan"),
        crystal("crystal_1x1", 1, 2 * B),
        crystal("crystal_2x2", 2, 4 * B),
        coin("coin"),
        bar("gold_bar"),
        tile("tile_1x1", 1, 1),
        tile("tile_1x2", 1, 2),
        tile("tile_2x2", 2, 2),
        tile("tile_2x4", 2, 4),
        tile("tile_4x4", 4, 4),
        fence("fence_1x4"),
        lamp_post("lamp_post"),
        solar_panel("solar_panel_2x2", 2),
        solar_panel("solar_panel_3x3", 3),
        battery("battery_1x1", 1),
        battery("battery_2x2", 2),
        gate_not("gate_not"),
        gate_and("gate_and"),
        gate_or("gate_or"),
        gate_xor("gate_xor"),
        switch("switch_off", false),
        switch("switch_on", true),
        sensor("daylight_sensor"),
        relay("relay"),
        motor("motor"),
        axle("axle_1", 1),
        axle("axle_2", 2),
        axle("axle_4", 4),
        gear("gear_small", M / 2, 8, c::TAN),
        gear("gear_large", 3 * M / 2, 24, c::LIGHT_GREY),
        wheel("wheel"),
        bearing("bearing"),
        pulley("pulley_small", M / 2, c::MEDIUM_BLUE),
        pulley("pulley_large", M, c::MEDIUM_BLUE),
        propeller("propeller", 3 * M / 2, 3),
        propeller("rotor", 3 * M, 2),
        turntable("turntable"),
        wire_connector("wire_connector"),
        spool("wire_spool", c::BLACK),
        spool("fiber_spool", c::FIBER_ON),
        spool("belt_spool", c::DARK_GREY),
        soft(fern("fern"), Sway::Up),
        soft(vine("vine"), Sway::Down),
        // Added since: new shapes go last, so the ones before keep their
        // ids.
        pipe("pipe_1x2", 2),
        pipe("pipe_1x4", 4),
        pipe("pipe_1x8", 8),
        fiber_hub("fiber_hub"),
        key_sensor("key_sensor"),
        gear("gear_medium", M, 16, c::DARK_GREY),
        diode("diode"),
        inverter("inverter"),
        attenuator("attenuator"),
        amplifier("amplifier"),
        servo("servo"),
        relay_optic("relay_optic"),
        relay_changeover("relay_changeover"),
        tap("spring", true),
        tap("drain", false),
        spool("rope_spool", c::TAN),
        trunk("trunk_2x2", 2),
        trunk("trunk_4x4", 4),
        trunk_base("trunk_base_4x4"),
        palm_trunk("palm_trunk_2x2"),
        soft(grass("grass_short", false), Sway::Up),
        soft(grass("grass_tall", true), Sway::Up),
        soft(tall_flower("flower_tall"), Sway::Up),
        soft(tulip("tulip"), Sway::Up),
        small_wheels("small_wheels"),
        ice_picks(),
        grappling_hook(),
        glider(),
        climbing_claws(),
        gecko_gloves(),
        compass(),
        bed("bed_2x6"),
        cactus("cactus_2x2"),
        jet_engine("jet_engine"),
        torch(),
        torch_on_wall(),
        flashlight(),
        rebar("rebar", false),
        rebar("rebar_bent", true),
        dripstone("stalagmite_1x1", 1, 2 * B, false),
        dripstone("stalagmite_2x2", 2, 5 * B, false),
        dripstone(crate::shape::STALACTITES[0], 1, 2 * B, true),
        dripstone(crate::shape::STALACTITES[1], 2, 5 * B, true),
        heartstone(crate::survival::bag::HEARTSTONE),
    ];
    all.extend(gear::all());
    all.extend([
        trowel("trowel", c::METAL, c::PLANKS),
        trowel("steel_trowel", c::DARK_GREY, c::RED),
        trowel("golden_trowel", c::GOLD, c::DARK_BLUE),
    ]);
    all.extend(building::all());
    all.extend(plumbing::all());
    all.push(spool("hose_spool", c::DARK_GREEN));
    all.push(lamp_hood("lamp_hood"));
    all.extend([fishing_net(), fishing_rod()]);
    all.extend(fish());
    all.extend([skirt("skirt_1x2", 2), skirt("skirt_1x4", 4)]);
    all.extend([breaker(BREAKERS[0], true), breaker(BREAKERS[1], false)]);
    all.push(rifle(crate::protocol::RifleSkin::Superbrick, c::WHITE));
    all.push(rifle(crate::protocol::RifleSkin::BrickedUp, c::GOLD));
    all.extend(slides::all());
    all.extend(rails::all());
    all.extend(slides::longer());
    // (Newer ones go here.)
    all
}
