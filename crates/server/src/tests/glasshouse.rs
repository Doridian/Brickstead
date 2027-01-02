//! What's built of glass, to look at and to measure what drawing it costs.

use brickstead_common::colour as c;
use brickstead_common::shape::Colour;
use brickstead_common::water::CELL;

use super::contraptions::flat;
use super::*;

/// How many panes stand one behind the other in the longest row.
const PANES: i64 = 60;

struct Site<'a> {
    server: &'a mut Server,
    reg: ShapeRegistry,
    at: I64Vec3,
}

impl Site<'_> {
    fn put(&mut self, name: &str, colour: Colour, along: bool, at: [i64; 3]) {
        let orient = if along {
            facing(Dir::NegX)
        } else {
            Orientation::IDENTITY
        };
        let b = piece(&self.reg, name, colour, orient, self.at + I64Vec3::from(at));
        let r = (self.server.world.place(&self.reg, b)).unwrap_or_else(|e| panic!("{b:?}: {e:?}"));
        self.server.touched(r.section);
    }

    /// A pane a stud thick, `wide` bricks of four studs across and `high` up.
    fn pane(&mut self, colour: Colour, [x, y, z]: [i64; 3], wide: i64, high: i64) {
        for (i, j) in (0..wide).flat_map(|i| (0..high).map(move |j| (i, j))) {
            self.put("brick_1x4", colour, true, [x + i * 40, y + j * 12, z]);
        }
    }

    /// A house of glass between posts, with a glass roof and flowers within.
    fn greenhouse(&mut self) {
        for z in [0, 110, 230] {
            self.pane(c::GLASS, [0, 0, z], 5, 8);
        }
        for (x, k) in [0, 190]
            .into_iter()
            .flat_map(|x| (0..5).map(move |k| (x, k)))
        {
            for j in 0..8 {
                let z = 10 + k * 40 + if k > 2 { 10 } else { 0 };
                if z + 40 <= 230 && !(z < 120 && z + 40 > 110) {
                    self.put("brick_1x4", c::GLASS, false, [x, j * 12, z]);
                }
            }
        }
        for (i, k) in (0..5).flat_map(|i| (0..3).map(move |k| (i, k))) {
            self.put("plate_4x8", c::GLASS, false, [i * 40, 96, k * 80]);
        }
        for (i, k) in (0..8).flat_map(|i| (0..4).map(move |k| (i, k))) {
            let colour = [c::RED, c::YELLOW, c::MEDIUM_BLUE, c::WHITE][(i + k) as usize % 4];
            let (x, z) = (20 + i * 20, 20 + k * 20);
            self.put("brick_1x1", c::GREEN, false, [x, 0, z]);
            self.put("round_brick_1x1", colour, false, [x, 12, z]);
        }
    }

    /// A tank of water with something in it to look at.
    fn aquarium(&mut self) {
        for z in [0, 110] {
            self.pane(c::GLASS, [0, 0, z], 5, 7);
        }
        for (x, j) in [0, 190]
            .into_iter()
            .flat_map(|x| (0..7).map(move |j| (x, j)))
        {
            for z in [10, 50] {
                self.put("brick_1x4", c::GLASS, false, [x, j * 12, z]);
            }
            self.put("brick_1x2", c::GLASS, false, [x, j * 12, 90]);
        }
        for i in 0..6 {
            let colour = [c::RED, c::YELLOW, c::LAMP][i as usize % 3];
            for j in 0..1 + i % 4 {
                self.put(
                    "brick_1x1",
                    colour,
                    false,
                    [20 + i * 30, j * 12, 30 + i % 3 * 20],
                );
            }
        }
        let (x0, z0) = (self.at.x / 10, self.at.z / 10);
        let y = self.at.y / 4 * CELL;
        for (x, z) in (1..19).flat_map(|x| (1..11).map(move |z| (x, z))) {
            let taken = (0..6).find(|i| x == 2 + i * 3 && z == 3 + i % 3 * 2);
            let low = y + taken.map_or(0, |i| (1 + i % 4) * 3 * CELL);
            let top = y + 17 * CELL;
            (self.server.world).set_water(x0 + x, z0 + z, low, top, &[(low, top, false)]);
        }
    }

    /// Panes one behind the other, a stud between them, before something red.
    fn row(&mut self, panes: i64, colours: &[Colour]) {
        for k in 0..panes {
            let colour = colours[k as usize % colours.len()];
            self.pane(colour, [0, 0, -k * 20], 3, 6);
        }
        self.pane(c::RED, [0, 0, -panes * 20], 3, 6);
    }

    /// A tower with floors, walls and a stair of glass.
    fn tower(&mut self) {
        for floor in 0..8 {
            let y = floor * 52;
            for z in [0, 110] {
                self.pane(c::BLUE_GLASS, [0, y, z], 3, 4);
            }
            for (x, j) in [0, 110]
                .into_iter()
                .flat_map(|x| (0..4).map(move |j| (x, j)))
            {
                self.put("brick_1x4", c::TEAL_GLASS, false, [x, y + j * 12, 10]);
                self.put("brick_1x4", c::TEAL_GLASS, false, [x, y + j * 12, 60]);
                self.put("round_brick_1x1", c::GLASS, false, [x, y + j * 12, 50]);
                self.put("round_brick_1x1", c::GLASS, false, [x, y + j * 12, 100]);
            }
            for (x, z) in [(0, 0), (60, 0), (0, 60), (60, 60)] {
                self.put("plate_6x6", c::GLASS, false, [x, y + 48, z]);
            }
        }
    }
}

