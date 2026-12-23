- minecraft-ish game, but building with lego-style bricks instead (so not cubes, but bricks of premade shapes and sizes)
- physical blocks, no floating trees
- some way to turn bricks into other bricks
- factory gameplay loop
- NPCs/mobs
- multiplayer
- realistic look
- create: aeronautics style way to build vehicles
- worldgen: nature, cities
- tech: lego tech style (so bricks with cable in between, axles, etc), metal blocks that slide against each other for contacts, physical redstone-like


## Development

Rust workspace, rendering via [wgpu](https://wgpu.rs): Vulkan on native, WebGPU in the browser.

- `crates/common`: shared game code (world, bricks, simulation, protocol)
- `crates/client`: windowing (winit) and renderer; native binary plus wasm library
- `crates/server`: the server, dedicated and behind singleplayer
- `crates/master`: master server (accounts with passkeys, and the list of public servers)

`nix develop` provides the toolchain and the runtime libraries (Vulkan loader, Wayland, X11).

```sh
cargo run -p superbrick-client   # native client (Vulkan; override with WGPU_BACKEND=...)
cargo run -p superbrick-server   # dedicated server

./web/build.sh                   # browser build into web/pkg (release; pass `dev` for debug)
python3 web/serve.py             # then open http://localhost:8000/play in a WebGPU browser
```

The browser build's threads share memory, which browsers only allow over
HTTPS (or from localhost) and with two headers. With nginx, serving `web/`:

```nginx
location / {
    root /path/to/web;
    include mime.types; # .wasm has to be application/wasm
    add_header Cross-Origin-Opener-Policy same-origin always;
    add_header Cross-Origin-Embedder-Policy require-corp always;
}
```

To check the web client without a GPU or a display, `python3 web/shot.py http://localhost:8000/play /tmp/profile 20 shot.png` runs it in headless Chromium with software WebGPU, prints its console and saves a screenshot.

The game starts at the main menu. Singleplayer lists your worlds: play one (double click, or Enter), make a new one (a name, a seed: a number, any word, or blank for a random one, and its mode: creative or survival), or copy, rename or delete the one selected. Multiplayer lists the servers you've saved or joined and, natively, those on your local network; add one by its address (`host` or `host:port`, port 4433 by default), or look through the public ones. Account, there, signs you in to an account, or sets the name you go by without one. Settings has volume, mouse speed, field of view, fullscreen (also F11), vsync, a frame rate limit and HDR; they're kept in `saves/options.json`. In a browser the tab isn't closed without asking while you play. Fullscreen there (F11, or in the pause menu and Settings) also takes over shortcut keys where the browser lets it (Chrome, Edge and the like, not Firefox or Safari): Control W then sprints forward; hold Escape to leave. Escape while playing pauses: back to the game, to the main menu (the world is saved as you leave), or out to the desktop. For development, `SUPERBRICK_SEED=<n>` (or `?seed=<n>` in the browser) skips the menu and plays the world in folder `seed-<n>`.

In survival ([docs/survival.md](docs/survival.md)) you walk, and build with what you've mined: hold the left button on a brick, and the right tool comes to hand by itself. The numbers over the hotbar are how many of each you have enough for, and E shows all that's in your bag and what a piece takes. Hearts come back after a while without harm.

Client controls: click to capture the mouse, Escape to pause. WASD to fly, Space/Shift for up/down, Control to sprint (or press W twice and hold it), Control and the scroll wheel to change speed. F switches to walking (Space jumps, one-brick ledges are stepped up) and back. On foot, holding Shift crouches: slower and quieter, through gaps three bricks high, never over an edge, and animals let you nearer; B lies down to crawl, through gaps two bricks high, and B or Space gets up again (where there's no room to, as soon as there is). Left click breaks the brick under the crosshair, right click places one against it (hold either to keep going), middle click picks up the shape, colour and turn of the brick under the crosshair (that's how to get the special pieces found out in the world: flowers, palm leaves, cones, domes, crystals, coral, coins and more);1–8 or the scroll wheel pick a hotbar slot (9, or the wheel past the last slot, is the empty hand: no ghost, and clicks neither place nor break, for driving or looking round) and Tab switches to the next page of shapes, Shift Tab to the one before (more bricks and plates, a wide slope and inverted slopes,then electricity, logic, cables, turning parts, propellers and the turntable, and a spring and a drain for water), R rotates, C and X cycle the slot's colour forwards and back: each slot keeps its own colour. Z undoes your last edit and Y redoes it. T or Enter opens the chat: type a line and press Enter to send it, or Escape to cancel. While it's open the mouse is free: select text in what was said or what you type (double click for a word) and copy it with Control C, paste with Control V, and scroll back with the wheel; the up and down arrows bring back what you said before. Chat commands: `/time noon` (or midnight, dawn, dusk, or a fraction of the day) sets the time for everyone (on a server, only ops can), `/weather storm` (or clear, cloudy, rain, snowstorm, sandstorm, firestorm, tornado, hurricane) forces the weather for five minutes and `/weather` says what it is, `/tp x y z` moves you there (metres), `/report what's wrong` tells us: signed in to an account, it sends a screenshot, your words, the world's name or the server's address, its seed, where you are and which way you look, the time of day and the settings to see it again to the master server. The desktop game saves the same in a folder under `reports/` (or `$SUPERBRICK_REPORTS`), signed in or not, `/who` lists who's playing, `/help` lists them.F3 shows where you are, which way you face, the time of day and render stats. F5 switches the view from your eyes to behind you (over your shoulder, further back while driving; you still aim at what's under the crosshair) to in front looking back, and back. M turns sound off and on.Tools are on the last hotbar page (Shift Tab from the first) and under Tools in the inventory (E); taking one in hand says how it works. Three are for climbing: face a wall and hold either mouse button to dig in and hang there, WASD climbs (Control faster) and goes over the top, Space jumps off, and letting go of the button falls; they catch a fall too. Ice picks hold in ice, snow, rock, soil and wood; climbing claws in plain bricks as well, so in most buildings; gecko gloves on anything, glass and metal included, but a little slower. On what a tool doesn't hold in it slips, and says which one would. Grappling hook: right click throws it, up to 30 m; once it's caught, hold right to be pulled in, left to let out rope, WASD to swing, and Space lets go. Glider: right click in the air spreads it, and it banks round after where you look (wider the faster it is, and losing speed by it; the view only gets so far ahead of it); down is faster, and right click or Space folds it. Air that rises takes it up: over volcanoes, hillsides the wind blows on, warm land by day (look for buzzards going round) and growing storm clouds. Compass: the letter at the red mark on top is the way you face, and the number is how high you are over the sea, in metres; both glow in the dark. With a gamepad on foot: left stick moves, right stick looks, A jumps, B crouches or gets up (held, it lies down; flying, it goes down), pressing the left stick hurries, the triggers are the mouse buttons of the tool in hand, and the shoulder buttons go through the hotbar. Loose objects and vehicles are solid to walk into and stand on, and walking into a light one pushes it along; a heavy one won't budge. Bricks that lose their support fall and tumble as loose objects, and stay loose where they come to rest (they're saved like that too); aim at one and press G to set it back into the world, where it can be built on again. To drive, build something around a seat (second hotbar page),aim at the seat and press E: it lifts off, and E gets out, leaving it parked; E on its seat drives it again. E on a bed (under Other in the inventory) has you get up there when you die in a survival world. A vehicle moves only by its own wheels and propellers, turned by motors: to control them,put key sensors aboard (logic page; E on one opens its settings: press or click the key it should read, any letter but E and T, a digit, Space, Shift, Control or an arrow, and its cap shows it) and string fibres from them to the motors' inputs. A motor runs forward while the front half of its side is lit, backward while the red back half is, and stands still with both or neither; with nothing wired, it just runs. Steer wheeled vehicles tank-style, one side against the other. Fibres plug straight into gates, sensors, key sensors and motors; a fibre hub joins fibres to each other or to the end of a light pipe, which lies between the studs. A turntable turns whatever is built on its front round with it, slowly, and sets it back down at a quarter turn when it stops. A spring (blue, with a glass dome) keeps a plate of water on top of it, which runs off and spreads until it's a thin film or fills what it's in; a drain (a dark grate) swallows the water on top of it, so one set in a pool's floor empties the pool. Each runs on its own, or with a light pipe or fibre beside it only while that's on.

