# Packs

A pack adds things to a world: its own models and sounds, and what they do. Whoever joins gets them from the server, with nothing to install or update. So far packs add things to have in hand that fire bolts, and [mods](mods.md): code that the server runs, once an op lets it.

[`packs/blasters`](../packs/blasters) is one to copy from: two toy blasters.

## Installing one

Put its folder into the folder `packs` in the world's:

```
my-world/
  packs/
    blasters/
      pack.toml
      pistol.model.toml
      sounds/pew_1.ogg
```

A world of your own has it when you open it next, a server when it starts next. The things are in the inventory under Tools, called `blasters:pistol` in commands such as `/give blasters:pistol 1`. (Packs don't work in worlds kept in the browser, which has no folders to put them in. Joining a server with packs from the browser does.)

Take a pack away, and its things stay in bags and hotbars, where they do nothing till it's back.

## Changing one

In a world of your own a change counts as soon as the file's saved, for everybody in it, without joining again. So do changes on a server with `packs_watch = true` in `server.toml`, or else once an op says `/packs reload`. `/packs` lists the packs, and what's wrong with those left out.

Another thing, name or recipe takes a restart. If there's a mistake, ops are told which file and line, and all stays as it was.

## `pack.toml`

The folder's name is the pack's: 1 to 24 of `a-z`, `0-9` and `_`. Words that aren't here are mistakes, so that one that's misspelled is found. A pack has at most 64 sounds and 64 things.

| | |
|---|---|
| `format = 1` | What this page describes |
| `title`, `about`, `version` | For `/packs`. Only `title` has to be there |

### `[sounds]`

`pew = { takes = ["sounds/pew_1.ogg"], loud = 0.5, varies = 0.05, heard = 90 }`

| | |
|---|---|
| `takes` | 1 to 8 Ogg Vorbis files of at most 3 seconds, one of which is played each time |
| `loud` | 0 to 1 |
| `varies` | How much higher or lower it's played by chance, 0 to 0.5 |
| `heard` | How many studs off it's half as loud, 1 to 250 |

### `[held.NAME]`

| | |
|---|---|
| `title` | What it's called in the game, at most 32 letters |
| `model` | Its [model](#models) |
| `hands` | 1, or 2 if the model has a `fore` |
| `recipe` | What it's made with in survival, by [colour](#colours): `{ metal = 24, copper = 8 }`. Without, it can't be made |

### `[held.NAME.fires]`

| | |
|---|---|
| `pace` | How many times a second at most, 0.1 to 12 |
| `auto` | Whether it goes on while the button's held |
| `spread`, `aimed` | How many degrees bolts go off, from the hip and aimed, at most 20 |
| `kick` | How many degrees it throws the view up |
| `sound` | One of `[sounds]` |
| `heat` | `{ shot = 0.12, cools = 0.35, again = 0.3, sound = "steam" }`: each shot adds `shot`, and it loses `cools` a second. At 1 it makes its sound, and fires no more till it's down to `again`. Without, it never gets hot |

### `[held.NAME.fires.bolt]`

| | |
|---|---|
| `speed` | Studs a second, 10 to 2000 |
| `reach` | How many studs it flies, at most 1000 and 5 seconds |
| `long`, `thick` | In studs, at most 10 and 2 |
| `colour` | Crystals and lamps glow |
| `light` | How many studs off it lights things, at most 16; 0 for not at all |

### `[held.NAME.fires.hits]`

| | |
|---|---|
| `players`, `foes` | Half hearts. Players are only hurt where the rules let them fight |
| `bricks` | How hard it hits them, in seconds of mining, at most 10. 0 breaks nothing |
| `pushes` | Whether it pushes loose things |
| `shows` | `"none"`, `"sparks"` or `"burst"` |
| `sound` | One of `[sounds]` |

## Models

A model points along -z, with x to its right and y up. Its lengths are units of its own, 64 at most from the middle, drawn `scale` times as large as the world's (ten of which are a stud, and a brick is 12 high). It has at most 2000 faces.

| | |
|---|---|
| `scale` | 0.05 to 1 |
| `grip`, `fore` | Where the right palm is, and the left one if it takes both |
| `muzzle` | Where bolts leave |
| `sight` | Where one looks along it, aiming |

Then any number of `[[part]]`, each with a `colour` and one of these:

| | |
|---|---|
| `box = [[x, y, z], [x, y, z]]` | Its least and its greatest corner. `cut` takes that much off its upright edges |
| `turned = [[z, radius], …]` | Round about the line of z, like on a lathe. Listed from the back (+z) to the front |
| `tube = [[x, y, z, radius], …]` | Along those points |
| `brick = "round_brick_1x1"` | One of the game's own pieces, with its studs. `at` is where its middle is, `turn` how many degrees it's turned about x, y and z |

`sides` is how many sides `turned` and `tube` have, 12 if it isn't said.

## Colours

The colours are the game's, called as in the inventory with `_` for spaces: `light_grey`, `dark_grey`, `metal`, `gold`, `crystal_ruby`. Glass and crystals are see-through. Materials are colours too, which is how recipes have them.

## Limits

16 packs and 64 things in a world, and 1 MB for all models and sounds together, as they're sent: a second of sound is 12 kB, a model at most 36.
