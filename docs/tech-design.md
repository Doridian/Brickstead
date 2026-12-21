# SuperBrick technical design

Status: v2, 2026-12-19. Decisions taken are recorded in §12. Items marked **(later)** are deliberately deferred.

## 1. Summary

| Area | Decision |
|---|---|
| Scale | Minifig scale: 1 stud ≈ 0.35 m (adjustable later; all data is in lattice units) |
| Grid | Cubic lattice, 1 unit = 1/10 stud = 1/4 plate. All 24 orientations and half-stud offsets land on it. |
| World | **Everything is bricks**, terrain included. Liquids **(later)** get their own layer. |
| Chunks | **Sections** of 640³ units (64 studs × 160 plates × 64 studs ≈ 22 m cube), addressed by `IVec3`, no height limit |
| Support | Worldgen terrain bricks are anchors. Every other brick must connect to an anchor through the connection graph; a component that can't becomes a **construct** (rigid body). Vehicles are constructs. |
| Authority | Dedicated authoritative server. Singleplayer runs the same server in-process (a thread natively, a Web Worker in the browser). |
| Transport | WebTransport (QUIC) only, for native and browser clients. No WebSocket fallback. |
| Saving | Minecraft style: every generated section is saved. Region files of 8³ sections, copy-on-write slots, zstd, written incrementally off-thread. |
| Worldgen | Deterministic and versioned. Clients regenerate pristine sections themselves when their generator version matches, to save bandwidth. |
| Rendering | Per-section meshes with face culling between bricks and coplanar merging. Studs in a separate instanced pass. |
| LOD | Voxy-style mip pyramid of voxelized sections, rendered GPU-driven |

## 2. Scale and lattice

Lego proportions are stud : plate : brick = 5 : 2 : 6. The lattice unit is **1/10 stud** (= 1/4 plate):

- stud = 10 units, plate = 4, brick = 12. The lattice is cubic, so sideways building (SNOT) and all 24 orientations stay on-grid.
- Jumper-plate half-stud offsets (5 units) are representable.
- Rotations other than 90° (hinges, turntables, spinning axles) are not stored in the grid. They are joints between constructs (§6).

At minifig scale 1 unit ≈ 3.5 cm. That is far too fine for voxels, which is why the world is stored as **brick instances**, not cells.

## 3. Bricks

### 3.1 Shapes

Brick shapes are data files, not code. Each shape defines:

- **render geometry:** for box-like bricks, a list of face rectangles with cull tags, so faces can be culled and merged; arbitrary meshes for slopes, rounds and so on;
- **collision:** a few boxes, plus convex hulls for non-box parts;
- **connection points:** studs, anti-studs, pin holes, axle holes, bar clips, each with position, direction and type;
- **occupancy:** the unit-space boxes it fills, used for overlap tests.

Shapes are capped at 320 units in their largest dimension (32 studs), so a brick reaches at most one section past its origin's section.

**Special pieces** (`pieces.rs`) are built in code from rings of points lofted into faces: round bricks and plates, cones, domes, a dish, flat tiles, a flower, a palm leaf, a plant, seaweed, a coral fan, crystals, a coin, a gold bar, a fence, a lamp post, a fern (arched fronds on a 2 × 2 plate) and a vine (a swaying ribbon of leaves hanging four bricks from a clip with a stud on top). Each keeps a box-shaped `solid` core that carries its studs and hides neighbours, and a bounding `boxes` for occupancy; the rest is free faces. Worldgen places them, and they're picked up with the middle button.

### 3.2 Instances

Each section stores its bricks as a struct-of-arrays:

| Field | Size | Notes |
|---|---|---|
| `kind` | u16 | Index into the section palette of (shape, colour/material) |
| `pos` | u32 | Section-local origin (bounding-box minimum corner), 3 × 10 bits (0..640) |
| `orient` | u8 | One of 24 orientations |
| `flags` | u8 | `natural`, `has_state` |
| state | sparse map | Only for bricks with state (tech, containers): `slot → State` |

- That is 8 bytes per brick in memory, before indices.
- A brick belongs to the section containing its origin.
- **Identity:** `(section, slot)` is an in-process handle only, since slots are reused and not preserved by encoding. The stable name for a brick is its **`BrickKey` = (shape, world position, orientation)**. It is unique, because two bricks matching on all three would overlap completely. Network edits and anything else that crosses a process boundary refer to bricks by key. Every section also has a monotonically increasing `version`, used to order edits (§7.3).

### 3.3 Derived per-section indices

These are rebuilt on load and never saved:

- **Spatial grid:** a uniform grid of slot lists with 80-unit buckets, covering the section plus the 320-unit overhang its bricks can reach. It holds only the section's own bricks, so sections never reference each other. A world query visits the at most 2 × 2 × 2 sections whose bricks could reach the query box. Used for overlap tests, raycasts and neighbour lookup. A multi-bucket brick is reported only from the bucket holding its overlap's minimum corner, so results need no dedupe.
- **Connection graph:** the edges between engaged connection points, including edges that cross section borders. A stud covered by a connection is also "hidden" for rendering (§5).
- **Boundary masks:** for each of the 6 faces, a coverage bitmap at stud × plate resolution saying which parts of the section boundary are fully covered. Neighbours can then cull faces against a section without expanding it (§9.2).

### 3.4 Brick density

A section is about 11,000 m³. Solid ground of 2×4 bricks alone is 27k bricks per section.

Measured with worldgen v0 (`examples/worldgen_stats`, 12×12 section columns):

| Section | Bricks avg / max | Blob avg / max | Generate | Encode + zstd |
|---|---|---|---|---|
| Surface | 6.5k / 11.2k | 2.9 KB / 5.5 KB | 2.4 ms | 0.2 ms |
| Buried (4×8 fill) | 6.9k / 8.5k | 0.2 KB / 0.9 KB | 1.5 ms | 0.15 ms |

At 8 bytes per brick, that is about 55 KB per section in memory before indices. That is roughly 5–8× Minecraft's memory per unit volume, which is fine on desktop. For the browser, it is the reason for the residency tiers in §9.2 and the reason to build with wasm `memory64` (shipped in Chrome and Firefox) once it's stable in Rust tooling.

## 4. Sections and vertical infinity

- The section key is `IVec3` (i32 per axis). World positions are `i64` units. Rendering and physics work relative to the camera or body, in f32, so precision doesn't degrade far from the origin.
- There is no world top or bottom, which has three consequences:
  - **Light:** sunlight can't propagate down from a world ceiling. Instead each section knows which columns of cells it roofs over, and a section is lit from those of the sections above it (§5.1), plus shadow maps for the sun nearby.
  - **Worldgen bounds:** worldgen must generate any section independently, and exposes per-column bounds (min/max solid height, structure bounding boxes). Fully-air sections are therefore never generated or stored, and buried sections can stay dormant (§9.2).
  - **Interest volumes** are 3D ellipsoids that are flatter vertically, not columns.

## 5. Meshing

Meshing turns a section's bricks into renderable geometry. It runs on worker threads and is triggered by edits, rate-limited per section.

1. **Face culling.** For each brick face with a cull tag, look up neighbouring bricks through the spatial grid and rasterize their touching faces onto the face rectangle at unit resolution. A fully covered face is dropped. Faces are small (a 2×4 side is 40×12 units), so this is cheap.
2. **Stud culling** comes free from the connection graph: an engaged stud is invisible. The remaining studs go into a per-section **stud list** (4 bytes each) drawn as one instanced pass.
3. **Coplanar merging.** Visible box faces are grouped by (plane, material) and greedily merged into larger rectangles in 2D. This is the Minecraft greedy-meshing trick, but on brick faces instead of cell faces.
4. **Non-box shapes** (slopes, rounds, Technic parts) contribute their meshes as-is. They are culled only by whole-face cull tags.

**Brick seams.** Merging erases the edges between bricks, which a realistic Lego look needs. Merged quads therefore keep a per-quad seam pattern: the split positions along each axis, packed into a small side buffer. The fragment shader then draws bevel and gap shading at those lines. Within about one section of the camera, real bevelled geometry can be used instead.

The output is quads in a storage buffer (vertex pulling, no vertex buffers), plus a richer vertex format for arbitrary meshes and the stud list.

### 5.1 Light

The mesh job also lights its section (`light.rs`), so caves, mines and closed rooms are dark unless something lights them.

- **Cells.** Light lives in cells of 20 units (2 studs), 32 to a section side. A cell is opaque when the solid boxes of the bricks in it cover it seen along some axis, at stud × plate resolution, so a wall one stud thick or a floor of plates stops light while a fence or lamp post doesn't. Light also can't cross a cell face that the solids in the cell fill completely (a lamp standing on a floor plate in the same cell doesn't light what's under the floor). Glass is clear, and water dims light by an extra step per cell.
- **Channels.** Three levels run 0 to 15. Sky light falls straight down without fading from every cell column nothing covers, then spreads one step less per cell. Lamp and crystal light start at 15 in the brick's cells and spread the same way. Each channel is a flood fill in buckets from bright to dim.
- **Roofs.** Light reaches at most 15 cells, so the job only needs the section's 3 × 3 × 3 neighbourhood, which meshing already has. What's above that arrives as roofs: for each section, the cell columns it covers, worked out with the section's generation and kept on the main thread. A section is meshed once everything above its neighbourhood is known. When an edit changes a section's roof, the sections below are lit again, down to where something else covers the change anyway.
- **Drawing.** The result is a 34³ RGBA8 texture per section (its cells plus a one-cell border, so filtering is seamless across sections). Opaque cells take one less than their brightest neighbour, so filtering towards them darkens corners a little rather than to black. Surfaces sample it half a cell out along their normal. Sky light scales the sky's ambient light (squared), and the sun needs nearly full sky light as well as the shadow map. Lamps and flames (warm, lamps only with power, §5.2) and crystals (lavender) add their glow, squared, and a quarter as much out in full daylight (as to an eye used to the day). A faint 2.5% everywhere keeps the darkest cave readable, and water in a cave doesn't mirror the sky. Draws without light of their own (far terrain, constructs, the hotbar) see full daylight. Lighting costs about 8 ms per section on a worker, about the same as meshing it.

