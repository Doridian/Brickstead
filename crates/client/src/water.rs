//! Ripples on the water: rings that spread from wherever something
//! disturbs it (wading, swimming, a splash, a brick going in or coming
//! out, a vehicle crossing). Client-side scenery only: the renderer draws
//! the newest few into the surface's waves. And wakes and splashes: a
//! patch of simulated waves round the camera (`waves.rs`), stirred as the
//! server says boats and falling things stir it, and by our own splashes.

use brickstead_common::lattice::UNITS_PER_STUD;
use brickstead_common::runoff::{self, Nearest};
use brickstead_common::water::Fluid;
use brickstead_worldgen::realms;
use glam::{DVec3, IVec3};

use crate::physics::{self, Aabb};
use crate::renderer::MAX_RIPPLES;
use crate::terrain::Terrain;

/// How long a ripple lasts, in seconds.
const LIFE: f64 = 4.0;

#[derive(Default)]
pub struct Ripples {
    /// Where (units), when it started (seconds) and how strong (0 to 1).
    list: Vec<(DVec3, f64, f32)>,
}

impl Ripples {
    pub fn add(&mut self, at: DVec3, now: f64, strength: f32) {
        self.list.push((at, now, strength.clamp(0.0, 1.0)));
        if self.list.len() > MAX_RIPPLES {
            self.list.remove(0);
        }
    }

    /// Add a ripple at `at` if there's water within `reach` units of it.
    pub fn disturb(&mut self, terrain: &Terrain, at: DVec3, reach: f64, now: f64, strength: f32) {
        let b = Aabb {
            min: at - DVec3::splat(reach),
            max: at + DVec3::splat(reach),
        };
        if physics::wet(terrain, b) {
            self.add(at, now, strength);
        }
    }

    /// The live ripples, newest first: where, age (seconds), strength.
    pub fn live(&mut self, now: f64) -> Vec<(DVec3, f32, f32)> {
        self.list.retain(|r| now - r.1 < LIFE);
        self.list
            .iter()
            .rev()
            .map(|&(at, born, strength)| (at, (now - born) as f32, strength))
            .collect()
    }
}

/// Which fluid the point `p` is in, if any.
pub fn under(terrain: &Terrain, p: DVec3) -> Option<Fluid> {
    physics::fluid(
        terrain,
        Aabb {
            min: p - DVec3::splat(0.5),
            max: p + DVec3::splat(0.5),
        },
    )
}

/// Where to draw from with the eye at `p`: not so near to a fluid's surface that
/// the picture's near plane (`NEAR` in camera.rs) pokes through it, or there'd be
/// dry land in the colours of the deep over a straight line. So an eye that goes
/// under hops through the surface, by the width of a finger.
pub fn clear_of_surface(terrain: &Terrain, p: DVec3) -> DVec3 {
    const CLEAR: f64 = 0.9;
    let round = DVec3::new(0.5, CLEAR, 0.5);
    let b = Aabb {
        min: p - round,
        max: p + round,
    };
    let Some((_, top)) = physics::fluid_in(terrain, b) else {
        return p;
    };
    // (A film over the ground is too shallow to be under.)
    let below = p.y < top && under(terrain, p.with_y(top - 2.0 * CLEAR)).is_some();
    match below {
        true => p.with_y(p.y.min(top - CLEAR)),
        false => p.with_y(p.y.max(top + CLEAR)),
    }
}

/// What to draw of the wave patch: its corner (world x and z) and its
/// cells, if they changed (`Patch::texels`).
pub type WaveDraw<'a> = ((f64, f64), Option<&'a [[f32; 4]]>);

/// The patch of wakes and splashes round the camera, run at the server's
/// tick rate.
pub struct Wakes {
    patch: Option<brickstead_worldgen::waves::Patch>,
    /// Seconds of waves not run yet.
    behind: f64,
    /// What to draw, per cell (`Patch::texels`), and whether it changed
    /// since it was last taken.
    texels: Vec<[f32; 4]>,
    changed: bool,
}

impl Default for Wakes {
    fn default() -> Self {
        Self {
            patch: None,
            behind: 0.0,
            texels: Vec::new(),
            changed: false,
        }
    }
}

/// Seconds a step of the waves (the server's tick).
const WAVE_STEP: f64 = 1.0 / brickstead_server::TICK_HZ as f64;

