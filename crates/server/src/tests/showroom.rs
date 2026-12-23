//! The showroom: a vehicle of each kind and some machines, which other
//! tests drive too.

use superbrick_common::colour as c;

use super::*;

/// A showroom vehicle: its name, bricks, the fibres between them, and its
/// seat.
pub type Vehicle = (&'static str, Vec<Brick>, Vec<Cable>, Brick);

/// The vehicles of the showroom, each its bricks with `at` the bottom
/// corner of its footprint (where its wheels or plates meet the ground),
/// and its seat. All face -z, and are driven by key sensors (§5.3) wired
/// to their motors: W and S forwards and back, A and D turning by running
/// their sides against each other, and the helicopter's Space and Shift
/// up and down.
pub fn vehicles(reg: &ShapeRegistry, at: I64Vec3) -> Vec<Vehicle> {
    let kit = Kit { reg, at };
    vec![hovercraft(&kit), buggy(&kit), cart(&kit), helicopter(&kit)]
}

/// What the vehicles below are put together with, from `at`.
struct Kit<'a> {
    reg: &'a ShapeRegistry,
    at: I64Vec3,
}

impl Kit<'_> {
    fn v(&self, x: i64, y: i64, z: i64) -> I64Vec3 {
        self.at + I64Vec3::new(x, y, z)
    }

    fn key(&self, name: &str, x: i64, y: i64, z: i64) -> Brick {
        piece(
            self.reg,
            name,
            c::DARK_GREY,
            Orientation::IDENTITY,
            self.v(x, y, z),
        )
    }

    /// A copper chassis on which motors at its corners turn wheels.
    fn chassis(&self, b: &mut Vec<Brick>) {
        b.push(piece(
            self.reg,
            "plate_8x8",
            c::COPPER,
            Orientation::IDENTITY,
            self.v(0, 16, 0),
        ));
        b.push(piece(
            self.reg,
            "plate_4x8",
            c::COPPER,
            facing(Dir::NegX),
            self.v(0, 16, 80),
        ));
        // Under the seam, holding them together.
        b.push(piece(
            self.reg,
            "plate_2x8",
            c::COPPER,
            facing(Dir::NegX),
            self.v(0, 12, 70),
        ));
    }

    /// Wheels on axles out of either side at axle height (30, z + 10): the
    /// part at the side `x` (its face there), looking out along `d`.
    fn side(&self, b: &mut Vec<Brick>, x: i64, z: i64, d: Dir) {
        let (ax, wx) = if d == Dir::NegX {
            (x - 20, x - 40)
        } else {
            (x, x + 20)
        };
        b.push(piece(
            self.reg,
            "axle_1",
            c::BLACK,
            facing(d),
            self.v(ax, 20, z),
        ));
        b.push(piece(
            self.reg,
            "wheel",
            c::BLACK,
            facing(d),
            self.v(wx, 0, z - 20),
        ));
    }

    /// The motors on the left are the right's mirror image: running
    /// forwards, they'd roll it back. So W runs the left ones backwards
    /// and the right ones forwards; A runs both forwards, turning it left.
    /// Each key sensor drives a motor's side through fibres, the key
    /// sensors in a row in front of the motors they drive; `row` is the
    /// keys at two of the left motor's inputs, then two of the right's
    /// (a "-" after one: it drives at -100%). A motor adds up what all its
    /// inputs carry.
    fn keys(
        &self,
        (b, cables): (&mut Vec<Brick>, &mut Vec<Cable>),
        z: i64,
        row: [&str; 4],
        toward: Dir,
        left: Brick,
        right: Brick,
    ) {
        for (n, name) in row.into_iter().enumerate() {
            let k = self.key(name, 20 * n as i64, 20, z);
            b.push(k);
            let back = superbrick_common::orientation::Dir::from_vec(-toward.vec()).unwrap();
            let input = match n {
                0 => exit_of(self.reg, &left, back, 0),
                1 => exit_of(self.reg, &left, back, 1),
                2 => exit_of(self.reg, &right, back, 1),
                _ => exit_of(self.reg, &right, back, 0),
            };
            cables.push(fiber(exit_of(self.reg, &k, toward, 0), input));
        }
    }
}