### Multiplayer

To play with others on your network, open a world of yours from the pause menu ("Open to LAN"): it shows up in their Multiplayer list by itself, and closes when you leave it. You're its op, and it keeps its bans and allowlist with the world. For a server that's always there:

`cargo run -p superbrick-server -- [--world DIR] [--seed 1] [--port 4433] [--name NAME] [--public|--no-public] [--lan|--no-lan] [--master URL] [--accounts|--offline]` serves a world over WebTransport. The rest is set in `server.toml` in the world folder, written with everything explained the first time. Games on the same network find it by themselves; from elsewhere the port (UDP) has to be reachable.

Players are known by a key their game makes (`saves/player-key`), which they prove they hold when joining, so nobody can pose as someone else even without accounts. Servers have one too (`server-key` in the world folder), and the game notices if another server turns up in the place of one it knows. Keep both files secret. If you copy a world folder to run as another server, leave `server-key` out.

In the server's console, or in the chat as an op (start with `op NAME` in the console): `/op`, `/deop`, `/ops`, `/kick`, `/ban`, `/pardon`, `/bans`, `/ban-ip`, `/pardon-ip`, `/allowlist on|off`, `/allow`, `/disallow`, `/forget`. They're kept in `access.json`; edit it only while the server's stopped. Without accounts a banned player can come back with a new key, so to keep people out use the allowlist.

