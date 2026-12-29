# Building

How much is built at once, kept, and brought in from elsewhere. Numbers are first guesses, to be tuned by playing.

## 1. Works

Whatever puts down more than one piece at a time (a row, a wall, a plan) is a **work**: the client says which bricks (`ClientMsg::Work`, `protocol/works.rs`), and the server lays them a bit at a time (`server/src/works.rs`), as ordinary edits. So there's one place that says what may be done, one kind of undo, and no tick that's long for it.

- **Tasks**: lay, lay and clear what's in the way (creative), take down, paint, and swap one piece for another that fills the same box.
- **Goals** (docs/progression.md §3): in survival what a job lays counts as built, as by hand; painting and swapping don't. Undoing and laying again is too easy to count: as many pieces of a kind as were undone don't count when they're next laid by a job (`count_laid`). A plan (`Work::Plan`) has to finish, and to have laid at least half of itself rather than found it there.
- **Order**: from what holds, outwards, so that nothing's ever laid that hangs in the air: upwards, and what only hangs from something waits for that. What has no room, or nothing to hold it, is left out and counted, and the player told. Taking down goes from the top.
- **In creative** it goes as fast as ticks allow. **In survival** it takes material from the bag, being near, a trowel for more than a few pieces, and time. When something's missing it waits, and says what (`Want`). It tries again by itself, and what doesn't get out of the way for some seconds is gone round. Taking down gives material as mining does, and takes as long as mining would; what one has built oneself comes down at the speed it's laid.
- **Trowels** (`common/src/survival/trowel.rs`) say how far, how fast and how much. The best in the bag comes to hand by itself, as the tools for mining do, so that the piece that's built stays in the hotbar. Bare hands do 16 pieces at 6 a second within arm's reach, which is a short row or a door frame; then 256 at 10 a second within 8 m, 2048 at 20 within 16 m, and all that a job may be at 40 within 32 m.
- **Undo** (Z) takes back a whole work, and redo does it again. Pieces someone has changed since stay as they are. In survival undoing gives back just what was spent, and redoing spends it again; what a work has done is forgotten when its builder leaves. Dying stops what's under way.
- One player has one work under way and up to 32 waiting, 40,000 pieces in all. Others see it grow brick by brick.
- **In a tick** works have 5 ms among all who build, less what looking over the sections changed in the last tick took (`A_TICK`, `TIME`), and what a client says is only put by as it comes. A long run of edits to one section goes out as one message (`ServerMsg::Edits`). As many cables as a plan has (8192; a section keeps 512) take ticks of up to 9 ms, and 16 when five players string as many at once (`as_many_cables_as_a_plan_has_are_strung`).

## 2. Plans

A **plan** (`common/src/plan.rs`) is something built, by itself: a name, its bricks and its cables. It's built into the world, or set down **loose** as a vehicle is. Shapes and colours are saved by name, so a plan is good in later versions; it's a file of its own (`.sbplan`), kept on the player's computer (in the browser, with their worlds), that can be given to others.

- **Taking one**: what's joined to the brick aimed at, or a box marked by two corners, that can be made bigger and smaller by its sides; the land in it is left out unless asked for.
- **The library** shows each as a small 3D picture, and the chosen one big and turning, with how big it is, how many pieces, and what it takes against what's in the bag. The ready-made vehicles are in it too. Rename, delete, export, import.
- **Setting one down**: a ghost of all of it in the world, where one points; turned, mirrored where its pieces have a mirror image, moved by a stud or a plate at a time, or held in place to walk round. Pieces that have no room are red, and those that would have nothing to hold them orange. While it's built, the ghost shows what's still to come.
- **Loose** (`server/src/works/whole.rs`) it's there all at once, on the ground or wherever there's room up to 12 bricks over its ghost. In creative that's at once. In survival it's a work like others: it takes a trowel good for as many pieces, being near enough for that, and as long as laying them would; all it takes has to be in the bag, and the ghost says what's missing. That's only taken when it's set down, after looking again that it's all there and there's room, so stopping, leaving or dying before loses nothing. Its batteries are empty, as those built by hand are. Undoing gives back just what was taken, if it's near and still as it was set down: whole, its batteries as full, nobody in it, tied to nothing. For goals its pieces and the plan count as any plan's do, but not how high it is, as it doesn't stand on anything.

## 3. Tools for builders

What they make is worked out by the client from the first piece and where one looks (`client/src/shaping.rs`), and asked for as one job when the button's let go (`app/shaping.rs`).