/// A hovercraft: a copper deck with a seat and a windscreen, and at its
/// back two motors on pillars, each turning a propeller that pushes it.
/// Each pillar is copper, topped with a wire connector the motor takes
/// its power from.
/// Forwards they push it forwards; one each way turns it.
fn hovercraft(kit: &Kit) -> Vehicle {
    let mut b = vec![
        piece(
            kit.reg,
            "plate_8x8",
            c::COPPER,
            Orientation::IDENTITY,
            kit.v(0, 0, 0),
        ),
        piece(
            kit.reg,
            "plate_4x8",
            c::COPPER,
            facing(Dir::NegX),
            kit.v(0, 0, 80),
        ),
    ];
    let seat = piece(
        kit.reg,
        "seat_2x2",
        c::BLACK,
        Orientation::IDENTITY,
        kit.v(30, 4, 50),
    );
    b.push(seat);
    b.push(piece(
        kit.reg,
        "slope_2x2",
        c::WHITE,
        Orientation::IDENTITY,
        kit.v(30, 4, 30),
    ));
    b.push(piece(
        kit.reg,
        "battery_2x2",
        c::BLACK,
        Orientation::IDENTITY,
        kit.v(30, 4, 10),
    ));
    let mut motors = Vec::new();
    for x in [0, 60] {
        // Across the deck's seam, holding it together.
        b.push(piece(
            kit.reg,
            "brick_2x4",
            c::COPPER,
            Orientation::IDENTITY,
            kit.v(x, 4, 70),
        ));
        b.push(piece(
            kit.reg,
            "plate_2x4",
            c::COPPER,
            Orientation::IDENTITY,
            kit.v(x, 16, 70),
        ));
        b.push(piece(
            kit.reg,
            "wire_connector",
            c::DARK_GREY,
            Orientation::IDENTITY,
            kit.v(x, 20, 70),
        ));
        let m = piece(
            kit.reg,
            "motor",
            c::DARK_GREY,
            facing(Dir::PosZ),
            kit.v(x, 28, 70),
        );
        b.push(m);
        motors.push(m);
        b.push(piece(
            kit.reg,
            "propeller",
            c::WHITE,
            Orientation::IDENTITY,
            kit.v(x - 20, 8, 110),
        ));
    }
    // Key sensors up on copper stacks before the motors (a motor
    // passes no power on, so they can't sit on it), level with the
    // motors' sides. Each wires to both motors, which add up what
    // they're sent: W forwards (+100%), S back (-100%), A (+100%) and
    // D (-100%) straight to the right motor, and to the left one
    // added up and turned the other way by an inverter on a little
    // tower beside it.
    for x in [0, 60] {
        for y in [4, 16, 28] {
            b.push(piece(
                kit.reg,
                "brick_2x4",
                c::COPPER,
                Orientation::IDENTITY,
                kit.v(x, y, 30),
            ));
        }
    }
    let (w, s, a, d) = (
        kit.key("key_w", 0, 40, 50),
        kit.key("key_s-", 0, 40, 30),
        kit.key("key_a", 60, 40, 50),
        kit.key("key_d-", 60, 40, 30),
    );
    b.extend([w, s, a, d]);
    b.push(piece(
        kit.reg,
        "brick_2x2",
        c::COPPER,
        Orientation::IDENTITY,
        kit.v(20, 4, 70),
    ));
    b.push(piece(
        kit.reg,
        "brick_2x2",
        c::COPPER,
        Orientation::IDENTITY,
        kit.v(20, 16, 70),
    ));
    b.push(piece(
        kit.reg,
        "plate_2x2",
        c::COPPER,
        Orientation::IDENTITY,
        kit.v(20, 28, 70),
    ));
    let inv = piece(
        kit.reg,
        "inverter",
        c::PURPLE,
        Orientation::IDENTITY,
        kit.v(20, 32, 70),
    );
    b.push(inv);
    let (left, right) = (motors[0], motors[1]);
    let input = |m: &Brick, d: Dir, k| exit_of(kit.reg, m, d, k);
    let side = |k: &Brick, d: Dir| exit_of(kit.reg, k, d, 0);
    let (out_l, in_l) = (Dir::NegX, Dir::PosX);
    let (inv_in, inv_out) = (Dir::NegZ, Dir::PosZ);
    let cables = vec![
        fiber(side(&w, out_l), input(&left, out_l, 0)),
        fiber(side(&w, in_l), input(&right, out_l, 0)),
        fiber(side(&s, out_l), input(&left, out_l, 1)),
        fiber(side(&s, in_l), input(&right, out_l, 1)),
        fiber(side(&a, in_l), input(&right, in_l, 0)),
        fiber(side(&d, in_l), input(&right, in_l, 1)),
        fiber(side(&a, out_l), side(&inv, inv_in)),
        fiber(side(&d, out_l), side(&inv, inv_in)),
        fiber(side(&inv, inv_out), input(&left, in_l, 0)),
    ];
    ("hovercraft", b, cables, seat)
}

