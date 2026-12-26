//! A plan as an LDraw model: the same table of parts, backwards.

use std::collections::BTreeMap;
use std::fmt::Write;

use glam::{DVec3, IVec3};

use super::parts::{self, Row};
use super::place::flipped;
use super::{colours, parts::DOOR_LEAF};
use crate::colour::{BLACK, GLASS};
use crate::orientation::Orientation;
use crate::plan::Plan;
use crate::shape::{DOORS, ShapeRegistry};

/// A line that puts part `number` there: `at` in our units, turned by `o`.
fn put(out: &mut String, colour: u32, at: DVec3, o: Orientation, number: &str) {
    let at = flipped(at) * 2.0;
    // Where x, y and z go, in their ways: the matrix's columns.
    let to = |v: IVec3| flipped(o.apply(flipped(v.as_dvec3()).as_ivec3()).as_dvec3());
    let [x, y, z] = [IVec3::X, IVec3::Y, IVec3::Z].map(to);
    let _ = write!(out, "1 {colour} {} {} {}", at.x, at.y, at.z);
    for k in 0..3 {
        // (There's no less than nought to write.)
        let _ = write!(out, " {} {} {}", x[k] + 0.0, y[k] + 0.0, z[k] + 0.0);
    }
    let _ = writeln!(out, " {number}.dat");
}

/// `plan` as an `.ldr` file's text, and what isn't in it as there's no part
/// like it: the names of our shapes, and how many of each. Its cables aren't
/// in it either.
pub fn write(plan: &Plan, reg: &ShapeRegistry) -> (String, BTreeMap<String, u32>) {
    let mut left = BTreeMap::new();
    let title: String = (plan.name.chars())
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let mut out = format!("0 {title}\n0 Name: {title}.ldr\n0 Author: Brickstead\n");
    let mut bricks: Vec<_> = plan.bricks.iter().filter_map(|b| b.brick(reg)).collect();
    // From the bottom up, a step for each layer.
    bricks.sort_by_key(|b| (b.pos.y, b.pos.z, b.pos.x));
    let mut last = None;
    for b in &bricks {
        let Some(shape) = reg.get(b.kind.shape) else {
            continue;
        };
        let door = DOORS.iter().position(|d| *d == shape.name);
        let name = door.map_or(shape.name.as_str(), |_| parts::DOOR_FRAME);
        let Some(row) = parts::rows().find(|r| r.shape == name) else {
            *left.entry(shape.name.clone()).or_default() += 1;
            continue;
        };
        if last.is_some_and(|y| y != b.pos.y) {
            out.push_str("0 STEP\n");
        }
        last = Some(b.pos.y);
        let Row { turn, number, .. } = *row;
        let turned = Orientation::yaw(turn).inverse().then(b.orient);
        let origin = b.orient.apply(row.origin(shape_of(reg, name, shape)));
        let at = b.pos + (shape.placement_offset(b.orient) + origin).as_i64vec3();
        let colour = colours::code(b.kind.colour);
        put(&mut out, colour, at.as_dvec3(), turned, number);
        if let Some((_, pane)) = parts::PANES.iter().find(|p| p.0 == number) {
            put(&mut out, colours::code(GLASS), at.as_dvec3(), turned, pane);
        }
        if name == parts::AXLE {
            // (A rim's own axis is along z.)
            let across = Orientation::yaw(1).then(turned);
            for x in [-31, 31] {
                let end = at.as_dvec3() * 2.0 + turned.apply(IVec3::new(x, -13, 0)).as_dvec3();
                for part in &parts::WHEELS[..2] {
                    put(&mut out, colours::code(BLACK), end / 2.0, across, part);
                }
            }
        }
        if let Some(open) = door {
            // Its hinge is at the frame's -x, a little to the back.
            let hinge = at + turned.apply(IVec3::new(-16, 0, -3)).as_i64vec3();
            let swung = Orientation::yaw(if open == 1 { 3 } else { 0 }).then(turned);
            put(&mut out, colour, hinge.as_dvec3(), swung, DOOR_LEAF);
        }
    }
    if !plan.cables.is_empty() {
        left.insert("cable".into(), plan.cables.len() as u32);
    }
    out.push_str("0\n");
    (out, left)
}

/// The shape a row's origin is worked out from: a door's is its frame's, as
/// one that's open reaches further.
fn shape_of<'a>(
    reg: &'a ShapeRegistry,
    name: &str,
    shape: &'a crate::shape::BrickShape,
) -> &'a crate::shape::BrickShape {
    reg.by_name(name)
        .and_then(|id| reg.get(id))
        .unwrap_or(shape)
}