impl Wakes {
    /// Keep up with the camera at `at` in `terrain`, `dt` seconds on: take
    /// in `pushes` and run the waves on.
    pub fn update(
        &mut self,
        terrain: &Terrain,
        at: DVec3,
        dt: f64,
        pushes: &[brickstead_common::protocol::Push],
    ) {
        let patch = self
            .patch
            .get_or_insert_with(|| brickstead_worldgen::waves::Patch::new(at.x, at.y, at.z));
        patch.strength = brickstead_worldgen::waves::strength(
            brickstead_worldgen::swell::roughness(terrain.seed(), at.x, at.z),
        );
        for p in pushes {
            patch.push(p.x as i64, p.z as i64, p.height());
        }
        self.behind = (self.behind + dt).min(4.0 * WAVE_STEP);
        while self.behind >= WAVE_STEP {
            self.behind -= WAVE_STEP;
            patch.follow(terrain.world(), at.x, at.y, at.z);
            if !patch.still() {
                patch.step(WAVE_STEP);
                self.changed = true;
            }
        }
        if self.changed {
            patch.texels(&mut self.texels);
        }
    }

    /// A splash at `at`, `strength` 0 to 1.
    pub fn splash(&mut self, at: DVec3, strength: f32) {
        if let Some(p) = &mut self.patch {
            p.splash(at.x, at.z, 40.0, 6.0 * strength as f64);
        }
    }

    /// The patch's corner (world units, x and z), and what to draw if it
    /// changed since the last call.
    pub fn take(&mut self) -> Option<WaveDraw<'_>> {
        let p = self.patch.as_ref()?;
        let changed = std::mem::take(&mut self.changed);
        Some((p.corner(), changed.then_some(&self.texels[..])))
    }

    /// How far (units) wakes and splashes raise the water at (x, z).
    pub fn height(&self, x: f64, z: f64) -> f64 {
        self.patch.as_ref().map_or(0.0, |p| p.height(x, z))
    }

    /// Forget the patch (leaving the world).
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// Points along a side of the rivers' current grid round the camera.
pub const CURRENT_SIDE: usize = 128;
/// Units between its points.
pub const CURRENT_CELL: f64 = 40.0;
/// Points worked out a frame at most, so a new grid fills in over a few.
const CURRENT_BUDGET: usize = 4096;
/// Seconds in which all points are looked at again for the sea (it changes
/// as sections come in and as players dig and build), and how many are in a
/// frame at most.
const SHORE_ROUND: f64 = 0.25;
const SHORE_BUDGET: usize = 2048;
/// Points looked at a frame for water that has run somewhere (`runoff.rs`):
/// all of them in about a second. (Some 0.06 ms a frame where there's little,
/// as each looks in four columns, and 0.3 ms if all there is within sight is
/// running water; Ryzen 9950X3D.)
const RUNOFF_BUDGET: usize = 256;
/// How far (units a second) its current changes to be sent again.
const RUNOFF_SHIFT: f32 = 4.0;
/// How much of what's found there counts at once.
const RUNOFF_TAKES: f32 = 0.5;
/// How far (units) from the rock the lava sea counts as open.
pub const LAVA_OPEN: f32 = 400.0;

/// About how far each point of the grid is from the nearest `marked` one,
/// in points: swept over it down and back up.
fn distances(marked: &[bool]) -> Vec<f32> {
    const N: usize = CURRENT_SIDE;
    const DIAGONAL: f32 = std::f32::consts::SQRT_2;
    if !marked.contains(&true) {
        return vec![f32::MAX; N * N];
    }
    let mut far: Vec<f32> = marked
        .iter()
        .map(|&m| if m { 0.0 } else { f32::MAX })
        .collect();
    let steps = [
        (-1, 0, 1.0),
        (0, -1, 1.0),
        (-1, -1, DIAGONAL),
        (1, -1, DIAGONAL),
    ];
    for back in [false, true] {
        for k in 0..N * N {
            let k = if back { N * N - 1 - k } else { k };
            for (di, dj, step) in steps {
                let (di, dj) = if back { (-di, -dj) } else { (di, dj) };
                let (i, j) = ((k % N) as i64 + di, (k / N) as i64 + dj);
                if (0..N as i64).contains(&i) && (0..N as i64).contains(&j) {
                    far[k] = far[k].min(far[j as usize * N + i as usize] + step);
                }
            }
        }
    }
    far
}