To skip the menu: natively `SUPERBRICK_CONNECT=https://localhost:4433 cargo run`, in the browser `?connect=https://localhost:4433&hash=<hash>`, with the certificate hash the server prints (also in `cert-hash` in the world folder; it changes every 10 days). Browsers need that hash for servers that aren't public.

With Nix, `nix run .#superbrick-server -- ...` and `nix run .#superbrick-master -- ...` run the two servers without a checkout's toolchain, and `nix build .#superbrick-web` makes the browser build.

The master server: `cargo run -p superbrick-master -- --origin https://HOST [--listen 127.0.0.1:8080] [--data DIR] [--behind-proxy] [--game DIR] [--cdn URL] [--reports DIR] [--no-registration]`. What players `/report` is kept in the data folder's `reports`, or `--reports`: a folder each, 1000 at most. Put a proxy in front of it that serves `https://HOST`, and give `--behind-proxy` if that sets `X-Forwarded-For`. Passkeys are tied to the host for good, so choose one to keep, and back up the data folder. To try it out, `--origin http://localhost:8080 --private-servers` needs no proxy. Build the game with `SUPERBRICK_MASTER=https://HOST` to have it, and its servers, use that one unless told otherwise.

With `--game target/site`, after `web/build.sh` and `web/pack.sh target/site`, it serves the website too: the front page at `/` and the game at `/play`, which is signed in as the website is. The accounts are at `/account`. With `--cdn` browsers get the game's large files (its wasm and sounds) from that URL, for a CDN that fetches `/game/` and `/sounds/` from this website; if it's down they come from here. With `--no-registration` making an account takes an invite: run it with the same arguments and `--invite` (the server can stay up) for a link that's good for one account within 30 days. Those who have an account sign in as ever.

It runs at bricks.doridian.net, from FoxDen/core, which takes a release of this repository as a flake input: `superbrick-master`, with `superbrick-web` as its `--game`, and `superbrick-server` for bricks1.doridian.net. That server's name leads to a private address on the network the master server is on, so the latter lists it only as it's told to: `--own-server bricks1.doridian.net:4433`.

To release: raise `version` in `Cargo.toml`, push, and start the Release workflow on `main`. It builds the browser game, the game for Windows, macOS and Linux (an AppImage), and the servers, all on Linux (`nix develop .#release -c tools/release/build.sh`, which can be run by hand too), and tags the version `v...` with the files in the tag's release. The tag has one commit more than `main`: `release.json`, with the files' hashes, from which the flake at that tag takes the servers and the browser game instead of building them. The website's front page (`web/index.html`) links to them; the browser game is at `/play`.