/// A buggy: a motor turning each wheel, two rows of key sensors
/// between, the seat and battery up on the motors. A wire connector on
/// each motor: the back ones beside the battery, wired to the front.
fn buggy(kit: &Kit) -> Vehicle {
    let mut b = Vec::new();
    let mut cables = Vec::new();
    kit.chassis(&mut b);
    let mut m = Vec::new();
    for z in [0, 100] {
        let (l, r) = (
            piece(
                kit.reg,
                "motor",
                c::DARK_GREY,
                facing(Dir::NegX),
                kit.v(0, 20, z),
            ),
            piece(
                kit.reg,
                "motor",
                c::DARK_GREY,
                facing(Dir::PosX),
                kit.v(40, 20, z),
            ),
        );
        b.extend([l, r]);
        m.push((l, r));
        kit.side(&mut b, 0, z, Dir::NegX);
        kit.side(&mut b, 80, z, Dir::PosX);
    }
    let ((lf, rf), (lr, rr)) = (m[0], m[1]);
    kit.keys(
        (&mut b, &mut cables),
        30,
        ["key_w-", "key_s", "key_w", "key_s-"],
        Dir::NegZ,
        lf,
        rf,
    );
    kit.keys(
        (&mut b, &mut cables),
        70,
        ["key_a", "key_d-", "key_d-", "key_a"],
        Dir::PosZ,
        lr,
        rr,
    );
    // The front motors' inputs joined to the back ones'.
    for k in 0..2 {
        cables.push(fiber(
            exit_of(kit.reg, &lf, Dir::PosZ, k),
            exit_of(kit.reg, &lr, Dir::NegZ, k),
        ));
        cables.push(fiber(
            exit_of(kit.reg, &rf, Dir::PosZ, k),
            exit_of(kit.reg, &rr, Dir::NegZ, k),
        ));
    }
    let seat = piece(
        kit.reg,
        "seat_2x2",
        c::BLACK,
        Orientation::IDENTITY,
        kit.v(30, 40, 0),
    );
    b.push(seat);
    b.push(piece(
        kit.reg,
        "battery_2x2",
        c::BLACK,
        Orientation::IDENTITY,
        kit.v(30, 40, 100),
    ));
    for x in [10, 50] {
        let (front, back) = (
            piece(
                kit.reg,
                "wire_connector",
                c::DARK_GREY,
                Orientation::IDENTITY,
                kit.v(x, 40, 0),
            ),
            piece(
                kit.reg,
                "wire_connector",
                c::DARK_GREY,
                Orientation::IDENTITY,
                kit.v(x, 40, 100),
            ),
        );
        b.extend([front, back]);
        cables.push(Cable::new(
            exit_of(kit.reg, &front, Dir::PosZ, 0),
            exit_of(kit.reg, &back, Dir::NegZ, 0),
            cable::CableKind::Wire,
            c::BLACK,
        ));
    }
    b.push(piece(
        kit.reg,
        "slope_2x2",
        c::YELLOW,
        Orientation::IDENTITY,
        kit.v(10, 48, 0),
    ));
    // And one on the chassis, for the key sensors.
    b.push(piece(
        kit.reg,
        "battery_2x2",
        c::BLACK,
        Orientation::IDENTITY,
        kit.v(30, 20, 50),
    ));
    ("buggy", b, cables, seat)
}

