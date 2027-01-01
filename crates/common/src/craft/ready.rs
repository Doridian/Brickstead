//! Vehicles ready to drive or fly: one of each kind, to set down in a
//! creative world, to learn from, and for tests to drive.
//!
//! They're built of the game's own pieces by name, so what's here panics
//! only if a piece is renamed or can't be put as it's put here, which its
//! test tells.

use glam::I64Vec3;

use crate::cable::{self, Cable};
use crate::colour as c;
use crate::kinetic::MotorSetting;
use crate::orientation::{Dir, Orientation};
use crate::shape::{Colour, ShapeRegistry};
use crate::world::Brick;

/// What each of [`vehicles`] is called, the shape that stands for it, and how
/// it's driven.
pub const NAMES: [&str; 8] = [
    "hovercraft",
    "buggy",
    "cart",
    "helicopter",
    "jet",
    "boat",
    "minecart",
    "wagon",
];
pub const SHOWN: [&str; 8] = [
    "propeller",
    "wheel",
    "solar_panel_2x2",
    "rotor",
    "jet_engine",
    "seat_2x2",
    "rail_wheel",
    "coupler",
];
pub const HOW: [&str; 8] = [
    "W and S go, A and D turn, L turns its lamps on and off",
    "W and S go, A and D turn, L turns its lamps on and off",
    "W and S go, A and D turn, by the sun",
    "Space goes up, Shift down",
    "W and S go, A and D turn; when it's fast, Space takes off and Shift comes down and brakes",
    "W and S go, A and D turn, on the water",
    "on rails: W and S go, Shift brakes",
    "on rails: it rolls, and holds on to a minecart it meets end to end",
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
        boat(&kit),
        minecart(&kit),
        wagon(&kit),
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

/// Two headlamps, one stud each, on copper whose top is at `y`, their fronts
/// at `z`: each shut in by bricks of `colour` on all sides but the front
/// (-z), which is all it takes to throw a beam. On top of each lies the light
/// pipe that switches it: a fibre hub. Returns those.
fn headlamps(kit: &Kit, b: &mut Vec<Brick>, colour: Colour, y: i64, z: i64) -> [Brick; 2] {
    let level = Orientation::IDENTITY;
    [(10, 10), (60, 50)].map(|(x, over)| {
        let mut add = |name: &str, colour, x, y, z| {
            let p = piece(kit.reg, name, colour, level, kit.v(x, y, z));
            b.push(p);
            p
        };
        add("brick_1x1", c::LAMP, x, y, z);
        add("brick_1x1", colour, x, y, z + 10);
        add("brick_1x1", colour, x - 10, y, z);
        add("brick_1x1", colour, x + 10, y, z);
        add("fiber_hub", c::MEDIUM_BLUE, over, y + 12, z)
    })
}

/// A key that turns what's beside `hubs` on, and pressed again off, as a
/// stack of logic 2 x 2 studs wide standing at (x, y, z) on copper. The key
/// sensor is on top. While it's only just been pressed, a gate delay long,
/// it's on and what NOT makes of it still is too: that's what AND sees. XOR
/// is fed its own light, so it stays as it is, till that flash turns it over;
/// its light leaves it towards `out`, along z.
fn light_key(
    kit: &Kit,
    (b, cables): (&mut Vec<Brick>, &mut Vec<Cable>),
    (x, y, z): (i64, i64, i64),
    hubs: [Brick; 2],
    out: Dir,
) {
    let level = Orientation::IDENTITY;
    let mut add = |name: &str, colour, turned, up| {
        let p = piece(kit.reg, name, colour, turned, kit.v(x, y + up, z));
        b.push(p);
        p
    };
    // (What's between them, which carries their power, keeps the ends of
    // their fibres from touching, and has them long enough to be strung.)
    let turned = if out == Dir::PosZ {
        level
    } else {
        facing(Dir::PosZ)
    };
    let xor = add("gate_xor", c::ORANGE, turned, 0);
    add("plate_1x2", c::COPPER, level, 4);
    add("plate_1x2", c::COPPER, level, 8);
    let and = add("gate_and", c::MEDIUM_BLUE, facing(Dir::NegX), 12);
    add("plate_1x2", c::COPPER, level, 16);
    add("plate_1x2", c::COPPER, level, 20);
    let not = add("gate_not", c::RED, level, 24);
    let key = add("key_l", c::DARK_GREY, level, 28);
    let at = |b: &Brick, d| exit_of(kit.reg, b, d, 0);
    cables.extend([
        fiber(at(&key, Dir::NegZ), at(&and, Dir::NegZ)),
        fiber(at(&and, Dir::NegZ), at(&not, Dir::NegZ)),
        fiber(at(&not, Dir::PosZ), at(&and, Dir::PosZ)),
        fiber(at(&and, Dir::PosX), at(&xor, Dir::PosX)),
        // Its own light comes back to it from the lamps.
        fiber(at(&xor, out), at(&hubs[1], Dir::PosY)),
        fiber(at(&hubs[1], Dir::PosY), at(&hubs[0], Dir::PosY)),
        fiber(at(&hubs[0], Dir::PosY), at(&xor, Dir::NegX)),
    ]);
}

/// A hovercraft: a copper floor with a skirt hanging under its edge and a hole
/// in its middle, over which a fan stands on a motor of its own and blows it
/// up. Behind that two motors on pillars, each turning a propeller that pushes
/// it: both the same way it goes, one each way it turns. Every motor takes its
/// power from the wire connector it touches.
fn hovercraft(kit: &Kit) -> Vehicle {
    let (level, across) = (Orientation::IDENTITY, facing(Dir::NegX));
    let up = Orientation::nearest(glam::DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2));
    let mut b = Vec::new();
    let mut put = |name: &str, colour, orient, x, y, z| {
        let p = piece(kit.reg, name, colour, orient, kit.v(x, y, z));
        b.push(p);
        p
    };
    // The skirt, over the seams of the floor above it.
    for z in [0, 190] {
        put("skirt_1x4", c::BLACK, across, 0, 0, z);
        put("skirt_1x4", c::BLACK, across, 40, 0, z);
    }
    for x in [0, 70] {
        for z in [10, 50, 90, 130] {
            put("skirt_1x4", c::BLACK, level, x, 0, z);
        }
        put("skirt_1x2", c::BLACK, level, x, 0, 170);
    }
    for x in [0, 60] {
        put("plate_2x6", c::COPPER, level, x, 12, 60);
        // (And over them, to hold it together beside the hole.)
        put("plate_2x4", c::COPPER, level, x, 16, 40);
        put("plate_2x4", c::COPPER, level, x, 16, 100);
        put("plate_2x4", c::COPPER, level, x, 16, 140);
    }
    for (name, z) in [
        ("plate_4x8", 0),
        ("plate_2x8", 40),
        ("plate_4x8", 120),
        ("plate_4x8", 160),
    ] {
        put(name, c::COPPER, across, 0, 12, z);
    }
    // The fan, on a beam over the hole.
    put("plate_2x8", c::COPPER, across, 0, 16, 80);
    put("wire_connector", c::DARK_GREY, level, 10, 20, 80);
    let fan = put("motor", c::DARK_GREY, up, 30, 20, 80).key();
    put("propeller", c::WHITE, up, 10, 60, 60);

    let seat = put("seat_2x2", c::BLACK, level, 30, 16, 40);
    put("slope_2x2", c::WHITE, level, 30, 16, 0);
    put("battery_2x2", c::BLACK, level, 0, 16, 20);
    put("battery_2x2", c::BLACK, level, 0, 20, 40);

    let [left, right] = [0, 60].map(|x| {
        put("brick_2x2", c::COPPER, level, x, 20, 120);
        put("wire_connector", c::DARK_GREY, level, x, 32, 120);
        put("propeller", c::WHITE, level, x - 20, 20, 160);
        put("motor", c::DARK_GREY, facing(Dir::PosZ), x, 40, 120)
    });
    // W (+100%) and S (-100%) on one fibre to both motors' sides, and A and D
    // on another, to the light pipe on top of the right one and, turned the
    // other way by an inverter, to that on top of the left one. A motor adds
    // up what it's sent, as a fibre does.
    let mut key = |name: &str, x, z| put(name, c::DARK_GREY, level, x, 16, z);
    let (w, s) = (key("key_w", 20, 120), key("key_s-", 40, 120));
    let (a, d) = (key("key_a", 20, 140), key("key_d-", 40, 140));
    let turns = put("fiber_hub", c::MEDIUM_BLUE, level, 60, 60, 140);
    let other = put("fiber_hub", c::MEDIUM_BLUE, level, 0, 60, 140);
    let inverter = put("inverter", c::PURPLE, facing(Dir::PosX), 60, 60, 120);
    let at = |b: &Brick, d| exit_of(kit.reg, b, d, 0);
    let mut cables = vec![
        fiber(at(&w, Dir::PosY), at(&left, Dir::PosX)),
        fiber(at(&w, Dir::PosY), at(&right, Dir::NegX)),
        fiber(at(&s, Dir::PosY), at(&right, Dir::NegX)),
        fiber(at(&a, Dir::PosY), at(&turns, Dir::NegX)),
        fiber(at(&d, Dir::PosY), at(&turns, Dir::NegX)),
        fiber(at(&turns, Dir::PosX), at(&inverter, Dir::PosX)),
        fiber(at(&inverter, Dir::NegX), at(&other, Dir::PosX)),
    ];
    let hubs = headlamps(kit, &mut b, c::WHITE, 16, 0);
    // (Up over the batteries, for its fibres to clear them.)
    b.push(piece(
        kit.reg,
        "brick_2x2",
        c::COPPER,
        level,
        kit.v(60, 20, 40),
    ));
    light_key(kit, (&mut b, &mut cables), (60, 32, 40), hubs, Dir::NegZ);
    // (Half again as fast as built, which lifts it well clear.)
    let fast = MotorSetting {
        speed: 9,
        ..Default::default()
    };
    if let Some(m) = b.iter_mut().find(|b| b.key() == fan) {
        m.state = fast.state();
    }
    ("hovercraft", b, cables, seat)
}