- **How to build** is chosen from a panel (N, by touch the button that names it), and always shown by the hotbar: one by one, row, stairs, wall, floor, room, paint, swap. Row is how it starts, as with it a click is still one piece, put down at once and as quick as ever: the rest only begins when one looks away from that piece with the button down. One by one is for whoever would rather have the button go on placing while it's held.
- **Pulling**: the ghost of it all shows with how many pieces it is and what they take against the bag, what has no room in red, and what nothing would hold in orange; those are left out. Rows go whichever of six ways one looks along. The wheel (or Page up and down, by touch buttons) gives more layers: a thicker wall, a higher room, wider stairs. Breaking, or opening anything, leaves it be. The first piece is told to the server as part of the job (`Work::With`), so undoing takes it, too.
- **Stairs** go on by all of the piece but a stud, a layer up or down each, so that each holds on the last. A piece only a stud long can't: under each there's a column then.
- **Walls** of plain bricks and plates are in running bond, with half pieces at their ends, so they hold together where the land under them falls away. Of anything else they're columns.
- **Rooms** have each wall begin at one corner and end short of the next, the other way round in every other course, which bonds them. Pieces as wide as they're long can't be.
- **Mirror** (I): it stands where one looks, along the view, and what's laid on one side goes to the other, single pieces too. What can't be mirrored has no other. It doesn't take down on both sides.
- **Brushes** paint, or swap for the piece in hand what fills the same box: what one goes over with the button held, or all that's joined and alike. The land isn't changed, as what's built stands on it.
- **Limits**: 4096 pieces and 30 m in creative; in survival what the best trowel in the bag does (§1). Bare hands make a short row, so nobody needs a trowel for a wall's next course.
- **Off the frame**: which pieces fit, what they take and their ghost are worked out by a thread, once for each change, and the last one's shown till then. For the most there can be (4096, mirrored), pulling takes up to 1.6 ms of the frame, and finding out which fit 13 to 100 ms of the thread (`the_most_pulled_is_worked_out_in`).

## 4. Real models

LDraw is the open format that programs for real brick models share (`.ldr`, `.mpd`; BrickLink Studio's `.io` is a zip with one in it). A stud is 20 of its units and a plate 8, just twice ours, so what's on the grid comes in exactly. `common/src/ldraw/` reads it into a plan and writes a plan as it. Only part numbers and sizes are ours to have: no files of the LDraw library are in here.

- **Parts** (`parts.rs`) is one table for both ways: a part's number, our shape, how that's turned against theirs and where their origin is in it. A few parts that aren't quite ours are *near*: they come in as the closest shape and go out as it. What isn't in the table is made of plain pieces if its number is that of a plain box, else left out.
- **Places** (`place.rs`): all 24 orientations; an angle or a place a little off is put right, more than that is left out. A mirrored part becomes its mirror image, if there is one. Parts inside each other are left out too, and all of it is counted, by part number, for the player.
- **Colours** (`colours.rs`) are the nearest of ours. See-through ones are glass, which has fewer.
- **A file is nobody's friend**: its size, how deep models are in models, how often they're used and how many pieces come out are limited, and one that's locked (Studio can) is told to be exported as LDraw. Cables and what LDraw has no part for aren't in what's written, and the player's told.
- **Files** (`client/src/files.rs`) are picked with the system's dialog: another program (`zenity` or `kdialog`, PowerShell, `osascript`), as a library would bring GTK or D-Bus along for this one thing. Without one, a file can be dropped on the window (not under Wayland, where the window isn't told), and what's saved goes to a folder `models` beside `saves`. In the browser it's the page's own picker, and a download.

## 5. Pieces that do something

- **Doors** (`shape.rs`, `DOORS`) are two shapes, shut and open, one for the other when used. The frame stays where it is. One doesn't move if a brick or somebody is where it would go, and they're only used in the world, not aboard what's loose.
- **Lamps throw a beam** when they're shut in: put bricks that light doesn't go through on all sides of a lamp but one, and it shines out of that one, far across the land. That's how to give a car headlamps. (Glass doesn't shut it in, and on the open side there must be nothing within two studs.) A brick in the metal colour right behind the lamp is a mirror: the beam goes two and a half times as far. The lamp needs power as always, and a switch turns it off.
- **A lighthouse** has a lamp hood, a mirror that turns: stand a motor on end, on a wire connector with power, put the hood on its axle, and hang a lamp two studs wide into it from above. The generated ones are built just so, with panels on the cap and a battery in the tower: take one apart to see.
- **Studs on the side**, and those of jumper plates, aren't where the grid of whole studs has them. A piece is put on such studs if it fits nowhere as it is (`client/src/build.rs`, `onto_studs`).