/// A cart: motors on its back wheels only; its front wheels turn
/// freely in bearings. A connector on each motor, a solar panel on
/// that: it runs on sunshine.
fn cart(kit: &Kit) -> Vehicle {
    let mut b = Vec::new();
    let mut cables = Vec::new();
    kit.chassis(&mut b);
    b.push(piece(
        kit.reg,
        "bearing",
        c::LIGHT_GREY,
        facing(Dir::NegX),
        kit.v(0, 20, 0),
    ));
    b.push(piece(
        kit.reg,
        "bearing",
        c::LIGHT_GREY,
        facing(Dir::PosX),
        kit.v(60, 20, 0),
    ));
    kit.side(&mut b, 0, 0, Dir::NegX);
    kit.side(&mut b, 80, 0, Dir::PosX);
    let (l, r) = (
        piece(
            kit.reg,
            "motor",
            c::DARK_GREY,
            facing(Dir::NegX),
            kit.v(0, 20, 100),
        ),
        piece(
            kit.reg,
            "motor",
            c::DARK_GREY,
            facing(Dir::PosX),
            kit.v(40, 20, 100),
        ),
    );
    b.extend([l, r]);
    kit.side(&mut b, 0, 100, Dir::NegX);
    kit.side(&mut b, 80, 100, Dir::PosX);
    // Two rows of key sensors before the motors: the near row wired
    // from their backs to the motors in front of them, the far row
    // from their tops, each to the motor that sends that way (a motor
    // adds up the inputs it shares).
    kit.keys(
        (&mut b, &mut cables),
        60,
        ["key_s", "key_w-", "key_d-", "key_a"],
        Dir::PosZ,
        l,
        r,
    );
    let ins = |m: &Brick, k| exit_of(kit.reg, m, Dir::NegZ, k);
    for (n, (name, to)) in ["key_a", "key_d-", "key_s-", "key_w"]
        .into_iter()
        .zip([ins(&l, 0), ins(&l, 1), ins(&r, 1), ins(&r, 0)])
        .enumerate()
    {
        let k = kit.key(name, 20 * n as i64, 20, 40);
        b.push(k);
        cables.push(fiber(exit_of(kit.reg, &k, Dir::PosY, 0), to));
    }
    let seat = piece(
        kit.reg,
        "seat_2x2",
        c::BLACK,
        Orientation::IDENTITY,
        kit.v(30, 20, 20),
    );
    b.push(seat);
    for x in [0, 60] {
        b.push(piece(
            kit.reg,
            "wire_connector",
            c::DARK_GREY,
            Orientation::IDENTITY,
            kit.v(x, 40, 100),
        ));
        b.push(piece(
            kit.reg,
            "solar_panel_2x2",
            c::BLACK,
            Orientation::IDENTITY,
            kit.v(x, 48, 100),
        ));
        // And on the chassis, for the key sensors.
        b.push(piece(
            kit.reg,
            "solar_panel_2x2",
            c::BLACK,
            Orientation::IDENTITY,
            kit.v(x, 20, 20),
        ));
    }
    ("cart", b, cables, seat)
}

/// A helicopter: a motor stood on end on a copper deck, with a battery,
/// turning a rotor over the seat (on a wire connector, which powers the
/// motor). Space runs it forwards, lifting it;
/// Shift backwards, letting it down; neither holds it where it is.
fn helicopter(kit: &Kit) -> Vehicle {
    let up = Orientation::nearest(glam::DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2));
    let seat = piece(
        kit.reg,
        "seat_2x2",
        c::RED,
        Orientation::IDENTITY,
        kit.v(30, 12, 50),
    );
    let motor = piece(kit.reg, "motor", c::DARK_GREY, up, kit.v(30, 4, 30));
    let (space, shift) = (
        kit.key("key_space", 10, 4, 30),
        kit.key("key_shift-", 50, 4, 30),
    );
    let b = vec![
        piece(
            kit.reg,
            "plate_8x8",
            c::COPPER,
            Orientation::IDENTITY,
            kit.v(0, 0, 0),
        ),
        motor,
        piece(kit.reg, "rotor", c::DARK_GREY, up, kit.v(-20, 44, -20)),
        piece(
            kit.reg,
            "battery_2x2",
            c::BLACK,
            Orientation::IDENTITY,
            kit.v(0, 4, 0),
        ),
        piece(
            kit.reg,
            "wire_connector",
            c::DARK_GREY,
            Orientation::IDENTITY,
            kit.v(30, 4, 50),
        ),
        seat,
        piece(
            kit.reg,
            "slope_2x2",
            c::RED,
            Orientation::IDENTITY,
            kit.v(30, 4, 0),
        ),
        space,
        shift,
    ];
    let cables = vec![
        fiber(
            exit_of(kit.reg, &space, Dir::PosY, 0),
            exit_of(kit.reg, &motor, Dir::NegX, 0),
        ),
        fiber(
            exit_of(kit.reg, &shift, Dir::PosY, 0),
            exit_of(kit.reg, &motor, Dir::PosX, 1),
        ),
    ];
    ("helicopter", b, cables, seat)
}

