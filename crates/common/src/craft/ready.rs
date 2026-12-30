//! Vehicles ready to drive or fly: one of each kind, to set down in a
//! creative world, to learn from, and for tests to drive.
//!
//! They're built of the game's own pieces by name, so what's here panics
//! only if a piece is renamed or can't be put as it's put here, which its
//! test tells.

use glam::I64Vec3;

use crate::cable::{self, Cable};
use crate::colour as c;
use crate::orientation::{Dir, Orientation};
use crate::shape::ShapeRegistry;
use crate::world::Brick;

/// What each of [`vehicles`] is called, the shape that stands for it, and how
/// it's driven.
pub const NAMES: [&str; 5] = ["hovercraft", "buggy", "cart", "helicopter", "jet"];
pub const SHOWN: [&str; 5] = [
    "propeller",
    "wheel",
    "solar_panel_2x2",
    "rotor",
    "jet_engine",
];
pub const HOW: [&str; 5] = [
    "W and S go, A and D turn",
    "W and S go, A and D turn",
    "W and S go, A and D turn, by the sun",
    "Space goes up, Shift down",
    "W and S go, A and D turn; when it's fast, Space takes off and Shift comes down and brakes",
];

/// A vehicle: its name, bricks, the fibres between them, and its
/// seat.
pub type Vehicle = (&'static str, Vec<Brick>, Vec<Cable>, Brick);

/// Every vehicle, each its bricks with `at` the bottom
/// corner of its footprint (where its wheels or plates meet the ground),
/// and its seat. All face -z, and are driven by key sensors (§5.3) wired
/// to their motors: W and S forwards and back, A and D turning by running
/// their sides against each other, and the helicopter's Space and Shift
/// up and down.
pub fn vehicles(reg: &ShapeRegistry, at: I64Vec3) -> Vec<Vehicle> {
    let kit = Kit { reg, at };
    vec![
        hovercraft(&kit),
        buggy(&kit),
        cart(&kit),
        helicopter(&kit),
        jet(&kit),
    ]
}

/// The jet by itself.
pub fn jet_at(reg: &ShapeRegistry, at: I64Vec3) -> Vehicle {
    jet(&Kit { reg, at })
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
            let back = crate::orientation::Dir::from_vec(-toward.vec()).unwrap();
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

/// Headlamps of the hovercraft, one stud each, on the front of its deck:
/// shut in by bricks on all sides but the front (-z), which is all it takes
/// to throw a beam.
fn deck_lamps(kit: &Kit, b: &mut Vec<Brick>) {
    let across = facing(Dir::NegX);
    let mut add = |name: &str, colour, turned, x: i64, y, z| {
        b.push(piece(kit.reg, name, colour, turned, kit.v(x, y, z)));
    };
    for x in [0, 50] {
        add("brick_1x1", c::LAMP, across, x + 10, 4, 0);
        add("brick_1x1", c::WHITE, across, x + 10, 4, 10);
        // (Two deep, so that they hold.)
        add("brick_1x2", c::WHITE, Orientation::IDENTITY, x, 4, 0);
        add("brick_1x2", c::WHITE, Orientation::IDENTITY, x + 20, 4, 0);
        add("plate_2x3", c::WHITE, across, x, 16, 0);
    }
}

/// The buggy's, on plates under the front of its chassis. The motors behind
/// close their backs. (No bigger, as a front wheel comes off in a fall that
/// much sooner the more is near it.)
fn front_lamps(kit: &Kit, b: &mut Vec<Brick>) {
    let across = facing(Dir::NegX);
    let mut add = |name: &str, colour, x: i64, y| {
        b.push(piece(kit.reg, name, colour, across, kit.v(x, y, -10)));
    };
    for x in [0, 50] {
        add("plate_2x3", c::COPPER, x, 12);
        add("brick_1x1", c::YELLOW, x, 16);
        add("brick_1x1", c::LAMP, x + 10, 16);
        add("brick_1x1", c::YELLOW, x + 20, 16);
        add("plate_1x3", c::YELLOW, x, 28);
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
    deck_lamps(kit, &mut b);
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
    // And one on the chassis, for the key sensors.
    b.push(piece(
        kit.reg,
        "battery_2x2",
        c::BLACK,
        Orientation::IDENTITY,
        kit.v(30, 20, 50),
    ));
    front_lamps(kit, &mut b);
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

/// A jet: a copper deck on wheels that roll freely, and over it a wing two
/// plates thick with an engine under either side. W runs both and S runs
/// them backwards; A and D run one forwards and the other back, which with W
/// leaves one off. Space takes it up off its wheels and Shift down.
fn jet(kit: &Kit) -> Vehicle {
    let level = Orientation::IDENTITY;
    let mut b = Vec::new();
    let mut cables = Vec::new();
    kit.chassis(&mut b);
    let mut put = |name: &str, colour, orient, x, y, z| {
        let p = piece(kit.reg, name, colour, orient, kit.v(x, y, z));
        b.push(p);
        p
    };
    for z in [0, 100] {
        put("bearing", c::LIGHT_GREY, facing(Dir::NegX), 0, 20, z);
        put("bearing", c::LIGHT_GREY, facing(Dir::PosX), 60, 20, z);
    }
    let seat = put("seat_2x2", c::BLACK, level, 30, 20, 20);
    put("battery_2x2", c::BLACK, level, 30, 20, 80);
    // The wing on struts over the back wheels, its plates' seams covered.
    for x in [0, 60] {
        put("brick_2x2", c::WHITE, level, x, 40, 100);
        put("plate_2x2", c::WHITE, level, x, 52, 100);
        put("plate_2x2", c::WHITE, level, x, 56, 100);
    }
    for k in 0..5 {
        put("plate_8x8", c::WHITE, level, 80 * k - 160, 60, 60);
    }
    for k in 0..4 {
        put("plate_8x8", c::WHITE, level, 80 * k - 120, 64, 60);
    }
    put("brick_1x4", c::RED, level, 40, 68, 100);
    let left = put("jet_engine", c::LIGHT_GREY, level, -100, 20, 40);
    let right = put("jet_engine", c::LIGHT_GREY, level, 140, 20, 40);
    let sides = [(left, Dir::PosX), (right, Dir::NegX)];
    for ((engine, inner), x) in sides.into_iter().zip([0, 60]) {
        let from = put("wire_connector", c::DARK_GREY, level, x, 20, 40);
        let out = Dir::from_vec(-inner.vec()).unwrap();
        let to = (cable::exits_of(kit.reg, &engine, cable::CableKind::Wire)
            .into_iter()
            .flatten())
        .find(|e| e.1 == inner)
        .unwrap();
        cables.push(Cable::new(
            exit_of(kit.reg, &from, out, 0),
            to,
            cable::CableKind::Wire,
            c::BLACK,
        ));
    }
    let (l, r) = (&sides[..1], &sides[1..]);
    for (name, x, z, engines) in [
        ("key_w", 20, 40, &sides[..]),
        ("key_s-", 40, 40, &sides[..]),
        ("key_a-", 0, 60, l),
        ("key_d", 20, 60, l),
        ("key_a", 40, 60, r),
        ("key_d-", 60, 60, r),
    ] {
        let k = kit.key(name, x, 20, z);
        b.push(k);
        for (engine, inner) in engines {
            cables.push(fiber(
                exit_of(kit.reg, &k, Dir::PosY, 0),
                // (What shares an input is one network: W's and S's both
                // engines', the others' one engine's.)
                exit_of(kit.reg, engine, *inner, (engines.len() == 1) as usize),
            ));
        }
    }
    for z in [0, 100] {
        kit.side(&mut b, 0, z, Dir::NegX);
        kit.side(&mut b, 80, z, Dir::PosX);
    }
    ("jet", b, cables, seat)
}

/// A piece turned by `orient` whose bounds start at `min`.
pub fn piece(
    reg: &ShapeRegistry,
    name: &str,
    colour: crate::shape::Colour,
    orient: crate::orientation::Orientation,
    min: I64Vec3,
) -> Brick {
    use crate::power::{Key, key_state};
    // "key_w" and the like: a key sensor set to that key; "key_w-" one
    // driving at -100%.
    let (name, back) = name.strip_suffix('-').map_or((name, false), |n| (n, true));
    let (shape, mut state) = reg
        .by_name(name)
        .map(|s| (s, 0))
        .or_else(|| {
            let key = match name.strip_prefix("key_")? {
                "w" => Key::W,
                "a" => Key::A,
                "s" => Key::S,
                "d" => Key::D,
                "space" => Key::SPACE,
                "shift" => Key::SHIFT,
                _ => return None,
            };
            Some((reg.by_name("key_sensor")?, key.code()))
        })
        .unwrap_or_else(|| panic!("{name}"));
    if back {
        state = key_state(Key::of_state(state), -1.0);
    }
    let lo = reg.get(shape).unwrap().placed_bounds(orient).min;
    Brick {
        kind: crate::shape::BrickKind { shape, colour },
        pos: min - lo.as_i64vec3(),
        orient,
        flags: Default::default(),
        state,
    }
}

/// The turn that points a piece's front (-z) along `d`.
pub fn facing(d: crate::orientation::Dir) -> crate::orientation::Orientation {
    use crate::orientation::{Dir, Orientation};
    (0..4)
        .map(Orientation::yaw)
        .find(|o| o.apply_dir(Dir::NegZ) == d)
        .unwrap()
}

/// The `k`-th of `b`'s cable exits facing `d`: for a motor facing that
/// way, 0 is its forward input and 1 its backward.
pub fn exit_of(
    reg: &ShapeRegistry,
    b: &Brick,
    d: crate::orientation::Dir,
    k: usize,
) -> (I64Vec3, crate::orientation::Dir) {
    cable::exits(reg, b)
        .unwrap_or_else(|| panic!("{b:?} takes no cable"))
        .0
        .into_iter()
        .filter(|e| e.1 == d)
        .nth(k)
        .unwrap_or_else(|| panic!("{b:?} has no exit {k} facing {d:?}"))
}

/// A fibre between two exits.
pub fn fiber(
    a: (I64Vec3, crate::orientation::Dir),
    b: (I64Vec3, crate::orientation::Dir),
) -> Cable {
    Cable::new(a, b, cable::CableKind::Fiber, crate::colour::WHITE)
}
