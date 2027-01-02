# Mods

A mod is code in a [pack](packs.md). It runs on the server, hears what players do, and builds, hands things out, moves players and writes in the chat. Nobody who joins has anything to install, and nothing of it runs on their computers.

Three are there to copy from: [`mods/king`](../mods/king/src/lib.rs), a game of King of the Hill, [`mods/tower`](../mods/tower/src/lib.rs), which builds, and [`mods/vault`](../mods/vault/src/lib.rs), where players put things by. Their packs, ready to use, are [`packs/king`](../packs/king), [`packs/tower`](../packs/tower) and [`packs/vault`](../packs/vault).

## Running one

Put its pack where [packs go](packs.md#installing-one). It doesn't run yet: ops are told what it wants to do, and one of them has to let it, with `/mods allow king`. That's for the file as it is: a later version, or another mod by that name, asks again, and so does one whose pack was away.

| | |
|---|---|
| `/mods` | Which there are, and how they're doing |
| `/mods NAME` | What it may do, and how much it keeps |
| `/mods allow NAME` | Let it run |
| `/mods allow NAME always` | And whatever its pack has later, without asking, unless it wants to do more. For one you're writing yourself |
| `/mods stop NAME` | Stop it, until it's allowed again |
| `/mods restart NAME` | Begin anew, also if it's off or pauses |

Players talk to a mod with its pack's name: `/king start`.

**How safe is it?** A mod gets at nothing but the world it's in, and there only at what it has the right to: no files, no network, no addresses of players, nor who they are elsewhere (each mod knows them by numbers of its own). Its own work can't hold the server up, as all mods together have 3 ms of a tick. What it does in the world can, as if players did it: bricks it has come loose fall, water it lets out runs, and one that means to can make ticks take up to 22 ms with that, and single ones longer than the 33 there are (67 was the longest seen, as a house of 2,000 pieces lost the one it stood on). And what it may do it can do badly or meanly, so only allow `build` or `items` to one you trust with your builds. The server's log says each minute how much a mod has changed.

Mods don't run in worlds kept in the browser.

## Writing one

You need [Rust](https://rustup.rs), with `rustup target add wasm32-unknown-unknown`. Copy the folder `mods` of the game's source with one of the three in it, and `crates/mod`, which is what a mod is written with (MIT or Apache 2.0, so yours can have any licence). Then:

```
cd mods && cargo build --release
```

Put `target/wasm32-unknown-unknown/release/NAME.wasm` into the pack's folder, next to a `pack.toml` with

```toml
[mod]
api = 1
server = "king.wasm"
rights = ["players", "chat"]
```

After a change to the file the mod stops, and goes on as the new one ([when that is](packs.md#changing-one)), if you've allowed it `always`. What it kept is there for it. A pack with a mod can't be called like one of the game's commands, nor `server`, `admin` or the like. What it writes in the chat begins with `[mod king]`.

Another language does as well, if it makes WebAssembly: [what's in the file](#without-rust).

### Rights

| | |
|---|---|
| `players` | Hear who joins, leaves, builds and uses things, and ask who's where |
| `build` | Place bricks, and take away any |
| `items` | See what's in bags, put things in and take them out |
| `move` | Move players. Nothing hurts who's moved till they have the land there, for at most 15 seconds, and that only once in two minutes |
| `chat` | Write in the chat. Answers to a mod's own command need no right |
| `show` | Play the pack's sounds, and fire bolts of its things, which do no harm |

Looking at bricks, keeping notes, timers and the log need none.

### What it hears

`Started`, `Tick` (if it asks for it), `Timer`, `Joined`, `Left`, `Placed`, `Broken`, `Used`, `Command`, `Refused` (something it wanted built, given or taken wasn't), `Traded` and `Stopping`. They come in the order they happened, a little late if there's much to do. If over a thousand wait, what players build and use meanwhile is left out; that they come, go and write commands only past two thousand. [`wire.rs`](../crates/mod/src/wire.rs) says what's in each.

### What it does

Questions are answered at once: which bricks are somewhere, who's here, what's in a bag, what it saved. What it wants done is done after the call, in order, and only if the call ends well. It goes through the checks a player's doing goes through: a brick has to fit and hold on to something, players can't be put into rock, and land has to be loaded, which it is round players.

So what it asks is as things were before any of that. `carries` doesn't know of what the same call has already taken out of a bag: if somebody presses a button twice in a tick, both look paid for. **To sell or swap something use `World::trade`**, which looks as it does it: all that's to be paid is taken and all that's for it is given, or neither is. `Traded` or `Refused` says which. `give` and `collect` are also done whole or not at all, and `Refused` if not. If the mod notes what it holds for somebody, it does that with `trade_and_save`: then its note is kept only if the trade's done, and the two agree even if the server's stopped in the midst of it. One that waits for the answer before it does the next for the same player can't lose count: [`mods/vault`](../mods/vault/src/lib.rs) does all this.

In survival nobody gets anything for taking apart what a mod built, as nobody paid for it. A mod that's to hand something out does it with `give`.

`World::save` keeps something with the world, which is written when the world is. Shapes and colours have other numbers after a restart: save their names.

### Limits

| | |
|---|---|
| The file | 2 MB |
| Memory | 64 MB, at most 1.5 MB more at a time, and 256 MB for all mods together |
| Steps | Some 2 million a tick, saved up to 20 million; 200 million in one call |
| Wishes | 4096 and 512 kB a call |
| Bricks placed and taken | 200 a tick |
| Things in a trade | 32 |
| Chat | Two lines a second to everybody, or ten to one, of 500 letters |
| Sounds and bolts | Four a tick |
| `bricks_in` | 64 studs each way, and 8 million cubic units in all: 20 studs each way, say |
| Saved | 1 MB in 4096 pieces of at most 64 kB |
| Timers | 256 |
| Log | 20 lines a minute of 300 letters, with what it says to everybody |

What's over is left out, and the log says so.

### When it goes wrong

If a call panics or never ends, nothing it wished for is done, and the mod begins anew with what it had saved. Ops are told why. For the next ten minutes it hears of one thing at a time, and if it goes wrong over something a player did it doesn't hear that player for ten minutes. If it goes wrong a third time in ten minutes otherwise, it begins again only after a pause: of ten seconds at first, and twice as long each time, up to ten minutes. `/mods restart` ends that.

So whoever finds a way to have a mod go wrong a little later than what they did, by a timer say, can keep it from the others for as long as they go on with it. It's not a way into the server, but find the mistake: the log says what it was.

A mod that's stopped, by an op, a change of its pack or the server's end, has a moment to do what it still has wished for and to hear `Stopping`. If that isn't enough the rest is left out, from the first thing that wasn't done: what it saved after that isn't kept either.

### What there isn't yet

Saying no to what a player's about to do; areas that tell who comes and goes; mods that talk to each other; harm; weather and time; things of its own that a mod hears the use of; anything on players' screens but chat lines. If you need one, [open an issue](https://git.foxden.network/FoxDen/Brickstead/issues).

## Without Rust

A module has to import its memory as `env.memory`, and export `brickstead_hear(n: i32) -> i64`. That's called with the length of what there is to hear, which `events` writes to memory, and gives back where in memory its wishes are: the address in the upper 32 bits, the length in the lower.

What it asks is imported from `brickstead_1`. Each function takes four `i64` and gives one, or -1 if there's no answer. Those that give more than a number take an address and how much room there is, and give how much there would be: if that's more than the room, nothing's written. The functions are listed in [`guest.rs`](../crates/mod/src/guest.rs).

Events and wishes are records one after another: the kind (`u16`), the length of the rest (`u32`), and the fields in order, little-endian with nothing between. Texts and lists have their length (`u32`) first. Kinds that aren't known are passed over, and new fields only come at the end.