/// Build the showroom in front of spawn: a flat floor of natural plates
/// high over the hillside (clear of trees, so how the vehicles drive
/// doesn't hang on where they land), each vehicle dropped onto it as a
/// loose construct, settled. Returns their construct ids and seats.
pub fn showroom(server: &mut Server) -> Vec<(&'static str, u32, Brick)> {
    showroom_on(server, true)
}

/// The showroom, on its floor or (`floor` false) on the ground, as for a
/// world to play in.
fn showroom_on(server: &mut Server, floor: bool) -> Vec<(&'static str, u32, Brick)> {
    let spawn = server.spawn().as_i64vec3();
    let reg = ShapeRegistry::builtin();
    if !floor {
        return place_showroom(server, None);
    }
    let (lo, hi) = (
        spawn + I64Vec3::new(-1140, 0, -1320),
        spawn + I64Vec3::new(660, 0, -60),
    );
    let ground = (lo.x..hi.x)
        .step_by(30)
        .flat_map(|x| (lo.z..hi.z).step_by(30).map(move |z| (x, z)))
        .map(|(x, z)| server.wg.surface_height(x, z))
        .max()
        .unwrap();
    let floor = ground + 300;
    server.load_around(WorldBox {
        min: I64Vec3::new(lo.x, floor - 100, lo.z),
        max: I64Vec3::new(hi.x, floor + 300, hi.z),
    });
    for x in (lo.x..hi.x).step_by(60) {
        for z in (lo.z..hi.z).step_by(60) {
            let mut b = piece(
                &reg,
                "plate_6x6",
                superbrick_common::colour::GREEN,
                Default::default(),
                I64Vec3::new(x, floor, z),
            );
            b.flags = BrickFlags::NATURAL;
            let r = server.world.place(&server.reg, b).expect("floor");
            server.touched(r.section);
        }
    }
    place_showroom(server, Some(floor + 4))
}

/// Each showroom vehicle dropped onto `top`, or (None) the ground under
/// it, as a loose construct, settled.
fn place_showroom(server: &mut Server, top: Option<i64>) -> Vec<(&'static str, u32, Brick)> {
    let spawn = server.spawn().as_i64vec3();
    let reg = ShapeRegistry::builtin();
    let mut out = Vec::new();
    for (k, x) in [-250i64, 0, 250, -750].into_iter().enumerate() {
        let corner = I64Vec3::new(spawn.x + x - 40, 0, spawn.z - 260);
        let top = top.unwrap_or_else(|| {
            (-6..20)
                .flat_map(|i| (-4..18).map(move |j| (i, j)))
                .map(|(i, j)| {
                    server
                        .wg
                        .surface_height(corner.x + i * 10, corner.z + j * 10)
                })
                .max()
                .unwrap()
        });
        server.load_around(WorldBox {
            min: I64Vec3::new(corner.x, top, corner.z) - 300,
            max: I64Vec3::new(corner.x, top, corner.z) + 600,
        });
        // Up from just over the ground until it's clear of trees and all.
        let (name, bricks, cables, seat) = (0..40)
            .map(|n| {
                vehicles(&reg, I64Vec3::new(corner.x, top + 24 + 12 * n, corner.z)).swap_remove(k)
            })
            .find(|(_, bricks, _, _)| {
                bricks
                    .iter()
                    .all(|b| server.world.overlapping(&reg, b).is_empty())
            })
            .expect("room above");
        for b in &bricks {
            server
                .world
                .place(&reg, *b)
                .unwrap_or_else(|e| panic!("{name}: {b:?}: {e:?}"));
        }
        for c in &cables {
            server.world.add_cable(c).expect("strung");
        }
        let i = server.lift_out(bricks, None);
        assert_eq!(
            server.constructs[i].cables.len(),
            cables.len(),
            "{name}'s fibres go with it"
        );
        out.push((name, server.constructs[i].id, seat));
    }
    out
}