/// How far (units, up to [`LAVA_OPEN`]) each point is from the nearest one of
/// `rock`, smoothed: the points are coarse next to a shore's bends.
fn off_rock(rock: &[bool]) -> Vec<f32> {
    const N: usize = CURRENT_SIDE;
    let mut off: Vec<f32> = distances(rock)
        .iter()
        .map(|d| (d * CURRENT_CELL as f32).min(LAVA_OPEN))
        .collect();
    for _ in 0..2 {
        // Along x, then along z.
        for step in [1, N] {
            let from = off.clone();
            for (k, o) in off.iter_mut().enumerate() {
                let i = if step == 1 { k % N } else { k / N };
                let before = if i > 0 { from[k - step] } else { from[k] };
                let after = if i + 1 < N { from[k + step] } else { from[k] };
                *o = 0.25 * before + 0.5 * from[k] + 0.25 * after;
            }
        }
    }
    off
}

/// How far a river drops from one of those points to the next to throw up
/// spray, in units.
const FALL: i64 = 24;

/// The rivers' current round the camera on a grid, for the shader to
/// interpolate: the current is smooth from point to point, where a
/// quad's own would change at its edges. Per point: the current (x and z,
/// units a second), foam where the level steps down a fall close by, and
/// how near a spring it is (`rivers::River::spring`). And after those,
/// per point, whether the sea is close by, for the swash up its beaches; how
/// icy it is; and in the depths, whether the lava sea is close by and how
/// far from the rock it is, for how it laps at it.
pub struct Currents {
    seed: u64,
    /// The grid's first point (in points from the world's origin).
    corner: (i64, i64),
    /// Per point: its river's level (`i64::MIN` for none, `None` not
    /// worked out yet), current and spring.
    points: Vec<Option<(i64, [f32; 2], f32)>>,
    /// Per point, whether the sea is there (its water's top at its
    /// level), as last looked; and the next point to look at.
    sea: Vec<bool>,
    /// Points in the snow, where the sea freezes over: the sea's surge
    /// dies down there, so open water doesn't stand over the ice beside it.
    /// Only worked out once each (`None`: not yet), as it takes a while.
    ice: Vec<Option<bool>>,
    /// Points where the lava sea is (only looked at in the depths, where the
    /// sea isn't), and where rock stands in it, or land in the sea; neither
    /// where nothing's loaded.
    lava: Vec<bool>,
    rock: Vec<bool>,
    deep: Option<i64>,
    sea_next: usize,
    texels: Vec<[f32; 4]>,
    changed: bool,
    /// Whether what's looked at a few points at a time has changed.
    stale: bool,
    /// The rivers' own currents, as texels, to go back to.
    rivers: Vec<[f32; 4]>,
    /// Per point off the rivers, how water runs that got there by itself, as
    /// last looked; the next point to look at; whether any has changed since
    /// it was last put in the texels, and whether those have since they were
    /// taken.
    runoff: Vec<Nearest>,
    runoff_next: usize,
    /// The feet of the falls it makes, and those of this round so far.
    poured: Vec<DVec3>,
    pouring: Vec<DVec3>,
    runoff_stale: bool,
    fresh: bool,
    /// The feet of falls: about where water lands from a step above.
    falls: Vec<DVec3>,
}

impl Default for Currents {
    fn default() -> Self {
        Self {
            seed: u64::MAX,
            corner: (0, 0),
            points: Vec::new(),
            sea: Vec::new(),
            ice: Vec::new(),
            lava: Vec::new(),
            rock: Vec::new(),
            deep: None,
            sea_next: 0,
            texels: Vec::new(),
            changed: false,
            stale: false,
            rivers: Vec::new(),
            runoff: Vec::new(),
            runoff_next: 0,
            poured: Vec::new(),
            pouring: Vec::new(),
            runoff_stale: false,
            fresh: false,
            falls: Vec::new(),
        }
    }
}

