# Development

A Rust workspace, drawn with [wgpu](https://wgpu.rs): Vulkan natively (Metal on macOS), WebGPU in the browser. How it's built and why is in [tech-design.md](tech-design.md), and the rules for changing it are in [AGENTS.md](../AGENTS.md).

| Crate | What's in it |
|---|---|
| `crates/common` | What both sides share: world, bricks, power and logic, protocol |
| `crates/worldgen` | The land, weather and waves, all from the seed |
| `crates/client` | The game: a native program and a wasm library |
| `crates/server` | The server, dedicated and behind singleplayer |
| `crates/hub` | Accounts, the list of public servers and the website |

## Building and running

`nix develop` has the toolchain and the libraries it needs (Vulkan loader, Wayland, X11).

```sh
cargo run -p brickstead-client   # the game (WGPU_BACKEND=... picks another backend)
cargo run -p brickstead-server   # a dedicated server
cargo run --profile fast -p brickstead-client   # to play what you're working on

./web/build.sh                   # the browser build, into web/pkg (`dev` for a debug one)
python3 web/serve.py             # then open http://localhost:8000/play
```

The plain build is slow to play. `--profile fast` is optimised as a release is, but for what takes that minutes each time (`Cargo.toml`), and lands in `target/fast`. Releases and measurements are made with `--release`.

`nix build .#brickstead-web` makes the browser build too. Without Nix, the `wasm-bindgen` program has to be the version of the crate in `Cargo.lock`.

The arguments of the server and the hub are in [servers.md](servers.md).

### Serving the browser build

Its threads share memory, which browsers only allow over HTTPS (or from localhost) and with two headers. `web/serve.py` and the hub send them. With nginx, serving `web/`:

```nginx
location / {
    root /path/to/web;
    include mime.types; # .wasm has to be application/wasm
    add_header Cross-Origin-Opener-Policy same-origin always;
    add_header Cross-Origin-Embedder-Policy require-corp always;
}
```

## Testing

`tools/check.sh` runs all that has to pass before a push; `tools/check.sh quick` leaves out the browser. By themselves:

```sh
cargo test
cargo test -p brickstead-worldgen --target wasm32-unknown-unknown --lib   # worldgen is the same in wasm (needs Node)
cargo run --release -p brickstead-worldgen --example worldgen_stats       # brick counts, sizes, timings
cargo +nightly miri test -p brickstead-server --lib the_room_a_mod       # the `unsafe` in the engine for mods (needs Miri)
tools/wasmi.py                                                            # whether that engine is the newest, without known faults (asks GitHub)
```

## Pictures

`tools/picture.sh OUT.png [W H] [NAME=VALUE…]` takes a picture of the native release build without a window on the screen:

```sh
tools/picture.sh sea.png 1280 720 BRICKSTEAD_SEED=55 BRICKSTEAD_DAY=0.5
```

`tools/wet.py` takes many of places with water at once, built and the land's, and puts them together in sheets; how is at its top.

`web/shot.py` does it for the browser build, in headless Chromium with software WebGPU, so it needs no GPU or display. It prints the console as well:

```sh
python3 web/shot.py http://localhost:8000/play /tmp/profile 20 shot.png
```

## Environment variables

Those that name something with a `?` can be given in the page's address there. `camera`, `actions`, `light`, `who` and `touch` only work on a page from localhost.

**What to start**

| Variable | In the browser | What it does |
|---|---|---|
| `BRICKSTEAD_SEED=<n>` | `?seed=<n>` | Skip the menu and play the world "Seed n", in the folder `seed-<n>`. (If a world of another seed is in that, `seed-<n>-2` and so on) |
| `BRICKSTEAD_WORLD=<folder>` | | Skip the menu and play the world in that folder of the saves, whatever its seed. If it's new, `BRICKSTEAD_SEED` is its seed |
| `BRICKSTEAD_MODE=survival` | `?mode=` | The mode, if that world is new |
| `BRICKSTEAD_CONNECT=https://HOST:PORT` | `?connect=` | Join a server |
| `BRICKSTEAD_KEY=<key>` | `?key=` | The [key](servers.md#keys) it has to have |
| `BRICKSTEAD_PASSWORD=<password>` | | The server's password |
| `BRICKSTEAD_CERT_HASH=<hash>` | `?hash=` | The [certificate](servers.md#joining-without-the-menu) it has to have |
| `BRICKSTEAD_MENU=<name>` | `?menu=` | Open a menu: `main`, `worlds`, `create`, `servers`, `public`, `join`, `account`, `settings`, `graphics`, `keys`, `keys-taken` (a key pressed that something else has), `password`, and, over the world asked for, `pause`, `open`, `mode`, `rules`, `players` |
| `BRICKSTEAD_LIGHT=1` | `?light=1` | Light graphics, if no settings are kept |
| `BRICKSTEAD_SAVES=DIR` | | Where worlds and settings are (`saves` in the working directory) |
| `BRICKSTEAD_PLANS=DIR` | | Where plans are (`plans` beside `saves`) |
| `BRICKSTEAD_MODELS=DIR` | | Where exported models go without a dialog (`models` beside `saves`) |

**What's shown**

| Variable | What it does |
|---|---|
| `BRICKSTEAD_CAMERA="dx,dy,dz,yaw,pitch"` | Move the start camera (units from spawn, and degrees); `"@x,y,z,yaw,pitch"` puts it there absolutely, as reports give it. `?camera=` in the browser |
| `BRICKSTEAD_ACTIONS="P,P,C"` | Do [these](#actions) once the world has loaded. `?actions=` in the browser |
| `BRICKSTEAD_DAY=0.8` | Fix the time of day (0 midnight, 0.5 noon) |
| `BRICKSTEAD_WEATHER=storm` | Force the weather that's drawn. What floats or is blown about keeps to the server's, which `BRICKSTEAD_ACTIONS="T=/weather storm"` changes |
| `BRICKSTEAD_WEATHER_AT="x,z"` | Where a tornado or hurricane is, in units (by the start camera) |
| `BRICKSTEAD_WEATHER_AGE=60` | How many seconds ago it was asked for |
| `BRICKSTEAD_WEATHER_SECS=42880` | Stop the weather's clock there |
| `BRICKSTEAD_MURK=0..1` | How foggy it is, and how low clouds hang |
| `BRICKSTEAD_LIGHTNING=1` | Lightning all the time in storms |
| `BRICKSTEAD_FURY=0..1` | How angry volcanoes are (they smoke and rumble; to have one erupt, `BRICKSTEAD_ACTIONS="T=/weather eruption"`) |
| `BRICKSTEAD_ZOO="act,x,y,z"` | Every kind of animal in rows from there, doing that (a number; 0 stands) |
| `BRICKSTEAD_FOES="wrecker,30"` | Singleplayer: a wall of all sorts before the start camera, and that many foes of that kind who go through it 8 seconds later; with `,me` there's no wall and they go for you (with `BRICKSTEAD_MODE=survival`). Best high up in the air: `BRICKSTEAD_CAMERA="@0,1500,0,-150,-20"`. It changes the world, so not in one you care for |
| `BRICKSTEAD_FLOCKS=1` | Birds overhead all the time (called up with `/animal`, so where you're an op), and bats in every cave |
| `BRICKSTEAD_SEALIFE="x,y,z"` | One of each kind of sea life in rows from there |
| `BRICKSTEAD_INVENTORY=1` | Open the inventory; `=x,y` has the pointer at that pixel, `=x,y,s` it moved down by `s` |
| `BRICKSTEAD_WHO=1` | Hold up the list of who's here. `?who=1` in the browser |
| `BRICKSTEAD_TOUCH=1` | Show the touch controls from the start. `?touch=1` in the browser |
| `BRICKSTEAD_NO_GHOST=1` | Leave out the ghost of what would be placed |
| `BRICKSTEAD_NO_HUD=1` | Leave out what's drawn over the world |
| `BRICKSTEAD_HDR=<times white>` | How bright HDR goes, instead of `saves/hdr.txt` (1 is off) |

**How it runs**

| Variable | What it does |
|---|---|
| `BRICKSTEAD_SCREENSHOT=out.png` | Save a frame, silently, once everything has settled, then exit |
| `BRICKSTEAD_SCREENSHOT_AFTER=2` | Take it that many seconds in instead, loaded or not |
| `BRICKSTEAD_HIDDEN=1280x720` | Draw that big without a window, silently and as fast as it goes (macOS has no Xvfb for `tools/picture.sh`) |
| `BRICKSTEAD_MUTE=1` | No sound |
| `BRICKSTEAD_VSYNC=0` | Draw as fast as it goes |
| `BRICKSTEAD_FPS=60` | Limit the frame rate |

**Measuring**

| Variable | What it does |
|---|---|
| `BRICKSTEAD_GPU_TIMES=1` | Log how long the GPU spends on each render pass, every second, and from the first one's start to the last one's end, which has the copies between them in it |
| `BRICKSTEAD_SHOW_HIDDEN=1` | Draw the sections that others hide as well (`hidden.rs`), to compare |
| `BRICKSTEAD_FRAME_TIMES=1` | The same for each step of a frame on the main thread and for jobs on worker threads, and how many meshes are drawn and uploaded. `?frame_times=1` in the browser |
| `BRICKSTEAD_TICK_TIMES=1` | The same for the steps of a server's tick, every ten seconds (`=60`: every 60): mean, 99% and longest of each; also in singleplayer |

This makes a town to measure in, and prints where to put the camera:

```sh
BRICKSTEAD_SAVES=DIR cargo test --release -p brickstead-server -- --ignored --nocapture town_world
```

`tools/load.py` puts a server under load and says how long each step of its ticks takes, and how busy its threads are. With `BOTS_BYTES=1` it says what a player is sent in a second too, by kind of message. Build both of what it runs first. Bots fly apart, or with `--how home` stay together and build; `--world` has them in a copy of a world such as that town:

```sh
cargo build --release -p brickstead-server --bins --example bots
tools/load.py -p 40
tools/load.py -p 40 --how home --world DIR/seed-2
```

`torn_city_world` in `town_world`'s place makes a city a tornado's been over (seed 154415763), and `glass_world` a greenhouse, an aquarium, a tower of glass and rows of panes (seed 2).

## Actions

`BRICKSTEAD_ACTIONS` takes a list with commas between, done one after another (`crates/client/src/app/dev.rs`).

| Action | What it does |
|---|---|
| `W`, `W=ms` | Wait half a second, or that many milliseconds |
| `SHOT=name` | Take a picture now as well, `name.png` next to `BRICKSTEAD_SCREENSHOT`, and go on |
| `SHOTS=name;8` | Pictures of 8 frames right after each other, `name-0.png` and so on |
| `BITE` | Wait till something's on the hook |
| `P`, `B`, `M` | Place, break, pick |
| `MINE` | Hold the left button to mine, or let it go |
| `1`–`8`, `9` | Choose from the hotbar, or the empty hand |
| `TAB` | Next page of the hotbar |
| `R`, `V` | Turn, tip over |
| `C`, `X` | Next colour, or the one before |
| `Z`, `Y` | Undo, redo |
| `COPY`, `CUT`, `PASTE` | As the keys do |
| `G` | Settle what's aimed at |
| `E` | Board or leave a seat, use a bed, a switch or a door, or greet an animal |
| `F` | Walk or fly |
| `LIE` | Lie down or get up |
| `L` | Flashlight on or off |
| `USE`, `USE2` | Press the held tool's first or second button, or let it go (on a rifle, `USE` aims and `USE2` fires) |
| `STRIKE` | Swing the sword |
| `V=yaw;pitch` | Turn the camera (degrees) |
| `GO=x;y;z;yaw;pitch` | Put the camera there (units and degrees) |
| `H=key;secs` | Hold a key that long: for driving, or W A S D, Space, Ctrl and Shift on foot |
| `F5` | Next view |
| `D` | Debug overlay |
| `HDR` | Next HDR setting |
| `TOUCH` | Show it as by touch |
| `T=text` | Say it in the chat, or run a command |
| `ACT=name` | What the key kept under that name does (`input/bindings.rs`), such as `plans`, `mark`, `hold`, `place` or `nudge_up`. On a rifle `ACT=turn` reloads and `ACT=tip` flips the selector |

Building much at once:

| Action | What it does |
|---|---|
| `RELOAD=way;seconds;rounds` | Keep the rifle that far into reloading, with so many rounds left. Ways: 0 the magazine's taken out by hand, 1 it's dropped, 2 it's flicked out |
| `TOOL=name` | Take a tool in hand: `ice_picks`, `climbing_claws`, `gecko_gloves`, `grappling_hook`, `glider`, `compass`, `trowel`, `rifle`, `rifle_bricked_up`, or what a pack brings, as `blasters:pistol` |
| `WAY=wall` | Choose how to build: `single`, `row`, `stairs`, `wall`, `floor`, `room`, `paint`, `paint+`, `swap`, `swap+` |
| `PULL=yaw;pitch;layers`, `LET` | Press the button that places and look there; let it go |
| `PLAN=name` | Show the ghost of that plan, which `ACT=place` builds |
| `READY=n` | The same for a ready-made vehicle, by number |
| `PIECES=slope_;arch_` | Show the ghost of one of each piece whose name starts so |
| `OPEN=file` | As if that was dropped on the window |

For a picture through the sight use `BRICKSTEAD_ACTIONS=TOOL=rifle,USE,W`. For the gold rifle partway through reloading after a burst use `BRICKSTEAD_ACTIONS=TOOL=rifle_bricked_up,ACT=tip,USE2,W,USE2,ACT=turn,W`.

Menus and screens:

| Action | What it does |
|---|---|
| `INV`, `INV=slopes` | Open or close the inventory; open it at that category |
| `SCROLL` | Scroll it down by ten rows |
| `MENU` | Open or close the pause menu |
| `CLICK=x;y` | Click there in a menu |
| `ENTER` | Press Enter in a menu |
| `TYPE=text` | Type in the library of plans |
| `SEA=name`, `SEA=name;far` | Look at the nearest sea creature called that ("manta"); from so far (units) off |
| `MAKE=name` | Open what can be made, with that chosen; `MAKE=name;` makes it |
| `GOALS=name` | Open the goals, with that chosen |
| `REPORT`, `REPORT=text` | Open the dialog for reports |
| `U`, `ESC` | Open the settings of what's aimed at; close them |
| `K=key`, `L=percent` | Set a key sensor's key and level |
| `M=step;step` | Move the open settings' sliders |