/// The showroom's machines, built on the ground behind spawn: a crane
/// (a turntable on a motor stood on end, a jib on that) and a windmill (a
/// copper tower, a motor on top driving a turntable that faces out, two
/// sails across it), each on a natural plate with a solar panel. Returns
/// each one's bricks, as placed.
fn machines(server: &mut Server) -> Vec<(&'static str, Vec<Brick>)> {
    use std::f64::consts::FRAC_PI_2;
    use superbrick_common::colour as c;
    use superbrick_common::orientation::{Dir, Orientation};
    let reg = ShapeRegistry::builtin();
    let spawn = server.spawn().as_i64vec3();
    let up = Orientation::nearest(glam::DQuat::from_rotation_x(FRAC_PI_2));
    let face_up = Orientation::nearest(glam::DQuat::from_rotation_x(-FRAC_PI_2));
    let across = Orientation::nearest(
        glam::DQuat::from_rotation_z(FRAC_PI_2) * glam::DQuat::from_rotation_x(FRAC_PI_2),
    );
    let id = Orientation::IDENTITY;
    let crane = |at: I64Vec3| {
        let v = |x, y, z| at + I64Vec3::new(x, y, z);
        let mut b = vec![
            piece(&reg, "plate_4x4", c::COPPER, id, v(0, 0, 0)),
            piece(&reg, "solar_panel_2x2", c::DARK_BLUE, id, v(0, 4, 0)),
            piece(&reg, "wire_connector", c::DARK_GREY, id, v(0, 4, 20)),
            piece(&reg, "motor", c::DARK_GREY, up, v(20, 4, 20)),
            piece(&reg, "turntable", c::YELLOW, face_up, v(20, 44, 20)),
            piece(&reg, "brick_2x4", c::YELLOW, id, v(20, 64, 10)),
            piece(&reg, "plate_2x8", c::YELLOW, id, v(20, 76, -30)),
            piece(&reg, "brick_1x1", c::DARK_GREY, id, v(20, 64, -30)),
        ];
        b[0].flags = BrickFlags::NATURAL;
        b
    };
    let windmill = |at: I64Vec3| {
        let v = |x, y, z| at + I64Vec3::new(x, y, z);
        let mut b = vec![
            piece(&reg, "plate_4x4", c::COPPER, id, v(0, 0, 0)),
            piece(&reg, "solar_panel_2x2", c::DARK_BLUE, id, v(0, 4, 0)),
        ];
        // A copper pillar, a connector on top for the motor.
        for k in 0..5 {
            b.push(piece(
                &reg,
                "brick_2x2",
                c::COPPER,
                id,
                v(20, 4 + 12 * k, 0),
            ));
        }
        b.push(piece(&reg, "plate_2x2", c::COPPER, id, v(20, 64, 0)));
        b.push(piece(
            &reg,
            "wire_connector",
            c::DARK_GREY,
            id,
            v(20, 68, 0),
        ));
        b.extend([
            piece(&reg, "motor", c::DARK_GREY, facing(Dir::PosZ), v(20, 76, 0)),
            piece(&reg, "turntable", c::YELLOW, id, v(20, 76, 40)),
            piece(&reg, "plate_2x8", c::WHITE, up, v(20, 46, 60)),
            piece(&reg, "plate_2x8", c::WHITE, across, v(-10, 76, 64)),
        ]);
        b[0].flags = BrickFlags::NATURAL;
        b
    };
    let mut out = Vec::new();
    for (name, x) in [("crane", -150i64), ("windmill", 150)] {
        let corner = I64Vec3::new(spawn.x + x, 0, spawn.z + 250);
        let top = (0..4)
            .flat_map(|i| (0..4).map(move |j| (i, j)))
            .map(|(i, j)| {
                server
                    .wg
                    .surface_height(corner.x + i * 10, corner.z + j * 10)
            })
            .max()
            .unwrap();
        server.load_around(WorldBox {
            min: I64Vec3::new(corner.x, top, corner.z) - 300,
            max: I64Vec3::new(corner.x, top, corner.z) + 600,
        });
        let build = |at| {
            if name == "crane" {
                crane(at)
            } else {
                windmill(at)
            }
        };
        let bricks = (0..40)
            .map(|n| build(I64Vec3::new(corner.x, top + 12 * n, corner.z)))
            .find(|bricks| {
                bricks
                    .iter()
                    .all(|b| server.world.overlapping(&reg, b).is_empty())
            })
            .expect("room above");
        for b in &bricks {
            let r = server
                .world
                .place(&reg, *b)
                .unwrap_or_else(|e| panic!("{name}: {b:?}: {e:?}"));
            server.touched(r.section);
        }
        out.push((name, bricks));
    }
    out
}