impl Currents {
    /// Where lava at `level` is and where rock, at the next `looks` points.
    fn look_at_lava(&mut self, world: &brickstead_common::world::World, level: i64, looks: usize) {
        use brickstead_common::lattice::{SECTION_SIZE, SectionPos};
        use brickstead_common::water::Q;
        let (size, stud) = (SECTION_SIZE as i64, UNITS_PER_STUD as i64);
        for _ in 0..looks {
            let k = self.sea_next;
            self.sea_next = (k + 1) % self.lava.len();
            let (i, j) = ((k % CURRENT_SIDE) as i64, (k / CURRENT_SIDE) as i64);
            let cell = CURRENT_CELL as i64;
            let x = (self.corner.0 + i) * cell + cell / 2;
            let z = (self.corner.1 + j) * cell + cell / 2;
            let section = SectionPos(IVec3::new(
                x.div_euclid(size) as i32,
                (level - 1).div_euclid(size) as i32,
                z.div_euclid(size) as i32,
            ));
            let loaded = world.section(section).is_some();
            let lava = world
                .fluid_spans(
                    x.div_euclid(stud),
                    z.div_euclid(stud),
                    (level - 1) * Q,
                    level * Q,
                )
                .iter()
                .any(|s| s.3 == Fluid::Lava);
            let rock = loaded && !lava;
            if lava != self.lava[k] || rock != self.rock[k] {
                self.lava[k] = lava;
                self.rock[k] = rock;
                self.stale = true;
            }
        }
    }

    /// Where the sea is and where land, at the next `looks` points.
    fn look_at_sea(&mut self, world: &brickstead_common::world::World, looks: usize) {
        use brickstead_common::lattice::{SECTION_SIZE, SectionPos};
        use brickstead_common::water::Q;
        use brickstead_worldgen::SEA_LEVEL;
        let stud = brickstead_common::lattice::UNITS_PER_STUD as f64;
        for _ in 0..looks {
            let k = self.sea_next;
            self.sea_next = (k + 1) % self.sea.len();
            let (i, j) = ((k % CURRENT_SIDE) as i64, (k / CURRENT_SIDE) as i64);
            let x = ((self.corner.0 + i) as f64 + 0.5) * CURRENT_CELL / stud;
            let z = ((self.corner.1 + j) as f64 + 0.5) * CURRENT_CELL / stud;
            let spans = world.water_spans(
                x.floor() as i64,
                z.floor() as i64,
                (SEA_LEVEL - 1) * Q,
                (SEA_LEVEL + 1) * Q,
            );
            let sea = spans.iter().any(|s| s.1 == SEA_LEVEL * Q && s.2);
            let size = SECTION_SIZE as f64 / stud;
            let section = SectionPos(IVec3::new(
                (x / size).floor() as i32,
                (SEA_LEVEL - 1).div_euclid(SECTION_SIZE as i64) as i32,
                (z / size).floor() as i32,
            ));
            let land = !sea && world.section(section).is_some();
            if self.ice[k].is_none() {
                let (ux, uz) = (x * stud, z * stud);
                let ice = brickstead_worldgen::biome::icebound(self.seed, ux, uz);
                self.ice[k] = Some(ice);
                self.stale |= ice;
            }
            if sea != self.sea[k] || land != self.rock[k] {
                self.rock[k] = land;
                self.sea[k] = sea;
                self.stale = true;
            }
        }
    }