/// A buggy: a motor turning each wheel, two rows of key sensors
/// between, the seat and battery up on the motors. A wire connector on
/// each motor: the back ones beside the battery, wired to the front.
fn buggy(kit: &Kit) -> Vehicle {
    let level = Orientation::IDENTITY;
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
    // Its headlamps on plates under the front of its chassis, and the key for
    // them on the battery at the back. The light between them goes over the front motors,
    // by hubs on the connectors there.
    for x in [0, 60] {
        let plate = kit.v(x, 12, -20);
        b.push(piece(kit.reg, "plate_2x3", c::COPPER, level, plate));
    }
    let lamps = headlamps(kit, &mut b, c::YELLOW, 16, -20);
    let over = [(10, 0), (50, 1)].map(|(x, k)| {
        let hub = piece(kit.reg, "fiber_hub", c::MEDIUM_BLUE, level, kit.v(x, 48, 0));
        b.push(hub);
        cables.push(fiber(
            exit_of(kit.reg, &hub, Dir::NegZ, 0),
            exit_of(kit.reg, &lamps[k], Dir::PosY, 0),
        ));
        hub
    });
    light_key(kit, (&mut b, &mut cables), (30, 52, 100), over, Dir::NegZ);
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

/// A jet: a copper deck on wheels that roll freely, with a pointed nose
/// before it and a tail behind, and over it a wing two plates thick, swept
/// back, with an engine under either side. W runs both and S runs them
/// backwards; A and D run one forwards and the other back, which with W leaves
/// one off. Space takes it up off its wheels and Shift down.
fn jet(kit: &Kit) -> Vehicle {
    let level = Orientation::IDENTITY;
    let mut b = Vec::new();
    let mut cables = Vec::new();
    let mut put = |name: &str, colour, orient, x, y, z| {
        let p = piece(kit.reg, name, colour, orient, kit.v(x, y, z));
        b.push(p);
        p
    };
    // The deck, its seam well covered: the wheels jolt it.
    put("plate_8x8", c::COPPER, level, 0, 16, 0);
    put("plate_4x8", c::COPPER, facing(Dir::NegX), 0, 16, 80);
    put("plate_8x8", c::COPPER, level, 0, 12, 30);
    for z in [0, 100] {
        put("bearing", c::LIGHT_GREY, facing(Dir::NegX), 0, 20, z);
        put("bearing", c::LIGHT_GREY, facing(Dir::PosX), 60, 20, z);
    }
    let seat = put("seat_2x2", c::BLACK, level, 30, 20, 20);
    for x in [20, 40] {
        put("battery_2x2", c::BLACK, level, x, 20, 80);
    }
    let engines = [-100, 140].map(|x| put("jet_engine", c::LIGHT_GREY, level, x, 20, 40));
    // In either side the engine's wire and its key sensors, all on one
    // input, which adds them up.
    let sides = [
        (0, Dir::NegX, ["key_a-", "key_s-", "key_w", "key_d"]),
        (60, Dir::PosX, ["key_a", "key_s-", "key_w", "key_d-"]),
    ];
    for ((x, out, keys), engine) in sides.into_iter().zip(engines) {
        let inner = Dir::from_vec(-out.vec()).unwrap();
        let from = put("wire_connector", c::DARK_GREY, level, x, 20, 40);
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
        for (name, (y, z)) in (keys.into_iter()).zip([(20, 20), (28, 40), (20, 60), (20, 80)]) {
            let key = put(name, c::DARK_GREY, level, x, y, z);
            cables.push(fiber(
                exit_of(kit.reg, &key, out, 0),
                exit_of(kit.reg, &engine, inner, 0),
            ));
        }
    }
    fuselage(&mut put);
    wings(&mut put);
    for z in [0, 100] {
        kit.side(&mut b, 0, z, Dir::NegX);
        kit.side(&mut b, 80, z, Dir::PosX);
    }
    ("jet", b, cables, seat)
}

/// Puts a piece by name, colour, turn and place.
type Put<'a> = dyn FnMut(&str, Colour, Orientation, i64, i64, i64) -> Brick + 'a;

/// The jet's nose, cockpit, sides and tail.
fn fuselage(put: &mut Put) {
    let (level, across) = (Orientation::IDENTITY, facing(Dir::NegX));
    // The nose, on a plate under the deck.
    put("plate_4x8", c::WHITE, level, 20, 12, -60);
    for x in [20, 40] {
        put("slope_2x2", c::RED, level, x, 16, -60);
        put("slope_2x2", c::WHITE, level, x, 28, -40);
        put("slope_2x2", c::BLUE_GLASS, level, x, 40, 0);
    }
    put("brick_4x4", c::WHITE, level, 20, 16, -40);
    put("plate_2x4", c::WHITE, across, 20, 28, -20);
    put("brick_2x4", c::BLACK, across, 20, 20, 0);
    // (It's what hits things: these hold it from above as well.)
    for y in [32, 36] {
        put("plate_4x4", c::WHITE, level, 20, y, -20);
    }
    for x in [0, 60] {
        // The sides, over the front wheels and the back ones, so they hold
        // on to those, and up to the wing.
        put("brick_2x2", c::WHITE, level, x, 28, 20);
        put("plate_2x2", c::WHITE, level, x, 36, 40);
        put("brick_2x4", c::WHITE, level, x, 28, 60);
        put("brick_2x8", c::RED, level, x, 40, 0);
        put("brick_2x4", c::RED, level, x, 40, 80);
        for y in [52, 56] {
            put("plate_2x8", c::WHITE, level, x, y, 40);
        }
    }
    // Behind the seat, and out over the back.
    put("brick_2x4", c::WHITE, across, 20, 20, 100);
    put("brick_4x8", c::WHITE, level, 20, 32, 80);
    put("brick_2x4", c::WHITE, across, 20, 44, 80);
    put("brick_4x8", c::WHITE, level, 20, 44, 100);
    put("plate_4x8", c::WHITE, level, 20, 56, 80);
    // The tail: a level fin of two plates, and one that stands on it.
    put("plate_4x8", c::WHITE, across, 0, 56, 160);
    for x in [-20, 60] {
        put("plate_4x4", c::RED, level, x, 60, 160);
    }
    put("slope_2x2", c::WHITE, level, 30, 60, 120);
    put("brick_2x6", c::WHITE, level, 30, 60, 140);
    put("slope_2x2", c::RED, level, 30, 72, 140);
    put("brick_2x4", c::RED, level, 30, 72, 160);
    put("slope_2x2", c::RED, level, 30, 84, 160);
    put("brick_2x2", c::RED, level, 30, 84, 180);
}

/// The jet's wing: each layer's plates cover the seams of the other's.
fn wings(put: &mut Put) {
    let level = Orientation::IDENTITY;
    let mut plate = |name: &str, colour, x, y, z| {
        put(name, colour, level, x, y, z);
    };
    for (x, z) in [(-160, 60), (-80, 40), (0, 40), (80, 40), (160, 60)] {
        plate("plate_8x8", c::WHITE, x, 60, z);
    }
    for (x, z) in [(-120, 50), (-40, 40), (40, 40), (120, 50)] {
        plate("plate_8x8", c::WHITE, x, 64, z);
    }
    for x in [-160, 200] {
        plate("plate_4x8", c::RED, x, 64, 70);
    }
}

/// A boat: a hull of two courses of bricks, a motor on either side of its
/// stern turning a propeller under water, and a copper deck, on whose either
/// edge a row of key sensors has all it's to do next to it: all on one input,
/// which adds them up.
fn boat(kit: &Kit) -> Vehicle {
    let (level, across) = (Orientation::IDENTITY, facing(Dir::NegX));
    let mut b = Vec::new();
    let mut cables = Vec::new();
    let mut put = |name: &str, colour, orient, x, y, z| {
        let p = piece(kit.reg, name, colour, orient, kit.v(x, y, z));
        b.push(p);
        p
    };
    for z in [0, 40, 80] {
        put("brick_4x8", c::RED, across, 0, 20, z);
        put("plate_4x8", c::COPPER, across, 0, 44, z);
    }
    put("brick_4x4", c::RED, level, 20, 20, 120);
    put("brick_2x8", c::WHITE, across, 0, 32, 0);
    for z in [20, 60] {
        put("brick_4x8", c::WHITE, across, 0, 32, z);
    }
    put("brick_4x6", c::WHITE, level, 20, 32, 100);
    put("plate_4x4", c::COPPER, level, 20, 44, 120);
    put("plate_4x8", c::COPPER, across, 0, 48, 100);
    put("plate_2x8", c::COPPER, across, 0, 48, 140);
    let sides = [(0, Dir::NegX), (60, Dir::PosX)].map(|(x, out)| {
        put("brick_2x2", c::WHITE, level, x, 32, 100);
        put("propeller", c::WHITE, level, x - 20, 0, 160);
        for z in [120, 140] {
            put("wire_connector", c::DARK_GREY, level, x, 40, z);
        }
        (
            x,
            out,
            put("motor", c::DARK_GREY, facing(Dir::PosZ), x, 20, 120),
        )
    });
    for z in [110, 130] {
        put("battery_2x2", c::BLACK, level, 30, 52, z);
    }
    put("slope_2x2", c::WHITE, level, 30, 48, 20);
    let seat = put("seat_2x2", c::BLACK, level, 30, 48, 60);
    for (x, out, motor) in sides {
        let turns = if x == 0 {
            ["key_a-", "key_d"]
        } else {
            ["key_a", "key_d-"]
        };
        for (name, z) in ["key_w", "key_s-"]
            .into_iter()
            .chain(turns)
            .zip([20, 40, 60, 80])
        {
            let k = put(name, c::DARK_GREY, level, x, 48, z);
            cables.push(fiber(
                exit_of(kit.reg, &k, out, 0),
                exit_of(kit.reg, &motor, out, 0),
            ));
        }
    }
    ("boat", b, cables, seat)
}

/// What both that go on rails stand on: a copper floor low between wheels as
/// far apart as rails are, each pair on an axle at 20 or 100 along z, and a
/// tub's sides over them, with a coupler at either end, whose plates lie on
/// what's 38 up over the axles. The wheels' bottoms are at 0, and the floor
/// just over the rails.
fn on_rails(kit: &Kit, colour: Colour) -> Vec<Brick> {
    let (level, across) = (Orientation::IDENTITY, facing(Dir::NegX));
    let mut b = Vec::new();
    let mut put = |name: &str, colour, orient, x, y, z| {
        b.push(piece(kit.reg, name, colour, orient, kit.v(x, y, z)));
    };
    put("plate_6x12", c::COPPER, level, 0, 6, 0);
    for z in [0, 80] {
        for x in [-20, 60] {
            put("rail_wheel", c::DARK_GREY, across, x, 0, z);
        }
    }
    for x in [0, 50] {
        put("brick_1x10", colour, level, x, 30, 10);
        put("brick_1x8", colour, level, x, 42, 20);
    }
    for (turn, z, wall) in [(level, -30, 10), (facing(Dir::PosZ), 90, 100)] {
        put("coupler", c::DARK_GREY, turn, 20, 38, z);
        put("brick_1x6", colour, across, 0, 42, wall);
    }
    b
}

/// A minecart: two motors, both the same way round, each turning a wheel on
/// the left; those on the right turn freely. So W and S are all there is to
/// wire: before each motor is a key sensor for either. Over those is the
/// seat, on copper that brings power to the connectors on the motors.
fn minecart(kit: &Kit) -> Vehicle {
    let level = Orientation::IDENTITY;
    let mut b = on_rails(kit, c::RED);
    let mut put = |name: &str, colour, orient, x, y, z| {
        let p = piece(kit.reg, name, colour, orient, kit.v(x, y, z));
        b.push(p);
        p
    };
    let mut cables = Vec::new();
    for (z, by, toward) in [(10, 40, Dir::NegZ), (90, 60, Dir::PosZ)] {
        let motor = put("motor", c::DARK_GREY, facing(Dir::NegX), 0, 10, z);
        put("bearing", c::LIGHT_GREY, facing(Dir::PosX), 40, 10, z);
        put("wire_connector", c::DARK_GREY, level, 20, 30, z);
        let back = Dir::from_vec(-toward.vec()).expect("a way");
        // (Its two inputs, seen from either side, are the other way round.)
        for (x, name, k) in [(0, "key_w", 0), (20, "key_s", 1)] {
            let key = put(name, c::DARK_GREY, level, x, 10, by);
            cables.push(fiber(
                exit_of(kit.reg, &key, toward, 0),
                exit_of(kit.reg, &motor, back, k),
            ));
        }
    }
    for z in [30, 70] {
        put("battery_2x2", c::BLACK, level, 40, 10, z);
        put("brick_1x2", c::COPPER, level, 40, 22, z);
    }
    put("plate_4x6", c::COPPER, level, 10, 34, 30);
    let seat = put("seat_2x2", c::BLACK, level, 20, 38, 50);
    // (Twice as fast as built: some 3 m/s, which any bend bears.)
    let fast = MotorSetting {
        speed: 12,
        ..Default::default()
    };
    let motor = kit.reg.by_name("motor");
    for m in b.iter_mut().filter(|b| Some(b.kind.shape) == motor) {
        m.state = fast.state();
    }
    ("minecart", b, cables, seat)
}

/// A wagon to go behind it: the same without motors, so it rolls by itself.
fn wagon(kit: &Kit) -> Vehicle {
    let level = Orientation::IDENTITY;
    let mut b = on_rails(kit, c::BROWN);
    let mut put = |name: &str, colour, orient, x, y, z| {
        let p = piece(kit.reg, name, colour, orient, kit.v(x, y, z));
        b.push(p);
        p
    };
    for z in [10, 90] {
        put("bearing", c::LIGHT_GREY, facing(Dir::NegX), 0, 10, z);
        put("bearing", c::LIGHT_GREY, facing(Dir::PosX), 40, 10, z);
        put("brick_2x2", c::DARK_GREY, level, 20, 10, z);
        put("brick_2x2", c::DARK_GREY, level, 20, 22, z);
        put("plate_2x2", c::DARK_GREY, level, 20, 34, z);
    }
    let seat = put("seat_2x2", c::BLACK, level, 20, 10, 50);
    ("wagon", b, Vec::new(), seat)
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
                "l" => Key::L,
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