Singleplayer worlds are saved in folders under `saves` in the working directory (override it with `SUPERBRICK_SAVES`; the released game keeps `saves` and `reports` in `~/.local/share/superbrick`, `%APPDATA%\SuperBrick` or `~/Library/Application Support/SuperBrick`, unless the working directory has them); in the browser, in its origin-private file system. A world's name, seed and the mode it was made with are in `world.txt` in its folder. The servers you know are kept in `saves/servers.json`, and your name and account in `saves/profile.json`.

HDR: on a display that takes it, lava, lamps, the sun and lightning go brighter than white. The HDR button in Settings sets how much brighter (or turns it off); it's kept in `saves/hdr.txt`, and `SUPERBRICK_HDR=<times white>` (1: off) overrides it. A good setting is the display's peak brightness over its SDR brightness, in nits. Linux doesn't say what those are, so it starts at 1.5 there; elsewhere it starts at what the display says it can do. Without HDR the same light is brought within white, with a glow round what's brightest. Screenshots and reports are always SDR.

Native dev aids: `SUPERBRICK_MODE=survival` (`?mode=` in the browser) makes a new world a survival one, `SUPERBRICK_LIGHT=1` starts with light graphics if no settings are kept, `SUPERBRICK_MENU=main|worlds|create|servers|public|join|account|settings|pause` (`?menu=` in the browser) opens that menu, for screenshots (`pause` over the world asked for), `SUPERBRICK_CAMERA="dx,dy,dz,yaw,pitch"` moves the start camera (units from spawn, degrees; `"@x,y,z,yaw,pitch"` puts it there absolutely, as a report gives it), `SUPERBRICK_ACTIONS="P,P,C,P,B"` runs building actions once terrain has loaded (P place, B break, MINE hold the left button to mine, or let it go, E board or leave a seat, G settle what's aimed at, C colour, R rotate, F walk/fly, W wait half a second, 1–8 shape, D debug overlay, HDR the next HDR setting, Z undo, Y redo, T=text chat, V=yaw;pitch turn the camera in degrees, H=key;secs hold a key that long (for driving, or W A S D, Space, Ctrl and Shift on foot), LIE lie down or get up, TOOL=name take a tool in hand (ice_picks, climbing_claws, gecko_gloves, grappling_hook, glider, compass), USE and USE2 press its first and second button or let go again, F5 next view), `SUPERBRICK_DAY=0.8` fixes the time of day (0 midnight, 0.5 noon), and `SUPERBRICK_SCREENSHOT=out.png` saves a frame once everything has settled, then exits (`SUPERBRICK_SCREENSHOT_AFTER=2` takes it that many seconds in instead, loaded or not; `SUPERBRICK_NO_GHOST=1` leaves out the placement preview). `SUPERBRICK_WEATHER=storm` forces the weather (as `/weather` names it; a `tornado` or `hurricane` is by the start camera, or at `SUPERBRICK_WEATHER_AT="x,z"` in units, `SUPERBRICK_WEATHER_AGE=60` seconds after it was asked for), `SUPERBRICK_WEATHER_SECS=42880` stops the weather's clock at that, `SUPERBRICK_MURK=0..1` sets how foggy it is and how low clouds hang, `SUPERBRICK_LIGHTNING=1` has it strike all the time in storms, and `SUPERBRICK_FURY=0..1` sets how angry volcanoes are. Screenshot runs are silent, as is any run with `SUPERBRICK_MUTE=1`. The frame rate follows the display (vsync; with variable refresh, up to its maximum): `SUPERBRICK_VSYNC=0` draws flat out (for measuring), and `SUPERBRICK_FPS=60` caps it lower. `SUPERBRICK_GPU_TIMES=1` logs how long the GPU spends on each render pass, every second. `SUPERBRICK_FRAME_TIMES=1` does the same for each step of a frame on the main thread, and for the jobs on the worker threads.

Tests run natively with `cargo test`. The worldgen determinism test also has to pass in wasm (run under Node):

```sh
cargo test -p superbrick-worldgen --target wasm32-unknown-unknown --lib
cargo run --release -p superbrick-worldgen --example worldgen_stats  # brick counts, sizes, timings
```

The `wasm-bindgen` CLI version must match the `wasm-bindgen` crate version in `Cargo.lock`.

## License

GNU Affero General Public License, version 3 or later: see [LICENSE](LICENSE).