    /// Keep up with the camera at `at` in a world of `seed`, its water
    /// as `world` has it, `dt` seconds on.
    pub fn update(
        &mut self,
        seed: u64,
        world: &brickstead_common::world::World,
        at: DVec3,
        dt: f64,
    ) {
        use brickstead_worldgen::rivers;
        const N: i64 = CURRENT_SIDE as i64;
        let want = (
            (at.x / CURRENT_CELL).floor() as i64 - N / 2,
            (at.z / CURRENT_CELL).floor() as i64 - N / 2,
        );
        if seed != self.seed {
            *self = Self {
                seed,
                corner: want,
                points: vec![None; CURRENT_SIDE * CURRENT_SIDE],
                sea: vec![false; CURRENT_SIDE * CURRENT_SIDE],
                ice: vec![None; CURRENT_SIDE * CURRENT_SIDE],
                lava: vec![false; CURRENT_SIDE * CURRENT_SIDE],
                rock: vec![false; CURRENT_SIDE * CURRENT_SIDE],
                runoff: vec![Nearest::None; CURRENT_SIDE * CURRENT_SIDE],
                ..Self::default()
            };
        }
        // Recentred once the camera is an eighth of the way to an edge,
        // keeping what overlaps.
        if (want.0 - self.corner.0).abs() > N / 8 || (want.1 - self.corner.1).abs() > N / 8 {
            let mut points = vec![None; CURRENT_SIDE * CURRENT_SIDE];
            let mut sea = vec![false; CURRENT_SIDE * CURRENT_SIDE];
            let mut ice = vec![None; CURRENT_SIDE * CURRENT_SIDE];
            let mut lava = vec![false; CURRENT_SIDE * CURRENT_SIDE];
            let mut rock = vec![false; CURRENT_SIDE * CURRENT_SIDE];
            let mut runoff = vec![Nearest::None; CURRENT_SIDE * CURRENT_SIDE];
            for j in 0..N {
                for i in 0..N {
                    let (oi, oj) = (i + want.0 - self.corner.0, j + want.1 - self.corner.1);
                    if (0..N).contains(&oi) && (0..N).contains(&oj) {
                        points[(j * N + i) as usize] = self.points[(oj * N + oi) as usize];
                        sea[(j * N + i) as usize] = self.sea[(oj * N + oi) as usize];
                        ice[(j * N + i) as usize] = self.ice[(oj * N + oi) as usize];
                        lava[(j * N + i) as usize] = self.lava[(oj * N + oi) as usize];
                        rock[(j * N + i) as usize] = self.rock[(oj * N + oi) as usize];
                        runoff[(j * N + i) as usize] = self.runoff[(oj * N + oi) as usize];
                    }
                }
            }
            self.points = points;
            self.sea = sea;
            self.ice = ice;
            self.lava = lava;
            self.rock = rock;
            self.runoff = runoff;
            self.corner = want;
            self.changed = true;
        }
        let mut budget = CURRENT_BUDGET;
        for k in 0..self.points.len() {
            if budget == 0 {
                break;
            }
            if self.points[k].is_some() {
                continue;
            }
            budget -= 1;
            let (i, j) = ((k % CURRENT_SIDE) as i64, (k / CURRENT_SIDE) as i64);
            let x = (self.corner.0 + i) as f64 * CURRENT_CELL + 0.5 * CURRENT_CELL;
            let z = (self.corner.1 + j) as f64 * CURRENT_CELL + 0.5 * CURRENT_CELL;
            self.points[k] = Some(match rivers::at(seed, x, z) {
                Some(r) if r.off < r.width + CURRENT_CELL => {
                    let v = r.dir * r.speed;
                    (r.level, [v.x as f32, v.y as f32], r.spring as f32)
                }
                _ => (i64::MIN, [0.0; 2], 0.0),
            });
            self.changed = true;
        }
        let deep = (realms::depth(at.y).1 > 0.0).then(|| realms::lava_level(at.y));
        if deep != self.deep {
            self.deep = deep;
            for seen in [&mut self.sea, &mut self.lava, &mut self.rock] {
                seen.fill(false);
            }
            self.ice.fill(None);
            self.changed = true;
        }
        // The sea, a few points at a time; or the lava's.
        let looks = (dt / SHORE_ROUND * self.sea.len() as f64).ceil() as usize;
        let looks = looks.min(SHORE_BUDGET);
        match deep {
            Some(level) => self.look_at_lava(world, level, looks),
            None => self.look_at_sea(world, looks),
        }
        // (Once round, as working out the rest again takes a while.)
        if self.sea_next < looks {
            self.changed |= self.stale;
        }
        let round = self.look_at_runoff(world, at.y);
        if !self.changed && round && self.runoff_stale {
            self.put_runoff();
        }
        if self.changed {
            self.stale = false;
            self.texels.clear();
            self.falls.clear();
            for j in 0..N {
                for i in 0..N {
                    let Some((level, v, spring)) = self.points[(j * N + i) as usize] else {
                        self.texels.push([0.0; 4]);
                        continue;
                    };
                    // Foam where a neighbour's level is another.
                    let mut foam = 0.0;
                    if level != i64::MIN {
                        for (di, dj) in [
                            (-1, 0),
                            (1, 0),
                            (0, -1),
                            (0, 1),
                            (-1, -1),
                            (1, 1),
                            (-1, 1),
                            (1, -1),
                        ] {
                            let (ni, nj) = (i + di, j + dj);
                            if (0..N).contains(&ni)
                                && (0..N).contains(&nj)
                                && let Some((l, ..)) = self.points[(nj * N + ni) as usize]
                                && l != i64::MIN
                                && l != level
                            {
                                // More the steeper it is: a river running
                                // down a gentle slope a plate at a time
                                // has little.
                                let drop = (l - level).abs() as f32;
                                foam = ((drop - 8.0) / 32.0).clamp(foam, 1.0);
                                // Below a step: its foot is about halfway.
                                if l - level >= FALL && (di == 0 || dj == 0) {
                                    self.falls.push(DVec3::new(
                                        (self.corner.0 as f64 + i as f64 + 0.5 + 0.5 * di as f64)
                                            * CURRENT_CELL,
                                        level as f64,
                                        (self.corner.1 as f64 + j as f64 + 0.5 + 0.5 * dj as f64)
                                            * CURRENT_CELL,
                                    ));
                                }
                            }
                        }
                    }
                    self.texels.push([v[0], v[1], foam, spring]);
                }
            }
            // The shore: by the sea if it's within a point; and where the
            // sea freezes.
            let to_ice = distances(
                &self
                    .ice
                    .iter()
                    .map(|&i| i == Some(true))
                    .collect::<Vec<_>>(),
            );
            let off_rock = off_rock(&self.rock);
            for j in 0..N {
                for i in 0..N {
                    let near = |there: &[bool]| {
                        (-1..=1).any(|dj| {
                            (-1..=1).any(|di| {
                                let (ni, nj) = (i + di, j + dj);
                                (0..N).contains(&ni)
                                    && (0..N).contains(&nj)
                                    && there[(nj * N + ni) as usize]
                            })
                        })
                    };
                    let (sea, lava) = (near(&self.sea), near(&self.lava));
                    // Quite calm up to a point past the ice, so open water
                    // meets it flush, then eased over a few more, so its
                    // surface bends gently (a steep bend parts quads that
                    // meet mid-edge).
                    let t = ((to_ice[(j * N + i) as usize] - 1.5) / 4.5).clamp(0.0, 1.0);
                    let ice = 1.0 - t * t * (3.0 - 2.0 * t);
                    let off = off_rock[(j * N + i) as usize];
                    // Up here how far the sea is from the land goes with the
                    // ice, in twos.
                    let (ice, off) = if deep.is_some() {
                        (ice, off)
                    } else {
                        (ice + 2.0 * off.round(), LAVA_OPEN)
                    };
                    self.texels
                        .push([sea as u8 as f32, ice, lava as u8 as f32, off]);
                }
            }
            self.rivers = self.texels[..self.points.len()].to_vec();
            self.put_runoff();
        }
    }

