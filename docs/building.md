# Building

How much is built at once, kept, and brought in from elsewhere. Numbers are first guesses, to be tuned by playing.

## 1. Works

Whatever puts down more than one piece at a time (a row, a wall, a plan) is a **work**: the client says which bricks (`ClientMsg::Work`, `protocol/works.rs`), and the server lays them a bit at a time (`server/src/works.rs`), as ordinary edits. So there's one place that says what may be done, one kind of undo, and no tick that's long for it.

- **Tasks**: lay, lay and clear what's in the way (creative), take down, and paint.
- **Order**: from what holds, outwards, so that nothing's ever laid that hangs in the air. What has no room, or nothing to hold it, is left out and counted, and the player told.
- **In creative** it goes as fast as ticks allow. **In survival** it takes a trowel in hand, material from the bag, being near (further than hands reach, by the trowel), and time (so many bricks a second, by the trowel). When something's missing it waits, and says what. Taking down gives material as mining does, and takes as long as mining would.
- **Undo** (Z) takes back a whole work, and redo does it again. Pieces someone has changed since stay as they are.
- One player has one work under way and a few waiting. Others see it grow brick by brick.

## 2. Plans

A **plan** (`common/src/plan.rs`) is something built, by itself: a name, its bricks and its cables. It's built into the world, or set down **loose** as a vehicle is. Shapes and colours are saved by name, so a plan is good in later versions; it's a file of its own, kept on the player's computer (in the browser, with their worlds), that can be given to others.

- **Taking one**: what's joined to the brick aimed at, or a box marked by two corners, that can be made bigger and smaller by its sides; the land in it is left out unless asked for.
- **The library** shows each as a small 3D picture, and the chosen one big and turning, with how big it is, how many pieces, and what it takes against what's in the bag. The ready-made vehicles are in it too. Rename, delete, export, import.
- **Setting one down**: a ghost of all of it in the world, where one points; turned, mirrored where its pieces have a mirror image, moved by a stud or a plate at a time, or held in place to walk round. Pieces that have no room are red.

## 3. Tools for builders

- **Drag**: hold the button that places and pull: a row of the piece in hand; by mode a wall, a floor, a box's outline. Its ghost shows it all, with how many and what it takes, before letting go. A single click is one brick, as ever.
- **Stairs**: pulling up or down at a slant steps each piece on by itself; slopes and stair pieces make a roof or a stair.
- **Mirror**: a plane set in the world has all that's built on one side built on the other.
- **Paint and swap**: a brush for colour, and one piece for another of the same size, for one, or all that's joined and alike.

## 4. Real models

LDraw is the open format that programs for real brick models share (`.ldr`, `.mpd`; BrickLink Studio's `.io` is a zip with one in it). A stud is 20 of its units and a plate 8, just twice ours, so what's on the grid comes in exactly. `common/src/ldraw.rs` reads and writes it: pieces by their part numbers, turned by any of the 24 orientations, colours by the nearest we have. What we've no piece for is made of plain ones where it's a box, else left out, and the player's told how many and which. Only part numbers and sizes are ours to have: no files of the LDraw library are in here.