/// The showroom's crane and windmill turn in the sun.
#[test]
fn the_showroom_machines_turn() {
    let mut server = Server::new(1, None);
    let spawn = server.spawn();
    let _a = join(&mut server, spawn);
    let built = machines(&mut server);
    let reg = ShapeRegistry::builtin();
    for (name, bricks) in &built {
        let mut world = World::new();
        for b in bricks {
            world.place(&reg, *b).unwrap();
        }
        let mut seen = HashSet::from([bricks[0].key()]);
        let mut todo = vec![bricks[0]];
        while let Some(b) = todo.pop() {
            for n in connect::connected(&reg, &world, &b) {
                if seen.insert(n.key()) {
                    todo.push(n);
                }
            }
        }
        assert_eq!(seen.len(), bricks.len(), "{name} holds together");
    }
    for _ in 0..30 {
        server.tick();
    }
    let turning: Vec<f64> = server
        .constructs
        .iter()
        .filter_map(|c| c.rotor.map(|r| r.angle))
        .collect();
    assert_eq!(turning.len(), 2, "both turn: {turning:?}");
    assert!(turning.iter().all(|a| a.abs() > 0.3), "{turning:?}");
}

#[test]
fn the_showroom_vehicles_drive() {
    use superbrick_common::kinetic;
    use superbrick_common::power::Key;
    let reg = ShapeRegistry::builtin();
    // Each whole: one connected piece, its fibres strung clear, its wheels
    // driven.
    for (name, bricks, cables, seat) in vehicles(&reg, I64Vec3::ZERO) {
        let mut world = World::new();
        for b in &bricks {
            world
                .place(&reg, *b)
                .unwrap_or_else(|e| panic!("{name}: {b:?}: {e:?}"));
        }
        let mut seen = HashSet::from([seat.key()]);
        let mut todo = vec![seat];
        while let Some(b) = todo.pop() {
            for n in connect::connected(&reg, &world, &b) {
                if seen.insert(n.key()) {
                    todo.push(n);
                }
            }
        }
        assert_eq!(seen.len(), bricks.len(), "{name} holds together");
        for c in &cables {
            assert!(c.valid(), "{name}: {c:?}");
            let (_, clear) = c.path(I64Vec3::ZERO, |x, z, lo, hi| {
                cable::column_top(&reg, &world, x, z, lo, hi)
            });

            assert!(clear, "{name}: {c:?} goes through something");
        }
        let wheels = kinetic::wheels(&reg, &bricks);
        let driven = wheels.iter().filter(|w| w.driven).count();
        let want = match name {
            "hovercraft" | "helicopter" => (0, 0),
            "buggy" => (4, 4),
            _ => (4, 2),
        };
        assert_eq!((wheels.len(), driven), want, "{name}: {wheels:?}");
    }

    let mut server = Server::new(1, None);
    let spawn = server.spawn();
    let a = join(&mut server, spawn);
    server.tick();
    let cars = showroom(&mut server);
    for _ in 0..200 {
        server.tick();
    }
    assert!(server.constructs.iter().all(|c| c.asleep), "all park");
    for c in &server.constructs {
        let (_, rot) = server.physics.pose(c.body);
        assert!((rot * DVec3::Y).y > 0.9, "construct {} parks upright", c.id);
    }
    drain(&a);
    let keys = |keys: &[Key]| {
        ClientMsg::Drive(superbrick_common::power::Input::keys(
            keys.iter().fold(0, |k, key| k | key.bit()),
        ))
    };
    // What players were last told is lit on construct `id`.
    let lit = |a: &ClientEnd, id: u32| {
        drain(a)
            .into_iter()
            .filter_map(|m| match m {
                ServerMsg::ConstructLit { id: i, pipes, .. } if i == id => Some(pipes),
                _ => None,
            })
            .next_back()
    };
    for (name, id, seat) in cars {
        let k = server.constructs.iter().position(|c| c.id == id).unwrap();
        let body = server.constructs[k].body;
        let (start, rot) = server.physics.pose(body);
        a.send(ClientMsg::Position(start)).unwrap();
        a.send(ClientMsg::BoardConstruct {
            id,
            seat: WireBrick::new(&seat),
        })
        .unwrap();
        // Nothing held: it stays put (the helicopter, its weight held up
        // by its rotor, slides a little).
        for _ in 0..30 {
            server.tick();
        }
        let (still, _) = server.physics.pose(body);
        let drift = DVec3::new(still.x - start.x, 0.0, still.z - start.z).length();
        let most = if name == "helicopter" { 100.0 } else { 40.0 };
        assert!(drift < most, "{name} waits: {start} -> {still}");
        if name == "helicopter" {
            // Up, then holding its height, then down.
            a.send(keys(&[Key::SPACE])).unwrap();
            for _ in 0..60 {
                server.tick();
            }
            let (high, _) = server.physics.pose(body);
            assert!(high.y > still.y + 250.0, "climbed: {still} -> {high}");
            a.send(keys(&[])).unwrap();
            for _ in 0..30 {
                server.tick();
            }
            let (held, rot) = server.physics.pose(body);
            for _ in 0..60 {
                server.tick();
            }
            let (kept, _) = server.physics.pose(body);
            assert!((kept.y - held.y).abs() < 20.0, "hovers: {held} -> {kept}");
            assert!((rot * DVec3::Y).y > 0.95, "level");
            a.send(keys(&[Key::SHIFT])).unwrap();
            for _ in 0..30 {
                server.tick();
            }
            let (low, _) = server.physics.pose(body);
            assert!(low.y < kept.y - 100.0, "sank: {kept} -> {low}");
        } else {
            // W: along the way it faces.
            let ahead = rot * DVec3::NEG_Z;
            a.send(keys(&[Key::W])).unwrap();
            for _ in 0..60 {
                server.tick();
            }
            let (went, _) = server.physics.pose(body);
            let moved = (went - still).dot(ahead);
            // Its fibres from W glow for everyone.
            let on = lit(&a, id).unwrap_or_default();

            assert!(moved > 200.0, "{name} drove: {still} -> {went}");
            assert!(!on.is_empty(), "{name}'s fibres light up");
            // S: back the way it came (once it's stopped going forwards,
            // which takes a hovercraft a while, and until it backs into
            // something): over a second at some point.
            a.send(keys(&[Key::S])).unwrap();
            let mut track = Vec::new();
            for _ in 0..75 {
                server.tick();
                track.push(server.physics.pose(body).0);
            }
            let back = track
                .windows(31)
                .map(|w| (w[30] - w[0]).dot(-ahead))
                .fold(f64::MIN, f64::max);
            assert!(back > 40.0, "{name} backed: {track:?}");
            // Clear of whatever it backed into...
            a.send(keys(&[Key::W])).unwrap();
            for _ in 0..15 {
                server.tick();
            }
            // ...A: round to the left (anticlockwise from above).
            a.send(keys(&[Key::A])).unwrap();
            // Added up a tick at a time, so a whole spin counts.
            let (_, mut was) = server.physics.pose(body);
            let mut turned = 0.0;
            for _ in 0..45 {
                server.tick();
                let (_, now) = server.physics.pose(body);
                let (f0, f1) = (was * DVec3::NEG_Z, now * DVec3::NEG_Z);
                turned += f0.cross(f1).y.atan2(f0.dot(f1));
                was = now;
            }
            assert!(turned > 0.3, "{name} turned left: {turned}");
        }
        a.send(ClientMsg::Leave).unwrap();
        for _ in 0..60 {
            server.tick();
        }
        assert_eq!(
            lit(&a, id),
            Some(Vec::new()),
            "{name}'s fibres go dark when left"
        );
        drain(&a);
    }
}

/// Writes a world with the showroom's vehicles parked on the ground near
/// spawn to `$SUPERBRICK_SAVES/seed-<SUPERBRICK_SEED>` (default 2): run with
/// `--ignored`. It won't touch a world that's already there.
#[test]
#[ignore]
fn showroom_world() {
    let root = std::path::PathBuf::from(std::env::var("SUPERBRICK_SAVES").unwrap());
    let seed: u64 = std::env::var("SUPERBRICK_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(2);
    let dir = root.join(format!("seed-{seed}"));
    assert!(!dir.exists(), "{} is already there", dir.display());
    let saves = Box::new(RegionStore::new(FsBackend::new(&dir).unwrap()));
    let mut server = Server::new(seed, Some(saves));
    for (name, id, _) in showroom_on(&mut server, false) {
        eprintln!("{name} is construct {id}");
    }
    machines(&mut server);
    for _ in 0..300 {
        server.tick();
    }
    assert!(
        server
            .constructs
            .iter()
            .all(|c| c.asleep || c.rotor.is_some()),
        "all parked"
    );
    server.save();
    std::fs::write(
        dir.join("world.txt"),
        format!("name=Showroom (seed {seed})\nseed={seed}\n"),
    )
    .unwrap();
}