    /// How water runs that isn't a river's, at the next few points, seen from
    /// height `y`. Whether that was the last of them.
    fn look_at_runoff(&mut self, world: &brickstead_common::world::World, y: f64) -> bool {
        for _ in 0..RUNOFF_BUDGET {
            let k = self.runoff_next;
            let (i, j) = ((k % CURRENT_SIDE) as i64, (k / CURRENT_SIDE) as i64);
            let at = DVec3::new(
                ((self.corner.0 + i) as f64 + 0.5) * CURRENT_CELL,
                y,
                ((self.corner.1 + j) as f64 + 0.5) * CURRENT_CELL,
            );
            // (Streams and most falls are at least two studs wide, and the
            // points four apart.)
            let round = [(0, 0), (-2, 0), (0, -2), (-2, -2)];
            let river = !matches!(self.points[k], Some((i64::MIN, ..)) | None);
            let mut now = runoff::nearest(world, at);
            if now == Nearest::None || now == Nearest::Lands && !river {
                let beside = round[1..].iter().map(|&(dx, dz)| {
                    let by = DVec3::new(dx as f64, 0.0, dz as f64) * UNITS_PER_STUD as f64;
                    runoff::nearest(world, at + by)
                });
                now = (beside.into_iter())
                    .find(|n| matches!(n, Nearest::Loose(_)))
                    .unwrap_or(now);
            }
            // (Water that runs fast is never quite the same: the mean of it is
            // the way one sees it go.)
            if let (Nearest::Loose(new), Nearest::Loose(old)) = (&mut now, self.runoff[k]) {
                *new = std::array::from_fn(|a| old[a] + (new[a] - old[a]) * RUNOFF_TAKES);
            }
            let (x, z) = runoff::column(at);
            let foot =
                (round.into_iter()).find_map(|(dx, dz)| runoff::falls(world, (x + dx, z + dz), at));
            self.pouring.extend(foot);
            let shifted = match (now, self.runoff[k]) {
                (Nearest::Loose(a), Nearest::Loose(b)) => {
                    (a[0] - b[0]).abs().max((a[1] - b[1]).abs()) > RUNOFF_SHIFT
                        || (a[2] - b[2]).abs() > 0.1
                }
                (a, b) => a != b,
            };
            if shifted {
                self.runoff[k] = now;
                self.runoff_stale = true;
            }
            self.runoff_next = (k + 1) % self.runoff.len();
            if self.runoff_next == 0 {
                self.poured = std::mem::take(&mut self.pouring);
                return true;
            }
        }
        false
    }

