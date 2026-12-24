# Survival, damage and difficulty

Numbers are first guesses, to be tuned by playing.

## 1. Rules of a world

Each world has its rules (`common/src/rules.rs`): saved with it, sent to players as they join and as they change, set when a world is made and later by its admins (`/rule NAME VALUE`), and for a dedicated server in `server.toml` under `[rules]`. The server list says a server's mode, and whether builds can be damaged there. One player may go by another mode than the world's (`/gamemode`, for ops; `server/src/gamemode.rs`): their client is told the rules with that mode in them, and it's kept by their id in `access.json`.

| Rule | Values | New singleplayer world | bricks1 | Redzone |
|---|---|---|---|---|
| `mode` | `creative`, `survival` | asked | survival | survival |
| `breaking` (machines come apart) | `off`, `on` | on | on | on |
| `toughness` (of joints) | 0.25 to 4 | 1 | 1 | 1 |
| `crashes` (what they damage in the world) | `nothing`, `builds`, `everything` | nothing | nothing | everything |
| `storms` (tornadoes, hurricanes) | `off`, `push`, `damage` | push | push | damage |
| `seasons` (`common/src/season.rs`) | `off`, `on` | on | on | on |
| `death` | `keep`, `drop` (the bag, where one died) | keep | keep | drop |
| `fighting` (players hurt players) | `off`, `on` | off | off | on |

The New world form asks for the mode; it's kept in `world.txt` till the world's first start writes its rules.

Creative stays as it is: flying, everything to build with, no health. A public server is never creative unless its owner says so in so many words. A world saved before there were rules is creative with nothing damaged, as it was.

## 2. The bag

The server keeps it; a client only shows it.

- **Material by colour.** Mining a brick gives its colour, as much as the brick is big (counted in 1 × 1 plates). Building an ordinary piece (bricks, plates, tiles, slopes, round ones) in a colour takes as much of that colour. So a hill of 4 × 8s can be built with as anything, without cutting pieces one by one, and a colour is worth finding: that's the ground for extracting, mixing and dyeing later.
- **Parts by number.** Machinery (electrical, wheels, seats…) is made by hand from materials, by a short recipe each, and comes back whole when taken down. Treasure is found, and is what the better parts take.
- **Room.** The bag holds so much in all, by size. A full one mines but doesn't gather: what doesn't fit is lost.
- **What's held** (glider, hook, climbing tools, compass, flashlight, cable spools) is a part that's made once, on taking it in hand (`ClientMsg::Make`), and kept.
- **Light.** A torch is a part of one wood, and burns in the hand as long as there's one, though not under water; it's put on floors and walls, and comes back whole. A flashlight is made once (metal, copper and glass, its battery among that) and never runs down. Where a recipe wants wood, any will do.
- **The hotbar** shows how many of each there's enough for. A colour that's new in the bag goes to the first slot that has nothing to build with.
- **Tools** for mining aren't in the bag: everyone always has the basic set, it doesn't wear, and it can't be lost, dropped or given away. That's for now: better tools can come as parts.

## 3. Mining

Every colour is of a material (`common/src/survival/material.rs`): earth, sand and snow, plants, wood, stone, deep stone, metal, glass and crystal, and plastic, which is every colour nothing in nature has. How long a brick takes is

    seconds = hardness of its material × size^(2/3)