### 5.2 Electricity

Lamps need power (`common/src/power.rs`, `server/src/grid.rs`, `client/src/power.rs`).

- **Pieces.** A 2 × 2 solar panel (a framed tile with four cells) makes 5 W in full sun overhead. A 1 × 1 battery holds 1 watt-day (a lamp lit for a whole day) and a 2 × 2 holds 4. Anything in the copper colour carries power, whatever its shape. A brick in the lamp colour draws 1 W. Panels, batteries and lamps carry power too. These are on the third hotbar page with lamp posts and a few wiring shapes. A flame colour glows and lights like a lamp but needs no power, for torches and lanterns.
- **Networks.** Pieces with a role join one network where they touch: a face of one's stud × plate cells meets a face of the other's. Diagonal neighbours don't count.
- **No state.** A network's behaviour is worked out from its makeup alone. Its day is simulated in 96 steps, twice over, starting with full batteries. Each step, the panels' output (5 W each, times the sun's strength and how high it stands) runs the lamps and charges the batteries. When it falls short, the batteries make up the rest. When they're empty, the lamps go dark and every bit of sun goes to charging. The second day gives the schedule: whether the lamps are lit in each step. So a network with too little panel or battery goes dark at the same time every night. One panel and one small battery keep one lamp lit all night; two lamps on them go dark before dawn. Panels work wherever they are, even indoors or underground, for now.
- **The server decides.** The server runs every network and tells the players what's lit, so everyone sees the same and clients never look past the sections they have. It keeps the parts of each section it has looked at: every section it streams or loads, and any section that a network with a lamp or logic, or a signal network, comes within a cell (plus the largest piece's reach) of. Looking at a section doesn't load it: if loaded it's read from the world, if changed from the saves, and otherwise it's `WorldGen::built`, what structures, towns and roads build there without terrain, water or caves (only built pieces can have a role). 96 are looked at each tick. An edit reads its section again at once. Parts whose cells touch at a face, whatever their roles, form a group: every power network, signal network and link between them lies inside one, so each group is worked out on its own. When a section's parts change, only the groups its old parts were in and those its new parts touch are broken up and worked out again, once per tick for all changes, so a change to one circuit doesn't redo the others, however many there are. Networks so grow out until nothing in them is near a section not yet looked at. Only networks with a lamp or logic grow, so a row of separate street lights doesn't pull in the world. Up to 200 000 sections are kept. Each tick (and so each step of the day), the server works out the lit lamps and sends what changed to every player (`ServerMsg::Lit`, all of it with `reset` on joining).
- **Client.** The client only draws: it keeps the lit lamps and pipes the server names. A mesh job's snapshot has unlit lamps recoloured to `lamp_off`, a dull yellow that doesn't glow, so meshing and lighting don't know about power at all. Lamps that go on or off relight the sections their light reaches.
- **Own colours.** Electrical and logic parts have colours of their own (`Paint`: one per solid box, and one for the studs), whatever colour is selected, so they look the part: dark blue panels in light grey frames, black batteries with metal terminals, gates in a colour per kind (NOT red, AND blue, OR lime, XOR orange) marked in white, switches with a red knob when off and a lime one when on, daylight sensors with a yellow window. A brick of a painted shape is always stored in its first colour (`WireBrick::brick` sees to it). Lamps and copper stay colours, since the colour is what gives them their role.
- **Built with power.** Street lamps in cities and along freeways are solar street lights: a post, a battery, the lamp and a panel on top. The science station's beacon has the same top, and its panel rows are real panels. A lighthouse's lamp stands on a 2 × 2 battery under a copper cap carrying two panels and two red cones. Castle torches, mine lanterns and the vault's lights are flames.

### 5.3 Logic

Signals run on top of power (`common/src/power.rs`, `server/src/grid.rs`).

- **Light pipes** (`light_pipe_1x2`, `_1x4`, `_1x8`, `light_pipe_up`) carry on/off signals. Pipes that touch join into a signal network the way copper joins into a power network, but the two never mix: pipes carry no power and copper carries no signal. A signal network is on while anything drives it. Pipes are drawn in `fiber_on`, which glows without lighting anything around it, or in a dark `fiber_off`, whatever colour they were built in. Like unlit lamps, they're recoloured in the mesh job's snapshot.
- **Logic pieces.** Each needs power: it joins power networks like any other part and draws 0.1 W. Without power it drives nothing.
  - **Switches** (`switch_off`/`switch_on`, a lever back or forward) drive the pipes beside them while on. E flips the switch at the crosshair: `ClientMsg::Toggle` makes the server swap it for its other shape in place. Both shapes have the same bounds and studs, so the swap frees and blocks nothing.
  - **Daylight sensors** drive the pipes beside them while the sun is up.
  - **Gates** (`gate_not`, `gate_and`, `gate_or`, `gate_xor`) are 2 × 2 plates marked with an arrow towards their output side, plus one pip (NOT), a bar (AND), two pips (OR) or three (XOR). AND, OR and XOR read the pipes at their left and right sides; NOT reads its back.