    /// Put it in the texels of the points where it's what one sees: where no
    /// river is by, and in a cave under one. Beside it, where there's none,
    /// it's as it is there: a stream is often narrower than the points are
    /// apart, and would stand still between them.
    fn put_runoff(&mut self) {
        const N: i64 = CURRENT_SIDE as i64;
        for k in 0..self.runoff.len() {
            let river = !matches!(self.points[k], Some((i64::MIN, ..)) | None);
            let run = match self.runoff[k] {
                Nearest::Loose(run) => Some(run),
                Nearest::Lands if river => None,
                _ => {
                    let (i, j) = (k as i64 % N, k as i64 / N);
                    let (mut sum, mut of, mut lands) = ([0.0; 3], 0.0, false);
                    for (di, dj) in (-1..=1).flat_map(|dj| (-1..=1).map(move |di| (di, dj))) {
                        let (ni, nj) = (i + di, j + dj);
                        if !(0..N).contains(&ni) || !(0..N).contains(&nj) {
                            continue;
                        }
                        match self.runoff[(nj * N + ni) as usize] {
                            Nearest::Lands => lands = true,
                            Nearest::Loose(r) => {
                                sum = std::array::from_fn(|a| sum[a] + r[a]);
                                of += 1.0;
                            }
                            Nearest::None => {}
                        }
                    }
                    // (By a river's bank it's the river's.)
                    (of > 0.0 && !(river && lands)).then(|| sum.map(|v: f32| v / of))
                }
            };
            self.texels[k] = run.map_or(self.rivers[k], |r| [r[0], r[1], r[2], 0.0]);
        }
        self.runoff_stale = false;
        self.fresh = true;
    }

    /// The feet of falls on the grid: the rivers', and those of water that
    /// has run somewhere.
    pub fn falls(&self) -> Vec<DVec3> {
        [&self.falls[..], &self.poured].concat()
    }

