# Brickstead

**A building game in a world made of bricks. Take any of it apart, and build with it.**

### [▶ Play in the browser](https://bricks.doridian.net/play) · [Download](https://bricks.doridian.net/#download) · [Website](https://bricks.doridian.net) · [What's new](https://bricks.doridian.net/changelog)

[![A small town of brick houses among green hills, with a snowy mountain behind it](web/shots/town.webp)](https://bricks.doridian.net)

Every house, tree and mountain is made of bricks, and they have to hold each other up: cut a tower at its foot and it falls.

- **Build** with hundreds of shapes and colours, piece by piece or whole walls and rooms at a time. Keep what you've made as plans, or import LDraw and Studio models.
- **Make machines** from motors, gears, axles and belts, run on solar panels and batteries, and controlled by switches, sensors and logic gates.
- **Drive them**: add wheels, propellers or jet engines and a seat, and drive, fly or sail away.
- **Explore** cities, volcanoes, islands above the clouds and mushroom forests far underground, through seasons, storms and the odd tornado.
- **Survive**, if you like: mine your bricks, make gear, tame animals, and meet worse things the further out you go. Or play in creative and just build.
- **Play together** on public servers, on your local network or on a server of your own.

| | |
|---|---|
| ![Brick towers by a harbour with cranes and a lighthouse](web/shots/city.webp) | ![Hundreds of floating islands under green and violet northern lights](web/shots/islands.webp) |
| ![Giant orange and purple mushrooms beside a glowing lake of lava](web/shots/depths.webp) | ![A red hanging bridge over blue water to a forest in autumn colours](web/shots/bridge.webp) |

## Play

The [browser version](https://bricks.doridian.net/play) is the whole game, with nothing to install. It needs a browser with WebGPU, such as a recent Chrome or Edge, and has touch controls for phones and tablets.

There are [downloads](https://bricks.doridian.net/#download) for Windows, macOS and Linux. You don't need an account to play alone.

New here? [How to play](docs/playing.md) has the controls, building, vehicles and chat commands.

## Run a server

Open a world to your local network from the pause menu, or run a dedicated server that's always there: see [Running a server](docs/servers.md).

## Development

Brickstead is written in Rust and drawn with [wgpu](https://wgpu.rs). With [Nix](https://nixos.org):

```sh
nix develop
cargo run --release -p brickstead-client
```

| Read | For |
|---|---|
| [Development](docs/development.md) | Building, testing, the browser version, and tools for screenshots and measuring |
| [Technical design](docs/tech-design.md) | How it works, and why it's built that way |
| [Survival](docs/survival.md), [progression](docs/progression.md), [building](docs/building.md) | How those parts of the game are designed |
| [Packs](docs/packs.md) | Adding things of your own to a world or server |
| [Releasing](docs/releasing.md) | Making and signing a release |

## License

GNU Affero General Public License, version 3 or later: see [LICENSE](LICENSE).