so a big brick takes longer, but gives more for the time. An earth 2 × 4 takes half a second, a stone one 1.2 s. Parts take 0.4 s whatever their size. Bedrock (what the land has that's black) can't be mined.

The basic set is a pickaxe (stone, metal, glass, crystal), a shovel (earth, sand, snow), an axe (wood, plants) and a hammer (plastic and parts). The right one comes to hand by itself: nobody loses one, so having to choose would only be another key to press. Others see it at work.

The client says what it starts on (`ClientMsg::Mine`) and asks for the edit when it's through. The server keeps an edit that comes early till it's due, so a short wait on the network doesn't cost a brick, and refuses one that's out of reach, was never started on, or whose player is dead. The last 64 pieces somebody built come down at once, as they were likely put wrong; that's also all that Z undoes, and what it puts back takes its material again.

## 4. Health

Ten hearts, in halves. Lost by falling (over about 4 m, softer into water or with a glider), staying under water too long, lava and fire, being run into by something heavy and fast, animals that hit, storms, and with `fighting` on other players. They come back by themselves after 8 seconds without harm. Whoever joins or gets up again isn't hurt until 3 seconds after they have the land round them (at most 15 in all, however slow their network), unless they hit someone first. No hunger for now: it would only be a chore until there's farming and cooking to go with it.

Falling, running out of air (20 s) and lava a player's own game says (`ClientMsg::Hurt`), as it's the one that moves them; the rest the server finds by itself.

At none, one gets up by the bed they last used (E on it; `server/src/beds.rs`) if it still stands and there's room, or at the world's spawn, with the tools, and with the bag or not by `death`. A dropped bag lies there, or on what's under it if that's in the air, only its owner's for 10 minutes, then anyone's who walks up to it.

## 5. What survival takes away

Flying, `/tp` and going through walls. The server minds how fast players get along and up: faster than anything on foot, on a rope or gliding goes, they're put back where they were. Whoever drives has to be by what they drive, and whoever comes back is where they left, whatever their game says first. Walls and the way down aren't looked at. It's there against the plainest cheats, not a copy of the client's movement.

Someone run into by something of more than 30 g that goes over 5 m/s faster than they do is hurt and thrown; whoever's aboard is hurt by a change of course of over 8 m/s. Either way it's half a heart for each metre a second beyond.

## 6. Coming apart

Only the server works this out (`server/src/apart.rs`), and only when something hits. A blow is a body changing course by more than 3 m/s within a step of the physics (120 a second), with something touching it (`physics/blows.rs`): gravity, motors and water never do that. What weighs what is as in physics, where a 2 × 4 brick is 10 g.

- A joint between two pieces holds by the studs they share (an axle counts as 8), times `toughness`: 0.1 N s for each. Pieces themselves don't break in machines.
- What was struck stops at once; everything behind it has to be stopped through the joints. From the furthest piece inwards, each hands what it takes on to those nearer the blow, and a joint that has to pass more than it holds gives way. So a long arm on one plate goes first, and a solid hull stays whole.
- What's no longer connected becomes constructs of its own: what was struck goes on as it does after the blow, the rest as it went before. Whoever drove stays in their seat, on what's left.
- Pieces of up to 6 bricks are cleared after two minutes, unless someone pushes, drives or sets them down. A machine falls into 12 parts at most, the smallest beyond that are lost; and in a tick only 3000 bricks' joints are worked out.
- With `crashes` on, a blow to the world breaks its bricks from where it fell outwards, by how long each takes to mine: a second's worth takes 6 J. What no longer holds falls, as when it's mined. `builds` spares the land itself (trees and towns stand on it, and aren't spared); `everything` doesn't, except bedrock.
- Players near by are told (`ServerMsg::Crash`), to hear it and see the bits.

The showroom's vehicles, dropped: all whole from 5 m, a wheel or two off from 7 m, more from 10 m. A slab of 2000 bricks falling to pieces takes 11 ms in its worst tick (`how_long_a_big_crash_takes`).

## 7. Storms

`off`: tornadoes move nothing. `push`: they drag along what's loose, and whoever's on foot. `damage` (`server/src/tearing.rs`): besides, being out in more than 16 m/s without a roof costs half a heart a second; and as far as `crashes` allows, tornadoes and hurricanes tear at what's topmost here and there. The wind pulls by how wide a brick is, and joints hold by their studs: a brick held by all of its studs stays in any wind there is, one held by half of them goes at 18 m/s. Loose earth, sand and plants hold less than half as well. (With 80 things moving already nothing more comes off, or the server couldn't keep up.) So it pays to build well.