    /// The grid's first point (world x and z), and its texels if they
    /// changed since the last call (the current's, then the shore's);
    /// none outside a world.
    pub fn take(&mut self) -> Option<WaveDraw<'_>> {
        if self.seed == u64::MAX {
            return None;
        }
        let changed = std::mem::take(&mut self.changed) | std::mem::take(&mut self.fresh);
        Some((
            (
                self.corner.0 as f64 * CURRENT_CELL,
                self.corner.1 as f64 * CURRENT_CELL,
            ),
            changed.then_some(&self.texels[..]),
        ))
    }

    /// Forget the grid (leaving the world).
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lava_knows_how_far_it_is_from_rock() {
        const N: usize = CURRENT_SIDE;
        // Nothing but lava: open everywhere.
        let mut rock = vec![false; N * N];
        assert!(off_rock(&rock).iter().all(|&d| d == LAVA_OPEN));
        // A shore along x = 20: nearest there, further the further out.
        for (k, r) in rock.iter_mut().enumerate() {
            *r = k % N <= 20;
        }
        let off = off_rock(&rock);
        let row = &off[N * 50..N * 51];
        assert!(row[10] == 0.0 && row[20] < CURRENT_CELL as f32 / 2.0);
        assert!(row[20..31].windows(2).all(|w| w[0] < w[1]), "{row:?}");
        assert_eq!(row[60], LAVA_OPEN);
    }

    #[test]
    fn ripples_age_and_keep_the_newest() {
        let mut r = Ripples::default();
        for i in 0..MAX_RIPPLES + 4 {
            r.add(DVec3::X * i as f64, 0.0, 1.0);
        }
        let live = r.live(1.0);
        assert_eq!(live.len(), MAX_RIPPLES);
        assert_eq!(live[0].0.x, (MAX_RIPPLES + 3) as f64, "newest first");
        assert_eq!(live[0].1, 1.0);
        assert!(r.live(LIFE + 1.0).is_empty());
    }

    /// Open water is quite calm where it meets ice, so it lies flush.
    #[test]
    fn distances_go_out_from_what_is_marked() {
        const N: usize = CURRENT_SIDE;
        let marked: Vec<bool> = (0..N * N).map(|k| k % N < 10).collect();
        let far = distances(&marked);
        assert_eq!(far[5 * N + 9], 0.0);
        assert_eq!(far[5 * N + 10], 1.0);
        assert_eq!(far[5 * N + 14], 5.0);
        assert!(distances(&vec![false; N * N]).iter().all(|&d| d > 1e9));
    }

    /// A stream let loose in a cave runs its own way, whatever the river
    /// does that passes over it; seen from up there, the river does.
    #[test]
    fn a_stream_under_a_river_runs_its_own_way() {
        use brickstead_common::water::Q;
        const SEED: u64 = 1;
        let river = |(x, z): (f64, f64)| {
            brickstead_worldgen::rivers::at(SEED, x, z).filter(|r| r.wet() && r.speed > 20.0)
        };
        let (x, z) = (0..100 * 100)
            .map(|i| {
                (
                    (i % 100) as f64 * 200.0 - 1e4,
                    (i / 100) as f64 * 200.0 - 1e4,
                )
            })
            .find(|&at| river(at).is_some())
            .expect("a river");
        // Far down under it, running against it along x.
        let way = -river((x, z)).unwrap().dir.x.signum() as i64;
        let (level, deep) = (
            river((x, z)).unwrap().level,
            river((x, z)).unwrap().level - 3000,
        );
        let (cx, cz) = ((x / 10.0) as i64, (z / 10.0) as i64);
        let mut world = brickstead_common::world::World::new();
        for dx in -30..=30 {
            for dz in -30..=30 {
                let top = deep - dx * way;
                let spans = [((top - 6) * Q, top * Q, false)];
                world.set_water(cx + dx, cz + dz, (deep - 200) * Q, (deep + 200) * Q, &spans);
            }
        }
        let current = |y: i64| {
            let at = DVec3::new(x, y as f64, z);
            let mut c = Currents::default();
            while c.points.is_empty() || c.points.iter().any(|p| p.is_none()) {
                c.update(SEED, &world, at, 0.02);
            }
            for _ in 0..2 * c.runoff.len() / RUNOFF_BUDGET + 2 {
                c.update(SEED, &world, at, 0.02);
            }
            let to = |v: f64, corner: i64| (v / CURRENT_CELL).floor() as i64 - corner;
            let k = to(z, c.corner.1) * CURRENT_SIDE as i64 + to(x, c.corner.0);
            c.texels[k as usize]
        };
        assert!(current(deep)[0] * way as f32 > 30.0, "{:?}", current(deep));
        assert!(
            current(level)[0] * (way as f32) < 0.0,
            "{:?}",
            current(level)
        );
    }

    #[test]
    fn currents_fill_in_and_run_with_rivers() {
        let mut c = Currents::default();
        let world = brickstead_common::world::World::default();
        let seed = 1;
        // By a running river.
        let (x, z) = (0..100 * 100)
            .map(|i| {
                (
                    (i % 100) as f64 * 200.0 - 10000.0,
                    (i / 100) as f64 * 200.0 - 10000.0,
                )
            })
            .find(|&(x, z)| {
                brickstead_worldgen::rivers::at(seed, x, z)
                    .is_some_and(|r| r.wet() && r.speed > 20.0)
            })
            .expect("a river");
        let at = DVec3::new(x, 0.0, z);
        let t = std::time::Instant::now();
        while c.points.iter().any(|p| p.is_none()) || c.points.is_empty() {
            c.update(seed, &world, at, 0.02);
        }
        eprintln!("grid in {:?}", t.elapsed());
        let ((x, z), texels) = c.take().unwrap();
        let texels = texels.unwrap().to_vec();
        assert_eq!(texels.len(), 2 * CURRENT_SIDE * CURRENT_SIDE);
        assert!(x <= at.x && z <= at.z);
        let running = texels.iter().filter(|t| t[0] != 0.0 || t[1] != 0.0).count();
        assert!(running > 50, "some river: {running}");
        assert!(c.take().unwrap().1.is_none(), "unchanged");
        // Moved far: recentred, the rest worked out again.
        c.update(seed, &world, at + DVec3::new(3000.0, 0.0, 0.0), 0.02);
        assert!(c.take().unwrap().1.is_some());
    }
}