- **Lamps** beside a light pipe light only while it's on (and they have power), so switches and sensors can work lights.
- **Timing.** Every gate takes a gate delay (0.1 s, three server ticks) to answer, so loops oscillate or latch instead of hanging. The server runs the logic with the power (§5.2) and sends lit and dark pipes in `ServerMsg::Lit`, so every player sees the same state, latches included. When the pieces change, signals carry over to the networks their pipes are now in. The lit pipes are saved with the world (`signals.bin`) and carry over the same way after a restart, so latches keep their state; a remembered pipe the server hasn't looked at again keeps its signal until it does.
- **Range.** Signal networks reach as far as they go, loaded or not, as power networks do (§5.2), and so do power networks feeding logic. Dev aid: `SUPERBRICK_DAY` fixes the time on the singleplayer server too, so sensors and solar power follow it.
- **Testing.** The fourth hotbar page has the logic pieces. A dev test (`logic_demo` in the server's tests) builds a demo circuit into a save.

### 5.4 Cables

Wires and fibres strung between two points (`common/src/cable.rs`, `client/src/cables.rs`, `shaders/cable.wgsl`).

- **Connectors.** A wire runs between two `wire_connector`s: 2 × 2s two plates high, dark grey with metal contacts round their back studs, carrying power like copper. It leaves each from the middle of its front. A fibre runs between two `fiber_holder`s: blue 1 × 1 bricks with a square hole through them, carrying signals like light pipes. Its tips go into their holes. Connectors join what they touch, as any part does.
- **Stringing.** Hold a spool (`wire_spool`, `fiber_spool`; never built) and right-click a connector of its kind, then another, at most 64 studs away. Between the two clicks a ghost shows the cable from the first to the crosshair. A left click on a cable in front of anything else takes it down, and removing a connector takes down the cables plugged into it, each as an edit of its own before the brick's. The fifth hotbar page has the connectors and spools.
- **Data.** A cable is its two exit points and the ways they face, its kind and colour (`Cable`). It's kept by the section its first end is in, in the section blob's state list, so it streams, saves and edits with its section (`EditOp::Cable`, `EditOp::Uncable`, predicted like brick edits). The server checks both ends are exits of connectors of the cable's kind and that it isn't strung already.
- **Networks.** A cable is a part that fills no cells but joins the parts filling the cells just inside its ends: wires join power networks, fibres signal networks. The server's groups (§5.2) count it as touching both, so changes stay as local as with bricks. A lit fibre is keyed by its first end, like a pipe by its brick.
- **Lying on things.** A cable never goes through anything solid. Along its curve, whatever stands between a point and the line between its ends holds it up: the point rests on the highest such solid, a stud's height above it (`Cable::path`, using `column_top`). Points near anything they rest on are then eased towards their neighbours, never below what holds them, so a cable on the ground lies along it and bends smoothly over steps. A cable can't be pulled up above the line between its ends, so if something would push it there (a wall in the way, higher than its ends), it can't be strung: the client says so and the server refuses it. The client, the server's check, aiming and the ghost all use this one path. An edit near a cable remeshes the sections nearby that keep cables, so a cable drapes over a brick put under it later.
- **Drawing.** A cable is a cubic Bézier that leaves each connector straight out along its exit, then hangs: a wire sags 14% of its span plus a little, a fibre 1%, so it looks pulled taut. It's meshed into its section's mesh as a tube of 8 sides in float section-local coordinates, pulled from a storage buffer by `cable.wgsl`, and lit from the section's light texture with a little sheen. Wires get a tapering boot at each connector, fibres a metal collar at each hole's mouth. A lit fibre glows. Sections draw their cables without culling by their bounds, since cables hang outside them. This makes five storage buffers in the vertex stage, so the device asks for up to eight (every WebGPU adapter has them).

## 6. Support, constructs and vehicles

- Bricks form a **connection graph**. Worldgen terrain bricks carry the `natural` flag and are **anchors**, which is the Minecraft-like answer to "what holds up the world": the ground just is. Everything else (player builds, trees, generated structures) must reach an anchor through the graph.
- When a brick is removed, a bounded search runs from each former neighbour back to an anchor. A component that can't reach one becomes a **construct**. This is how cut trees fall over.
- A **construct** is a rigid body with its own brick storage, in local coordinates and the same SoA format. Vehicles, falling debris and moving machinery are all constructs. Placing a construct so it connects to anchored bricks merges it back into the world.
- Joints (hinge, axle, slider, turntable) connect constructs to each other or to the world. This covers Technic-style mechanisms and Aeronautics-style vehicles.
- Physics uses Rapier (pure Rust, works in wasm). Construct colliders are greedy-merged boxes from brick collision boxes. World collision is built lazily, only for sections near dynamic bodies.
- **(later)** Structural stress. The connection graph can carry load data when this is added. Until then, a natural brick left floating (dug around) stays put, as in Minecraft.

## 7. Multiplayer

### 7.1 Topology

- One authoritative server holds the world. Clients send inputs and intents ("place brick X here") and receive state.
- Singleplayer runs an in-process server, as Minecraft does. On native it is a thread; in the browser it is a Web Worker running a second wasm instance and talking over `postMessage`. The transport is a trait, so game code doesn't know the difference.
- Server tick: fixed 30 Hz, with physics sub-stepped as needed.

### 7.2 Transport

- **WebTransport over QUIC** (HTTP/3) only. The server uses `wtransport`; native clients use the same crate as a client; browsers use the built-in API. Modern browsers only, so there is no WebSocket fallback.
- Self-hosted servers without a real certificate use WebTransport's `serverCertificateHashes`: a self-signed ECDSA certificate valid for at most 14 days, rotated automatically. The hash is shared in the server address or invite.
- Messages are encoded with `bitcode`. Bulk world payloads are zstd-compressed (§8.3).

### 7.3 What is replicated, and how

| Data | Channel | Scheme |
|---|---|---|
| Sections (full detail) | Reliable stream, by priority | Streamed by distance and view direction within the full-detail radius. Payload is `Pristine(gen_version)` or `Full(version, compressed blob)`. |
| Section edits | Reliable, ordered per section | Batched per tick: `{section, from_version, ops[]}`, where ops are place/remove/set-state on bricks named by `BrickKey`. If a client sees a version gap, it drops the section and requests it again. |
| LOD sections | Reliable stream, low priority | Keyed by `(level, pos)`. The client generates pristine LOD itself when generator versions match (§10.3). |
| Entities (players, mobs, construct transforms) | Datagrams | Snapshot deltas against the last baseline the client acknowledged (Quake 3 style). Clients interpolate about 100 ms behind. |
| Construct contents | Reliable | Like sections. A world brick turning into a construct is sent as `Detach{keys…, construct_id}`, and the client moves its own copy instead of downloading it again. |
| Discrete events (chat, inventory, sounds) | Reliable | Plain messages |

- **Pristine sections.** The server tracks for each section whether it is still exactly as generated, and under which `gen_version`. When the client's generator has that version, the client generates the section itself and receives only a few bytes. Otherwise, it gets the blob. With full-brick terrain this matters: solid sections are thousands of bricks.
- **Client prediction:**
  - **Own movement:** predicted and reconciled against server snapshots.
  - **Brick place/break:** applied optimistically with a sequence number. The server confirms or rejects, and a rejection rolls back.
  - **Vehicles:** server-authoritative with input prediction on the driven construct, to be revisited after a playable prototype.

## 8. Saving (Minecraft style)

### 8.1 What gets saved

- Every section that has been generated is saved, as generated or as modified. Terrain doesn't change when the generator changes; new generator versions only apply to new sections, which can show seams at the border between old and new terrain. Each section records its `gen_version` and a `pristine` bit. The bit lets the server offer pristine sections cheaply over the network (§7.3) and lets a future "trim unmodified sections" tool prune them.
- Constructs are saved in their own file by construct ID, since they move between regions. Players are saved separately.

### 8.2 Region files

- One file per 8³ sections, addressed by region key `IVec3`.
- Header: 512 entries of `(offset, length, crc32, section_version)`, written twice (A/B) with a generation counter.
- Data is allocated in 256-byte slots. Writes go to free space first; then the inactive header copy is updated and becomes current. A crash mid-write leaves the previous version intact, with no journal needed.
- Free space is rebuilt from the header when the file opens. The file is compacted when more than about 40% of it is dead.
- Storage backend is a trait: `std::fs` natively, and OPFS (Origin Private File System) with sync access handles in the browser's server worker.

### 8.3 Section encoding

```
SectionBlob := format u16 | gen_version u16 | flags u8 | version varint
               | palette | count | keys | kinds | meta | state
palette     := (shape name, colour) entries
keys        := per brick, in Y-Z-X linear order: varint delta of the position key
kinds       := per brick: palette index varint
meta        := per brick: orient (5 bits) | flags (3 bits)
```

- **Columnar** (all keys, then all kinds, …) and in **linear Y-Z-X order**. Regular bond patterns then produce runs of identical deltas. Morton order was measured and lost by 3–50× (see `encode::tests::order_comparison`).
- Shapes are stored by name, so blobs survive registry changes.
- Encoding is canonical: decoding and re-encoding gives identical bytes.
- **(later)** A zstd dictionary trained on typical sections, shipped with the game.
- Natively this uses the `zstd` crate; in wasm it uses `ruzstd` (pure Rust; its encoder only has fast levels). Cross-decoding is tested in CI.
- **Measured** with synthetic running-bond 2×4 terrain (zstd level 3):

  | Section | Bricks | Compressed |
  |---|---|---|
  | Solid, one colour | 27,136 | 90 B |
  | Hilly surface, colour layers by depth | 13,400 | 1.2 KB |
  | Hilly surface, random colour of 8 per brick (worst case) | 13,400 | 7.2 KB |

  Colour entropy dominates the worst case (3 bits per brick ≈ 5 KB). Real worldgen with slopes, plates and structures will land in between; to be re-measured then. Empty sections are not stored.
- **Escape hatch** (unlikely to be needed, given the numbers above): format v2 can add **pattern fill records** (bond pattern + material + region mask), which describe thousands of regular bricks in a few bytes. Readers expand them into normal instances, so nothing above the encoder changes.

### 8.4 Computational cost

- A save never walks the world. Each section has a dirty flag; the save task takes a snapshot of dirty sections on the tick thread (a memcpy of the SoA arrays) and encodes, compresses and writes them on a worker.
- Autosave is continuous: dirty sections are written within N seconds, rate-limited, rather than in periodic full flushes.
- Load: decompress, then rebuild derived indices (§3.3) on workers. A section counts as active only when its indices exist.

## 9. Memory and residency

### 9.1 Why this matters

Full-brick terrain is the main memory cost, so sections live in one of three tiers and only the ones that matter are fully expanded.

### 9.2 Tiers

| Tier | Holds | Used for |
|---|---|---|
| **Active** | SoA arrays, all derived indices, meshes | Sections near players or dynamic bodies, or next to air within the render radius |
| **Dormant** | Compressed blob in RAM, plus boundary masks and a "fully solid" flag | Buried sections inside the interest volume. Neighbours cull against the boundary masks without expanding them. They expand the moment someone digs or explodes into them. |
| **Unloaded** | On disk only | Everything else |

The interest volume per player is an ellipsoid. Most of it is air (never stored) or buried rock (dormant), so the active set is roughly the surface shell.

## 10. Worldgen

### 10.1 Determinism

- Worldgen is a pure function `(seed, gen_version, section) → bricks`. It must give bit-identical results on x86-64, ARM and wasm32, which the pristine-section network optimization relies on.
- Rules:
  - no platform `libm`: use the pure-Rust `libm` crate or integer/fixed-point noise;
  - no FMA contraction;
  - no `HashMap` iteration order;
  - no threading-dependent order.
- No platform `libm` in practice means v0 noise uses only IEEE basic operations (+ − × ÷, `floor`) and integer hashing, with no transcendental functions at all.
- A golden test (`worldgen::tests::golden`) hashes generated sections and compares against a fixed value. It runs natively and in wasm under Node (`cargo test -p superbrick-common --target wasm32-unknown-unknown --lib`). Changing worldgen output on purpose means bumping `GEN_VERSION` and the hash together.

### 10.2 Laying bricks

- **Global slot grids.** Terrain is laid in courses one brick tall, each on a fixed global grid of slots. Alternate courses turn 90° (2×4 along Z, then along X), so every course interlocks with the next.
  - A section generates every slot that *overlaps* it and keeps only the pieces whose origin lies inside it. Slots that straddle a border are generated by both neighbours, identically, and each keeps its own share. No section depends on another.
- **Filling slots.** The surface height is sampled per stud column, and each column gets the plates of this course that lie under the surface rounded to the nearest plate (0–3). The slot is then covered greedily, largest pieces first:
  - columns with all 3 plates get bricks (an untouched slot becomes one 2×4);
  - the rest get plates, layer by layer.

  The top of every column ends exactly at the plate-rounded surface (tested).
- **Depth.** A second grid of 4×8 slots is used wherever the whole big slot is at least 8 courses below the surface. Every 2×4 slot lies inside exactly one 4×8 slot, so the tiers never overlap. This cuts buried brick counts about 4×. Breaking them yields big bricks, which is where "turn bricks into other bricks" comes in.
- **Materials:** the biome's top (green, snow, sand, pale magic moss, dark green in rainforests; tan on beaches, sand green on deep sea floors) within one brick of the surface, then brown (sand then sandstone in deserts) down to 8 courses, dark grey below. Rocky columns (cliff faces, lips, arches, and any column more than two courses from a neighbour) are bare rock down to 8 courses instead, in bands two courses thick tilted a little across the land: mostly dark grey with light grey and brown in most biomes, sandstone, tans, reddish brown and orange in the desert. Above 11.5 m (`ROCK_LINE`) the grass gives way to rock everywhere, and above a snow line at about 17.5 m (wandering 1.6 m; 7 m higher in the desert) the top is snow, on slopes up to three courses a stud, steeper the higher it lies.
- **Deep layers.** Below about 13 m under the sea (a line rolling 2 m either way), the stone is basalt instead of grey. The world ends at its floor, about 31 m under the sea (`FLOOR`, −3240): its lowest two courses are black bedrock and nothing is generated below. (Bedrock can still be broken for now.)
- **Volcanoes** (`volcano.rs`): at most one per 160 m cell, kept 32 m inside it and none within 90 m of the origin. Three in ten cells whose middle is dry land get one, and four in ten whose middle is deep open sea. The cone is part of the natural land (`biome::natural_height` raises `land_height` into it), so towns, roads, trees, caves and far terrain all see it.
  - The cone is 18–28 m across at its foot and rises 11–17 m over the land at its middle. Its flanks go as (1 − d/r)², roughened, and its foot eases into the land around it.
  - At the top, a bowl-shaped crater about a fifth as wide is filled flat with lava, 60% of the way up from its floor.
  - Out at sea the cone is lowered so its rim stays 2 m under the surface.
  - The top course over the slopes is ash, with streaks of obsidian; it's bare basalt round the crater and under the sea. Below is basalt, and the pool is two courses of lava.
  - Towns (with their eased edges) keep clear of cones, roads aren't built across one, and structure cells over one stay clear.
  - Lava is a glowing colour: it's lit and lights its surroundings like a lamp, but it's solid.
  - The client puffs bubbles out of the pools under the sea (they wobble up and pop at the surface) and smoke out of craters on land, within 15 m of the camera (`particles.rs`, from `volcano::near`).
- **Biomes and oceans** (`biome.rs`). Two smooth noises over about 8 km, temperature and moisture, pick a biome per stud column: snowy where cold; desert where hot and dry; where warm and wet, jungle, and rainforest where wettest; tropical (palms and flowers) where hot and only a little wet; temperate between, as forest where a little wet, with patches of magical woods where it's wet. A third, slower "continent" noise sinks the land: where it dips, the height eases from the land's own down to a rolling sea floor about 9.4 m below sea level, so coasts shelve off into deep oceans. The 6 km around the origin are always land. Under the sea, a whole 4×8 slot of open water is laid as one big brick, which keeps oceans cheap. In the snow the top plate of the water is ice, a see-through solid (drawn like glass), so you can walk on frozen lakes and see what's under them.
- **Relief** (`relief.rs`): none of it within 65 m of the origin, fading in by 110 m, and fading out towards the sea, so home stays gentle and the sea floors keep their shape. It's all part of the natural land (`biome::natural_relief`), so towns, roads, trees and far terrain see it.
  - Mountain ranges: a slow noise (26 km) marks where ranges rise; in them, ridged noise (one less a gradient noise's size, squared, over four octaves from 56 m to 4.8 m) lifts sharp ridges, up to about 40 m over the land around. The highest point near spawn is about 42 m up.
  - Cliffs: in cliff country (another slow noise) the land is cut into terraces, gently tilted shelves between faces nearly vertical, at a step that wanders between 1.7 and 2.8 m. The faces follow the land's contours, wiggled by a small noise; in mountains they make tall bands of cliff. Where cliff country is fully formed, faces on about half the land lean out: the shelf above runs on past its face as a lip three courses thick, about a ninth of a step's run, hollowed out under it down to the shelf below.
  - Arches: about one 25.6 m cell in five plans one, kept where the ground along it is level (within 1 m), dry and away from volcanoes, far from home: a fin of rock 3.8–7.2 m long and 5–9 studs thick, 2.6–4.2 m tall, with rounded ends and top, and a parabolic hole through its middle reaching to 80 units under the top.
  - A height field can't hang anything over open ground, so a column can carry a band to leave open (`Relief::carve`): worldgen hollows those plate cells like a cave's. Towns and roads, which fill and level the land, drop the band, so nothing hangs over them.
  - Roads don't cut more than 30 courses into the land, so none tunnels through a mountain; towns already need flat ground, and volcanoes stand only where the land round their foot is well under their pool.
  - Generation costs about 14% more per section on average in release (7.6 ms against 6.7 ms over a spread of columns; 4.8 ms against 3.7 ms in a mountain range, which has more sections), and `surface_height` about 250 ns against 150 ns.
- **Groves** (`groves.rs`): in forests, jungles and rainforests a structure cell is a grove: four 16-stud plots, each with room for one tree wholly inside it, so trees never meet, and undergrowth between them. Forests have oaks, spruces (tiers narrowing to a cone) and birches (white trunks ringed in black, light crowns). Jungles have tall round trunks, mossy in places, under wide flat crowns hung with vines (four bricks long, clipped under the crown, ending at least two courses over the ground), and now and then a palm. A rainforest has, in four cells out of five, a giant: a 4 × 4 trunk 15–20 courses tall on buttress roots (stepped slopes on each side where the ground is level) under a crown twelve studs across in a cross over an 8 × 8 base, hung with vines, over a lower storey of trees with taller trunks. Undergrowth fills the free stud columns (not under any canopy): ferns, tufts, flowers and bushes, and in jungles and rainforests saplings of the lowest storey. Each tree is kept only if none of it digs into the terrain; nothing grows above the rock line. Groves are cached per thread, and far away their trees are drawn as boxes like any other (`trees_in`). Woods have about 7 to 11 times as many trees per cell as open temperate land.
- **Features** (`features.rs`): one per 32-stud structure cell at most, picked by the cell's hash and the biome at its middle: pines with snowy layers, snowmen, igloos and ice spikes in the snow; cacti, dry plants, sandstone rocks and stepped pyramids with gold tips in the desert; palms and flowerbeds in the tropics; giant mushrooms, crystal spikes and fairy rings in magical woods; bushes in temperate woods (which keep their trees, rocks and flowers); groves (above) in forests, jungles and rainforests. On the sea floor: coral reefs (fans, domes, pillars and seaweed in bright colours) in warm water, seaweed beds, treasure chests and shipwrecks. A feature is kept only if none of its pieces dips into the terrain; underwater ones must also stay a plate under the surface. Water flows around what stands in it: the plate cells structures fill are skipped when water is laid. They use the special pieces of §3.1, which are only found this way (and picked up with the middle button). On low coasts with open water within 3 m, one cell in eight has a lighthouse instead: red and white bands on a stone plinth, and a lamp behind glass under a red cone.
- **Underground** (`underground.rs`): hollows (capsules, ellipsoids and boxes) planned per coarse cell, so a section asks which reach it without generating its neighbours. Terrain leaves out each plate cell (a stud by a plate) whose middle is inside one. A whole 4×8 slot with any cell open is laid in small pieces instead.
  - Caves: a few winding tunnels per 1280-unit cell (six capsule segments turning between 16 headings, no trigonometry), 1.5–7.5 m down. Now and then a cavern deeper still: a third of them (all of them in magical woods) are crystal caverns, with purple or dark blue walls and glowing pink or blue crystals; the rest have stalagmites. One cell in sixteen also has a great cavern far down in the basalt, 21–25 m below the sea and 9–18 m across, whose floor is a lake of lava up to 40% of its height. The lake's cells count as ground, not open, coloured lava, with an obsidian shore round it and basalt stalagmites only above it. Natural hollows keep 60 units of ground over them, so nothing on the surface loses its footing, except cave mouths: a third of the tunnels also climb back from their start, at about 1 in 2, to the first spot in the open (on dry land outside towns), and structures keep clear of it.
  - Mines: three in ten 2560-unit cells have one, and the cell just south-west of the origin always does (it tries 24 spots). A stairway (a course down every two studs) cuts into the hillside from a spot facing uphill, open to the sky at first; structure cells over it are kept clear. At the bottom, 4 m under the lowest ground nearby, a main corridor and up to three branches, 6 studs wide and 64 units tall, with timber frames every 8 studs (a lamp under every fourth), rails, now and then a cart of gold, and a chest at each dead end. Half the mines broke into a crystal cavern at one end.
  - Furnishings are placed only where every cell they fill is open and the cells under them are ground (asked of the same hollows), a group at a time. Plans and furnishings are cached per thread; a section costs about 3 ms in release.
  - Ore: about 1 in 80 deep stone pieces is gold and 1 in 55 light grey.
- **Towns** (`towns.rs`): three in ten 3840-unit cells have one, and the cell by spawn always does. The biome at the cell's middle and the cell's hash pick the kind: in green woods and forests a city (45%; always by spawn), a village (35%) or a castle; in magical woods a magical town; in the desert a science station (40%) or a village; in the snow a station (40%), a village (30%) or an ice palace; in the tropics a holiday resort (70%) or a village; in jungles a resort (30%) or a village; in rainforests a research station (35%) or a village. Its square must be dry and not too steep; the land under it is flattened to the nearest course of its average height and eases back over 3.2 m around it (in `surface_height`, so far terrain, trees and everything else see it; far away the square of a paved town is drawn grey). What a town builds reaches above the usual height of trees and features, so its pieces' top counts for column bounds and for which sections are generated at all. Nothing else is placed in or round a town, and mines don't dig into one.
  - City (3 × 3 to 6 × 6 blocks, 104 to 200 studs; smaller where the land isn't flat enough for the size picked): roads every 32 studs with dashed lines, sidewalks with street lamps at the corners, and blocks of buildings (taller towards the middle, up to ten storeys downtown) with glass windows, doors, tiled floors and staggered two-plate decks so every piece is held; about one block in nine is a park with a fountain, trees and flowers, and one is a bank with columns and a gold parapet, whose stairwell goes down to a steel-walled vault of gold bars, chests and coins.
  - Village (72 studs): paths in a cross round a well, and in each quarter one or two cottages along the paths (five courses of wall with windows and a door, a tiled floor, and a pitched roof of slopes stepping in a stud a course to a ridge, with gables) or a fenced field of crops. Roofs are red, grey or brown in the woods, snowy over timber in the snow, green or tan in the tropics; desert houses are sandstone with flat roofs and parapets.
  - Castle (80 studs): towers with pointed roofs at the corners joined by walls two studs thick with battlements, a gateway at the front with a torch either side, and a tall keep in the middle. In the snow it's a white palace with blue roofs.
- **Roads** (`roads.rs`): each town is joined to the nearest town ahead of it (within three town cells further on in x, or the same column further on in z), and each city to the nearest city ahead as well. A road runs from middle to middle in an L, along x then z (or the other way round, if that one's fit to build), paved only outside its two towns' squares. It isn't built if it would run through another town. Its height is the land's along it averaged over 4 m either way, never below a course over the sea, so it cuts through hills and crosses shallow dips on embankments; the land eases back to its own height over 2.4 m either side. Like a town's flattening, that's part of `surface_height`, so far terrain (where roads take their tiles' colours), trees, caves and features all see it, and structures and cave mouths keep clear of roads. A road meets each town at the town's own ground, easing to its smoothed height over 4 m, and its lines run right up to the town, making a T with the street it meets. Between two cities is a 12-stud freeway with a double yellow line, dashed white lane lines and street lamps both sides every 32 studs; between paved towns an 8-stud road with a dashed centre line; to a village, castle or magical town a 4-stud dirt lane. Where roads overlap, the widest is laid. Where the land along the road is under water or more than five courses below the road, the road is a bridge: a flat deck at the higher of the two ends' heights (at least three courses over the sea), with the road ramping up to it 1 in 3 either side. The deck is two staggered layers of plates (each piece held by those beside it) under the road's tiles, with a one-course kerb along each edge. Under a deck the land is left alone, except where it would reach up to the deck: there it's cut to a course below. Water flows round piers like any structure. Bridges come in three styles by length:
  - Under 8 m, a grey beam bridge on 2 × 2 piers every 12 studs and at each end.
  - Under 20 m (or longer where the road turns its corner on the bridge), a tan stone bridge with piers every 16 studs. Its sides hang down from the deck in walls whose bottoms curve up into an arch between each pair of piers, two courses deep at the piers, stopping at the ground.
  - Longer, a suspension bridge: red towers either side of the deck a sixth of the way in from each end, 16 courses over it, with a beam across their tops in two halves (one on each tower). Grey hangers rise from the kerbs every 4 studs, each capped red, to a cable that sags parabolically between the towers and falls from them to the deck's ends.

  There's no road if a bridge would be longer than 48 m or cross water deeper than 24 courses, or if more than half the road would be bridge. Road pieces are laid out in 4 × 4 stud blocks fixed in the world (the deck's upper plates offset by 2), so every section asking about a road gets the same pieces. A road is planned from its two towns alone, so any section can work out which roads reach it (and each town cell's roads are cached).
  - Magical town (88 studs): paths in a cross round a wizard's tower with a cone roof, crystal lamps, and mushroom houses and towers with lavender gardens.
  - Science station (64 studs): a stepped dome with a glass top, labs, a satellite dish, a radio mast with a light, solar panels and fuel tanks, all on a concrete pad.
  - Holiday resort (80 studs): a hotel, a pool with a rim, palms, umbrellas and towels on a white deck.
  - Doorways are five courses tall, so you can walk in.
- **(next)** Slopes at the surface.
- **Structures** (trees, cities) are planned on a coarse grid, so any section can ask "which structures overlap me?" without generating its neighbours. Their bricks are not `natural`; trees and buildings are held up through their connections.

### 10.3 Coarse generation for LOD

Every stage can be sampled at LOD level *n*, producing voxelized LOD sections directly at reduced resolution without laying bricks first. Structures provide coarse proxies. This lets clients draw a far horizon of areas nobody has visited, without server help.

## 11. LOD (Voxy-style)

### 11.1 Data

- **LOD level 1** voxelizes a section into a 32³ grid of 20-unit (2-stud) cells: majority material, plus a coverage value.
- **Level n** is 32³ cells covering 2ⁿ⁻¹ sections per axis, built by downsampling 2×2×2 children.
- On the server, a modified section marks its LOD parents dirty. They are rebuilt lazily and rate-limited, then stored in a LOD region store with the same file format as §8.2, and streamed to clients.

### 11.2 Distances

The radii below are tunable.

| Range | Representation |
|---|---|
| ≤ ~4 sections (~90 m) | Full detail: brick meshes, studs and seams |
| ~4–8 | Full-detail mesh without studs (studs fade out) |
| beyond | LOD levels 1, 2, 3…: each roughly doubles the distance. Seven levels reach several km. |

### 11.3 Rendering

- **GPU-driven.** All section and LOD meshes live in one suballocated buffer pool. Each mesh has a GPU-side draw record. A compute pass does frustum and Hi-Z occlusion culling and writes indirect draw arguments, followed by `multi_draw_indexed_indirect`. wgpu 31 supports this on WebGPU too, where it is emulated as a loop of indirect draws.
- **Quads.** LOD meshes are greedy-meshed quads of 8 bytes each (position, size, face, material).
- `first_instance` in indirect draws is optional on WebGPU, so per-draw data is looked up from `instance_index` plus a base in the draw record. Native and web use the same scheme.
- Constructs reuse section meshing in local space and are drawn with a per-construct transform.
- **Blending.** Streamed sections and far terrain cross over between 1950 and 2270 units from the camera, a circle that always lies within the meshed columns. Each fragment in that band is dithered (interleaved gradient noise) by its distance: sections give way more towards the band's far edge, far terrain more towards its near edge. A section's fragment and the far terrain's fragment on the same pixel are at different distances, so if both used the same threshold, a pixel could be given away by both and the sky would show through as white specks. Far terrain fades in a quarter of the band early instead, so the two overlap. Far terrain is drawn 0.5% further back in depth (clip z scaled, reverse depth), so where both are drawn the section wins without z-fighting. So the edge of full detail is round and soft instead of a staircase of columns. Far terrain is selected everywhere outside the start of the band.
- **Towns in the distance.** Far nodes raise their cells to the town pieces over them. A cell's height is where those pieces, stacked from the top down, cover half its area (so a lone lamp post doesn't make a spike). It is topped with that piece's colour, and its sides take the colour found deeper down (walls under a roof).

## 12. Threads and the browser

- **Native:** the tick thread, a worker pool (meshing, compression, worldgen, I/O, index rebuilds) and the render thread.
- **Browser:** shared-memory wasm threads still need nightly Rust with a rebuilt `std`, plus COOP/COEP headers. To stay on stable Rust, the browser build uses separate wasm instances in separate Web Workers that exchange messages. Jobs must be self-contained (section blob in, mesh or indices out). Native workers are written the same way, so one code path serves both.

## 13. Decision log

| # | Question | Decision |
|---|---|---|
| 1 | World scale | Minifig scale for now; the player can be resized later |
| 2 | Terrain representation | Everything is bricks; liquids later, as a separate layer |
| 3 | Saves | Minecraft style: save everything generated |
| 4 | WebSocket fallback | No: modern browsers only |
| 5 | Structural stress | Later |
| 6 | Vehicle authority | Server-authoritative for now; revisit after a playable prototype |

## 14. Build order

1. ~~`common`~~ (done): lattice math, 24 orientations, shape definitions, section SoA storage, spatial grid, encode/decode, with round-trip and size tests.
2. ~~Worldgen v0~~ (done): height field, slot grids, surface decomposition, depth tiers, golden test on native and wasm. The measurements in §3.4 support the full-brick decision; pattern fill records aren't needed.
3. Client: meshing (culling, merging, seams, stud list), camera, flying. Render generated sections.
   - ~~Camera and flying~~ (done): free-fly camera, camera-relative rendering with reversed infinite depth.
   - ~~Section streaming and culled meshing~~ (done): the client generates sections around the camera itself (stand-in for a server), meshes them under a per-frame time budget, with face culling across section borders and merging within each brick face. Quads carry brick-edge flags for seam shading. Surface section ≈ 4k quads in ~5 ms (release).
   - ~~Trees~~ (done, `GEN_VERSION` 2): the first structures. At most one tree per 32-stud grid cell (35% chance, from a cell hash), kept inside its cell so a section only asks the cells it overlaps. A 2×2 brown trunk 3–6 bricks tall stands on the highest of its four columns, topped by 6×6, 4×4 and 2×2 canopy layers; slopes that would push terrain into the canopy get no tree. Tree bricks aren't `natural`, so a cut trunk drops the canopy. Far LOD draws each tree as a trunk box and a canopy box up to level 3 (`worldgen::trees_in` finds them without laying bricks).
   - ~~Rocks~~ (done, `GEN_VERSION` 3): cells without a tree get a rock 10% of the time, but only on ground that varies by at most two plates under it. A big rock is a dark grey 4×6 brick topped by a light grey 2×4 and a 2×2 plate; a small one is a 2×4 brick with a 2×2 plate. Like trees, rocks aren't natural, and far LOD draws them as grey boxes. Trees and rocks now live in `worldgen::structures`.
   - ~~Water~~ (done, `GEN_VERSION` 5): `SEA_LEVEL` is −160, about the 20th percentile of terrain height. Every stud column whose terrain ends below it is filled with natural water bricks (a new `water` colour) up to sea level, laid in the same slots and courses as terrain and merged into the largest pieces that fit. Nothing grows under water, and far LOD draws flooded cells flat at sea level in the water colour. Water bricks are see-through (`colour::is_clear`). The mesher keeps their faces in a separate list that only other see-through bricks hide, so the lake bed still shows, and appends it after the opaque quads and studs. Since the liquid rework (below) it is drawn as a surface, not bricks. Walking passes through water: in it, gravity is weak, sinking is capped, Space swims up and movement is slower. Aiming passes through water too, so you build on the lake bed; placing a brick that overlaps only water takes that water out (`connect::displaced`, broadcast as removals before the placement, which the client doesn't predict). Water holds nothing up, so a placed brick must connect to something other than water. Since then water flows back and constructs float: see below.
   - ~~Beaches~~ (done, `GEN_VERSION` 6): the top layer of ground less than a brick above the sea, and of the lake beds under it, is tan sand instead of grass, in far LOD too.
   - ~~Flowers~~ (done, `GEN_VERSION` 7): 40% of structure cells also get a patch of flowers: up to nine 1×1 plates of one colour (red, yellow or white) scattered over a 7×7-stud area, on grass only, kept off the cell's tree trunk and rock. Like trees, they aren't natural, so they can be picked.
   - ~~Players come back where they left~~ (done): a client makes up a random 16-byte `PlayerId` once, keeps it (natively in `player-id` in the saves folder, in the browser in local storage) and sends it in `Hello`. The server records each id's last position and facing, saves them with the world as `players.bin` (bitcode, written atomically through `Backend::write_file`) and sends them back in `Welcome` as the spawn and yaw. The id is a bearer token, not authentication: anyone holding it is that player, which is fine while all it carries is a position. Real accounts aren't designed yet.
   - ~~Walking~~ (done): F switches between flying and walking. Walking sweeps the player's box (8 × 56 × 8 units, eye at 50) through brick occupancy boxes one axis at a time, vertical first, with gravity, jumping and automatic step-up of one brick; boxes the player is already inside never block, and gravity waits until the sections around the player have arrived. Client-side only for now: the server trusts reported positions (§7.3 reconciliation later).
   - ~~Hotbar~~ (done): the overlay pass draws six slots along the bottom of the screen, each showing its shape's stud footprint from above in the current colour. The selected slot is outlined and turned by R, and plates are drawn darker. It's all in the overlay shader, fed by `Globals.hud` and `Globals.slots`. Now each slot shows its brick in 3D instead: the app meshes one brick per slot in the current colour (again when the page or colour changes), and a last pass draws them with the ordinary terrain, slope and stud pipelines, but with globals of its own (an orthographic camera in screen pixels, a fixed light, no fog, shadow or lamps) and a cleared depth buffer, each turned three-quarters on and scaled to fit its slot; the selected one is bigger and turned by R. Studs now honour a draw's scale, which nothing with studs used before.
   - ~~Creative inventory and pick block~~ (done): E opens a panel of every shape in the registry and every buildable colour (`inventory.rs`); E or Escape closes it. E still drives when aimed at a seat or riding, and also opens the panel when the pointer is already free. Shapes are grouped by their names into bricks, plates, tiles, slopes, round pieces, nature, treasure, electrical and other, which catches anything new, so every shape shows exactly once. The groups flow left to right in rows 16 cells wide, and the whole panel shrinks to fit small windows, keeping clear of the hotbar. Clicking a shape puts it in the selected slot; clicking a colour sets the colour. Number keys, Tab, C/X and R still work, and the wheel picks the slot. The bottom line names what's under the pointer, or what's selected. While the panel is open the pointer is released (the browser leaves pointer lock) and no look or walking happens; closing it grabs the pointer again. If the browser refuses that grab without a click, the usual click to grab works. The panel, cells, swatches and text are flat rectangles in screen pixels drawn by one small instanced pipeline (`ui.rs`, `ui.wgsl`), text included, one rectangle per run of lit font pixels. See-through colours show over a checker. Each shape's icon is a brick meshed in the current colour (remeshed when the colour changes) and drawn in the hotbar's pass with its globals, after the hotbar's bricks. Icons are scaled by their size up to a cap, so small pieces look small, and the one under the pointer turns. Middle click picks the brick under the crosshair, world pieces and loose constructs included. If its shape is in the hotbar, that slot is selected; otherwise the shape goes in the selected slot. The colour and turn are taken too, and an unlit lamp picks as a lamp. Dev aid: `SUPERBRICK_INVENTORY=1` opens the panel at start, or `=x,y` also puts the pointer at that pixel, for screenshots.
   - ~~Day and night~~ (done): a game day lasts 20 minutes. The server starts each run in the morning and sends the time of day in `Welcome`, and clients advance it locally. `sky::at` turns the time into a sun direction and strength, an ambient light level (22% at night) and a sky and fog colour, with a glow around sunrise and sunset. The dev aid `SUPERBRICK_DAY` fixes the time of day.
   - ~~Sun shadows~~ (done): a 2048² depth map rendered down the sun's rays, orthographic, covering ±16 m around the camera and snapped to whole texels in world space so shadows don't shimmer as the camera moves. Every section that can cast into it is drawn (tested against the map's own frustum), plus falling constructs and other players; studs don't cast. The map turns with the sun only in steps of 0.005 rad (about once a second): its texel snap is measured along axes that turn with the sun, and far from the origin even a tiny turn moves the snap by a texel, so following the sun every frame made shadow edges flicker. Lit passes read it with nine bilinear comparisons a texel apart (a soft 4×4-texel footprint), pushed 1.5 units out along the normal and slightly biased against acne, and fade it out at its edges. Shadows only dim the sun's share, which now outweighs the sky light (0.85 sun against 0.4–0.6 sky) so shade reads. Natively the extra pass costs about 0.05 ms a frame (4,640 to 3,710 fps).
   - ~~Weather~~ (done): the weather varies from place to place. It is a field over the world (`common::weather`): fronts of fbm noise a kilometre or two across, drifting with a fixed wind (2.6 m/s and 0.9 m/s), and blended every 25 minutes into a fresh field, so they change as they pass. Wet climates get more of it, deserts hardly any. At each place the field gives cloud cover, rain and storm (0 to 1). Overall about 30% is clear, 50% cloudy, 15% rain and 3% storm.
     - **Server and sync.** The server only keeps the clock (`ServerMsg::Weather { secs, forced }`, on join and when forced), so every player sees the same weather in the same place. `/weather clear|cloudy|rain|storm` forces it everywhere for five minutes; `/weather` says what it is where you are.
     - **Client state** (`weather.rs`). The client eases toward the look at the camera over a few seconds. Every half second it works out an 8×8 grid of looks, 120 m apart, so far weather shows. Rain falls as snow in cold climates and above 16 m, decided locally.
     - **Sky.** Overcast greys the sky, dims the sun by up to 80% and the ambient light a little; rain thickens the fog up to four times.
     - **Clouds** (`clouds.wgsl`). They are raymarched through a 52–88 m layer after the opaque scene, reading its depth so they pass in front of anything further. The march takes 40 steps, plus 3 towards the sun (or moon) for self-shadowing. Density comes from a 256² tileable noise texture with a different octave stack per channel. The grid sets coverage, rain clouds are taller and darker underneath, and distance fades them into the fog. Grey rain curtains hang under the rainy parts of the grid.
     - **Rain and snow** (`weather.wgsl`). Up to 14 000 instanced quads fall through a 32 × 20 × 32 m box that wraps around the camera and stays fixed in the world. Rain is a thin streak along its slanted fall; snow is a swaying soft dot. A roof heightmap stops both: 160² cells of 20 units around the camera, the highest top of anything in each, kept per section and rebuilt when the camera moves or every half second. So it doesn't rain indoors or under bridges.
     - **Lightning.** It strikes at random in stormy parts of the grid up to 1.2 km away, every 4–18 s at full storm. Each strike gives a double flash that lights the sky, ambient light and clouds, and a jagged bolt drawn in the cloud pass from the cloud base to the ground. Thunder follows at the speed of sound, a crack and rolls when close and a low rumble far away. Rain has a synthesised sound too: overlapping noise swells with patter.
   - ~~Lamps~~ (done): a `lamp` colour that glows (drawn unlit, keeping its edge lines) and lights what's around it. Meshing records each lamp brick's centre; every frame the renderer passes the 32 lamps nearest the camera to the shaders, and every lit surface adds their warm light, fading to nothing over 5 m and half-wrapped around faces turned away. Lamp light isn't blocked by anything yet (it shines through walls), and lamps on falling constructs go dark until they land. Replaced by real light (§5.1): lamps light only what their light can reach.
   - ~~Sun, moon and stars~~ (done): the sky is a fullscreen triangle drawn first, shading each pixel by its view direction (unprojected through the inverse view-projection): darker towards the zenith and the fog colour at the horizon, so far terrain fades into it. The sun is a disc with a glow that turns orange near the horizon, the moon sits opposite it, and hashed stars on a grid of directions turn with the sky and come out as the ambient light falls.
   - ~~Ambient occlusion~~ (done, screen space): after the opaque scene, a fullscreen pass rebuilds each pixel's point from the depth buffer (normal from the nearer neighbour on each axis), tests 16 points in the hemisphere above it within 20 units against the depth buffer, and multiplies the colour by the share left open, so stud bases, terrace steps and inner corners darken. Samples turn per pixel (interleaved gradient noise) and nothing blurs them, so there's a faint dither; it fades out between 6 and 15 m. See-through faces, the ghost and the overlay are drawn after it, in their own pass. About 0.02 ms a frame at 800 × 600.
   - ~~Chat~~ (done): T or Enter opens a line; Enter sends `ClientMsg::Chat`. The server drops control characters, cuts lines at 100 characters, allows one line per 10 ticks per player, and sends `ServerMsg::Chat("player N: …")` to every player, along with lines for who joined and left. The client shows the last 12 lines over the hotbar, wrapped between words, fading after 12 s (all of them while typing). Text is drawn by the overlay shader from a 5 × 8 pixel font of printable ASCII, packed into the globals uniform with the lines' glyph indices: no font files or textures. Lines starting with `/` are commands: the server answers `/help`, `/who` and `/time` to the asker alone, and `/time noon|midnight|dawn|dusk|0-1` shifts the day for everyone (`ServerMsg::Day`); `/tp x y z` is the client's own (it moves the camera, which the server trusts).
   - ~~Name tags~~ (done): each other player's "player N" floats 20 units over their eye, drawn by the overlay with the chat's font. The renderer projects the 8 nearest in front of the camera to the screen each frame and puts them in text rows after the chat's, with their screen positions; they fade out between 30 and 40 m. Walls don't hide them.
   - ~~Debug overlay~~ (done): F3 shows six lines in the top left corner (frame rate, position in metres, heading, time of day and walk or fly, sections and quad and stud counts, seed), as text rows the renderer places itself, like name tags.
   - ~~Slopes~~ (done, first shapes): `slope_1x2`, `slope_2x2` and `slope_4x2`, and the inverted `slope_inverted_1x2` and `slope_inverted_2x2` (flat on top, standing on their back row, sloping up underneath), are a brick tall and two studs deep; the plain ones have studs along the back and slope down to a plate-high lip. Tab switches the hotbar between two pages of eight shapes. A shape now has three views of itself: `boxes` (occupancy and collision: the whole bounding box, so nothing can be built into the slope), `solid` (boxes certainly filled, which hide faces of bricks against them: the back half and the lip) and optional `faces` (convex quads with seam flags, drawn instead of box faces). The mesher sends those faces to a third per-section buffer, never culled, and lets the solid boxes' faces carry the studs. `free.wgsl` draws them with the same lighting, shadows and seams as brick faces (distance to each flagged edge, in 3D), into the shadow map and as the placement preview. See-through slopes draw opaque. Walking treats a slope as a one-brick step.
   - ~~Water that refills~~ (done, server, `flow.rs`): when a brick leaves the world below sea level (broken, cut loose, or displaced water around a placed brick), the stud-by-plate cells it covered are queued. Three ticks later each is checked: if still empty and water is beside it or above it (never below: water doesn't climb), a 1×1 water plate fills it, sent as an ordinary edit, and the cells beside and below it are queued in turn, so water runs into a hole and down a shaft at about 100 units/s. Up to 256 cells a tick, and at most 100 000 waiting. Only cells opened where water could reach are checked, so a dry room built below the sea stays dry until it's breached.
   - ~~Floating~~ (done, server): water is no longer a collider. While mirroring the world around awake bodies, the physics keeps the lowest and highest wet y of each stud column instead. Every substep, each collider whose AABB's column is wet is pushed up by its submerged share, twice as hard as its weight per volume (bricks are hollow, so they float half under), at the middle of its wet part, so bodies right themselves. Each wet part is also dragged by its own velocity (8 per second). A hovercraft's springs treat the water's surface as ground. Waves don't push yet.
   - ~~Liquid water~~ (done, client only): water is still stored as natural water bricks up to `SEA_LEVEL` (the "height value": a column is wet up to sea level), but it no longer looks like bricks. The mesher gives water no studs and merges all of a face plane's water into the fewest quads, as one liquid. Water quads also skip the distance-based grow that hides seams between opaque quads, since overlapping blended quads would show as lines. The water's quads are drawn in their own pass after AO, with the opaque depth buffer and a copy of the scene's colour so far bound as textures (`fs_water` in terrain.wgsl):
     - Its normal is ruffled on top faces by twelve travelling waves (wavelengths from 280 down to 9 units, each faded out before it is under about three pixels long, so the distance doesn't shimmer) anchored to the world (deep-water speeds; the camera's x and z come wrapped to a 6400-unit period so f32 stays exact), plus up to 16 ripple rings.
     - The scene behind is seen bent through the waves (sampled up to 28 pixels aside, more through thicker water, never from something in front of the water) and absorbed per channel by how far the view travels through water: red within about 45 units, blue within 170, so the shallows go teal and the deeps blue, filled in by light scattered back out. Foam laps where it meets the shore. Where the surface can't be copied from, it blends over the scene instead.
     - It reflects the sky (paler at the horizon) by Fresnel, with a sharp sun glint and a broad sheen (shadowed by the shadow map).
     - Blending is premultiplied, so the shader works out its own coverage.
     - Ripples (`water.rs`, client-side scenery) start from splashes, wading (every 30 units), placing or breaking a brick in water, and constructs moving in or just over it (every 30 units). They spread at 90 units/s and fade over 4 s.
     - With the camera under water, the sky is skipped and the fog turns into a dense murky blue.
     - Not yet: the surface's geometry doesn't move (waves are in the shading only), constructs don't bob on waves, reflections of the land, and water that flows.
   - ~~Glass~~ (done; tinted blue and teal glass for windows came later): a `glass` colour that is solid (walked on, aimed at, never pushed aside like water) but see-through. `colour::is_water` now decides swimming, aiming through and displacement; `is_clear` only drawing. The mesher keeps glass as a third layer after water (both hide only see-through faces), and glass is drawn last with plain alpha blending (`fs_glass`, 22% of its own lit colour), back faces culled. Ten more building colours came with it (orange, lime, medium and dark blue, dark red, purple, pink, sand green, dark tan, reddish brown), appended so saved worlds keep their colours; X cycles backwards. The placement preview now draws see-through parts too.
   - ~~Undersides~~ (done, drawn): a brick's own bottom face, whichever way the brick is turned (upside down, on its side, in the world or loose), is drawn hollow by the terrain shader. The mesher marks those quads (in bits above the colour index) with where the brick's stud grid starts in the quad and how deep the hollow is (the box's height less a unit of top). The hollow is a 1.2-unit wall round the real brick edges, hollow tubes (radii 3.2 to 4.05) at every stud corner away from the edge, and pins on the centre line of bricks one stud wide. Up close it is ray-marched in the fragment shader (parallax, no geometry): the view ray is sphere-traced against the hollow's 2D distance field, extruded up to the top. It meets either a wall, tube or pin side, lit by the sun and darker deeper in, or the dark inside of the top. Once a pixel covers more than about half a unit, it is drawn flat instead (a dark cavity pattern). Far LOD and slopes' slanted faces don't get it. Bricks already hang under others by their studs (placing against an underside, checked like any connection); sides never connect.
   - ~~Breaking bits~~ (done, client only): breaking a brick throws 14 little cubes of its colour out and up; they fall and shrink away in 0.8 s, meshed afresh each frame on a half-unit grid and drawn like scaled terrain (no shadows, no collision).
   - ~~Sound~~ (done, client only): effects are synthesised when played (damped sine pings and filtered noise, a little random pitch), no sound files. Placing snaps, breaking pops and rattles (both lower for bigger bricks), walking steps every 45 units, landing hard thumps, entering water splashes, chat lines blip, picking a shape ticks. Natively a cpal stream mixes them (ALSA on Linux); in the browser each plays as a WebAudio buffer, the context made on the first click. M mutes. Other players' edits are silent so far.
   - ~~Studs~~ (done): instanced cylinders built in the vertex shader, shrinking out between ~35 and ~55 m. Until the connection graph exists, a stud is hidden when the face under it is covered. A radius-5 view is ~300k quads and ~330k studs; rendering is far from the bottleneck.
   - ~~Meshing off the main thread~~ (done): generation and meshing are self-contained jobs on a thread pool; a mesh job gets a snapshot of its 3³ neighbourhood (`World` holds sections as copy-on-write `Arc`s, so this copies pointers). In the browser, jobs go to a pool of module Web Workers (one per core but one, at most six), each loading the client's wasm (`web/worker.js`; the wasm's start function sees no window and stays out of the way). A job crosses as `bitcode` bytes with its sections in the save encoding, and the answer comes back the same way: sections encoded, meshes as raw quad and stud bytes. The main thread's share is encoding the 27 sections of a mesh job and decoding results. Under software WebGPU in headless Chromium, terrain around the spawn loads in 40 s rather than 152 s inline. `?workers=0` turns the pool off, and so does a browser that can't start module workers. The singleplayer server runs in a worker of its own too (`webserver`): the same `worker.js` started with `{server: seed}`. It loads the world from OPFS, ticks at 30 Hz and exchanges the network's length-prefixed frames with a pump on the main thread, which feeds the same in-process endpoint the game always talks to. If no worker starts, the server runs inline on the main thread at 30 Hz, unsaved.
4. Region file store with a native backend; OPFS backend after that.
   - ~~Native region store~~ (done): `region` module with A/B headers, per-entry and header CRCs, first-fit slot allocation, in-place compaction through the normal write path, a `Storage` trait for positional I/O and an `std::fs` backend. A test crashes a batched write at every byte offset and checks that reopening yields exactly the old or the new state. Not wired to anything yet: saving starts with the server (step 5).
   - ~~Browser saves~~ (done): singleplayer worlds in the browser live in memory as region files (`region::MemBackend`), loaded from the origin-private file system before the game starts and copied back once a second for whichever files changed (each written through a writable stream, which replaces the file only on close). At most the last ~6 s of play is lost when a tab closes. (Now that the server runs in a worker, OPFS's synchronous access handles could replace the copy.) Checked in headless Chromium (`web/shot.py`): a second visit loads the saved files and the player comes back where they were.
5. Server and transport: in-process first, then WebTransport. Section streaming, edits, pristine sections.
   - ~~In-process section streaming~~ (done): `protocol` messages over an in-process channel pair; the server streams columns nearest first and sends `Pristine` for anything not saved, without generating it. Each column is sent down to one below the lowest surface section of its 3×3 neighbourhood, so every surface section has all its neighbours. The client generates or decodes sections as jobs and meshes a section once all 26 neighbours are known (received, or above the column's announced top). Natively the server runs on its own thread at 30 Hz; in the browser it is ticked from the frame loop for now. Messages have a `bitcode` wire form (`protocol::to_wire`/`from_wire`); a pristine section message is a few bytes. Not yet: WebTransport.
   - ~~Edits and saving~~ (done): the server loads the sections an edit can touch (from saves, else the generator), validates overlap, applies it and sends `Edit {section, from_version, op}` to every client that has the column; bricks travel as checked `WireBrick`s. Modified sections stream as `Full` and are saved to region files every 5 s and on shutdown. The client applies edits in order (queued while a section is still generating), remeshes every section whose faces the brick can touch, raises a column's top when building upwards, and asks for the column again on a version mismatch. After each save the server unloads sections no client is near once they are safe to lose (unmodified, or saved). A column's top counts sections saved in earlier runs, found from region headers, so builds above the generated surface stream after a restart.
   - ~~WebTransport, native~~ (done): `superbrick-server` serves a world over WebTransport (`wtransport`), with a fresh self-signed 14-day certificate whose hash it prints; native clients join with `SUPERBRICK_CONNECT` and `SUPERBRICK_CERT_HASH`. A connection carries one bidirectional stream of length-prefixed `bitcode` messages, pumped to and from the same in-process endpoints singleplayer uses, so game code can't tell the difference. Clients close the connection when they leave. Digging streams the two sections below the edit to every client that has the column. Clients report their position up to 10 times a second, and the server sends each one a `Players` list of everyone else when it changes; clients ease drawn players towards it and draw each as a small brick figure. Edits are predicted (§7.3): the client applies its own edit at once with a sequence number; the server answers the asker with the broadcast `Edit` carrying that number, or `Rejected`. Each server edit is applied beneath the predictions: rewind them (restoring section versions), apply, replay the ones still pending, dropping any that no longer fit. Not yet: browser WebTransport, certificate rotation, entity datagrams with snapshot deltas (§7.2), player facing.
   - ~~Player facing~~ (done): clients report their yaw with `Look` (when it turns by more than ~3°, at most every 100 ms), `Players` carries it, and figures are drawn turned, easing the short way round.
   - ~~WebTransport, browser~~ (done): the web client joins with `?connect=URL&hash=HEX`, through a small inline-JS helper around the browser's `WebTransport` (one bidirectional stream, `serverCertificateHashes`). It pumps the same frames as native, using `protocol::frame` and `take_frames`, now shared by both sides. Checked end to end in headless Chromium with software WebGPU (`web/shot.py`): the page joins a dedicated server, receives `Welcome` and draws the terrain the server streams. Without WebGPU the page now says so instead of panicking. The server logs players joining and leaving.
   - ~~Certificate rotation~~ (done): the dedicated server replaces its 14-day self-signed certificate every 10 days with `Listener::rotate` (wtransport `reload_config`; open connections are unaffected), logs the new hash and keeps the current one in `cert-hash` in the world folder for whatever publishes join links.
6. Residency tiers, LOD pyramid, GPU-driven renderer.
   - ~~Client-side far terrain~~ (done, first cut): beyond the streamed area the client draws LOD nodes it builds itself from the generator's height field (§10.3): level *n* covers 2ⁿ⁻¹ × 2ⁿ⁻¹ columns with 32 × 32 cells of 20·2ⁿ⁻¹ units, up to level 6. A quadtree splits nodes within 3 node widths of the camera, and level 1 skips exactly the columns meshed in full detail (whole 3 × 3 neighbourhood streamed). Each node is cell boxes meshed into merged tops and cliff sides (grass on the top cell) in the ordinary quad format, in cell units, drawn by the terrain pipeline with a per-draw scale. Node edges get skirts down to the node's floor and walls where the outside is higher, which hides cracks between levels and against full detail. The previous node set stays on screen until the new one is built. Not yet: edits in the distance (server-built LOD of modified sections, §11.1), 3D cells, frustum culling, GPU-driven drawing, residency tiers.
   - ~~Frustum culling~~ (done, CPU): section, stud and far-terrain draws are tested against the view frustum's four side planes (a section's box grows by the largest brick, which may overhang it). On a typical view this takes frame rate from ~2000 to ~4900 fps. Not yet: GPU-driven culling and indirect draws.
7. Connection graph, constructs, Rapier.
   - ~~Connection graph and falling~~ (done, before Rapier): `connect` finds edges where a stud meets an anti-stud facing it, straight from the spatial grid; nothing is stored. A placed brick must connect to something (checked on the server, and on the client for the ghost and predictions). Removing a brick runs a bounded search (4096 bricks) from each former neighbour to a natural brick, loading sections as it goes; each component that can't reach one is removed with ordinary `Edit`s and falls as a construct: straight down under gravity, checked plate by plate, and put back into the world with `Edit`s where it lands (x and z unchanged, so its studs line up). Clients draw constructs from `ConstructSpawn`/`ConstructMove`/`ConstructGone`. Anything still falling lands before the server saves on shutdown. Not yet: Rapier rigid bodies (tipping, rotation), joints, construct storage beyond falling.
   - ~~Rapier rigid bodies~~ (done, server): each construct is one dynamic body with a cuboid per occupancy box (1 m = 100 units, gravity 11 m/s² like the player's, 4 substeps per tick, CCD on); world bricks around each body are mirrored as fixed colliders, refreshed every tick. A construct cut loose by a player starts tipping away from them, pivoting about its base. Constructs stay bodies: at rest Rapier puts them to sleep, and only awake bodies get colliders mirrored around them, are stepped and send `ConstructMove` (one last move as they fall asleep). An edit near a sleeping construct wakes it. Constructs are saved with the world (`constructs.bin`: bricks, pivot and pose), so they come back asleep where they lay after a restart, and joining clients get `ConstructSpawn` and their pose. A player sets one back into the world on purpose, with G (`Settle`, within 8 m): turned to the nearest of the 24 orientations, moved onto the stud and plate grid, lifted up to 12 plates if it would overlap, and placed with `Edit`s, each sent as it's made so the versions follow on. Placed bricks that don't connect to an anchor but rest on something get the `RESTING` flag, which anchors like `natural`, so a settled tree can be built on. Flag changes keep the section's version (clients don't see flags). Removing a brick takes the flag off resting bricks on top of it that now rest on nothing, so they fall again; anything set down in mid-air falls again at once. `ConstructSpawn` carries the pivot and `ConstructMove` a full pose; clients glide position and slerp rotation between ticks, and every draw now carries a rotation quaternion. Clients keep each construct's bricks and pose to aim at: building and breaking stop at a construct (it has to be settled first), and E on a seat in one drives it again (`BoardConstruct`). Not yet: joints, building on constructs, walking on them, client-side prediction of constructs.
   - ~~Vehicles~~ (done, first cut: hovercraft): a `seat_2x2` brick (a plate-high front half to sit on, facing -Z, and a four-plate back with two studs). E on a seat sends `Board`; the server gathers the seat and every brick joined to it through the connection graph short of anchors (at most 2048) and lifts them out as a construct the player drives, answering `Riding(Some(Ride))` with the seat's place and facing in the construct's frame. While driven, every physics substep casts a ray down from each bottom corner, and springs (half squeezed at rest, critically damped) hold it about 13 units over whatever is below: ground, water or one-brick steps. All the push goes through the centre of mass, and the body is held level and turned at a set yaw rate (a small lopsided body's tilt corrections otherwise leak into its spin). W/S drive it at up to 8 m/s with a velocity servo, A/D turn it at 1.6 rad/s, sent as `Drive` when the keys change. The client sits the camera 30 units over the seat on the construct's glided pose and turns the view with the vehicle. E again (or disconnecting) sends `Leave`: the vehicle drops off its springs and lands like any construct, snapped back into the world. Not yet: wheels and joints, prediction of the driven vehicle (it lags a tick), passengers, the driver's figure seated.