/// Not a test: writes a world with a greenhouse, an aquarium, a tower and
/// rows of panes to `$BRICKSTEAD_SAVES/seed-2`, as `town_world` does. Prints
/// where to put the camera.
#[test]
#[ignore]
fn glass_world() {
    let root = std::path::PathBuf::from(std::env::var("BRICKSTEAD_SAVES").unwrap());
    let dir = root.join("seed-2");
    assert!(!dir.exists(), "{} is already there", dir.display());
    let saves = Box::new(RegionStore::new(FsBackend::new(&dir).unwrap()));
    let mut server = Server::new(2, Some(saves));
    let spawn = server.spawn().as_i64vec3();
    let corner = |v: i64| (v - 1500).div_euclid(60) * 60;
    let floor = I64Vec3::new(
        corner(spawn.x),
        (spawn.y + 400).div_euclid(4) * 4,
        corner(spawn.z),
    );
    flat(&mut server, floor, 3000);
    let mixed = [
        c::GLASS,
        c::BLUE_GLASS,
        c::TEAL_GLASS,
        c::ICE,
        c::CRYSTAL_CLEAR,
    ];
    type Build<'a> = &'a dyn Fn(&mut Site);
    let builds: [(&str, Build, [i64; 3]); 6] = [
        ("greenhouse", &|s| s.greenhouse(), [100, 60, 420]),
        ("aquarium", &|s| s.aquarium(), [100, 50, 260]),
        ("tower", &|s| s.tower(), [60, 200, 420]),
        ("row", &|s| s.row(PANES, &[c::GLASS]), [60, 40, 90]),
        ("mixed", &|s| s.row(PANES / 3, &mixed), [60, 40, 90]),
        ("few", &|s| s.row(6, &[c::BLUE_GLASS]), [60, 40, 120]),
    ];
    for (k, (name, build, eye)) in builds.into_iter().enumerate() {
        let at = floor + I64Vec3::new(300 + k as i64 * 420, 4, 1800);
        build(&mut Site {
            server: &mut server,
            reg: ShapeRegistry::builtin(),
            at,
        });
        let eye = at + I64Vec3::from(eye);
        eprintln!(
            "{name}: BRICKSTEAD_CAMERA=\"@{},{},{},0,-4\"",
            eye.x, eye.y, eye.z
        );
    }
    server.set_day(0.45);
    for _ in 0..120 {
        server.tick();
    }
    server.save();
    std::fs::write(dir.join("world.txt"), "name=Glass (seed 2)\nseed=2\n").unwrap();
}
