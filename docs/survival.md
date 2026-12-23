# Survival, damage and difficulty

Of the order of work (§7), the first two steps are built; machines coming apart (§6), damage to the world and by storms are planned. What's decided is said plainly; numbers are first guesses, to be tuned by playing.

## 1. Rules of a world

Each world has its rules (`common/src/rules.rs`): saved with it, sent to players as they join and as they change, set when a world is made and later by its admins (`/rule NAME VALUE`), and for a dedicated server in `server.toml` under `[rules]`. The server list says a server's mode, and whether builds can be damaged there.

| Rule | Values | New singleplayer world | bricks1 | Redzone |
|---|---|---|---|---|
| `mode` | `creative`, `survival` | asked | survival | survival |
| `breaking` (machines come apart) | `off`, `on` | on | on | on |
| `toughness` (of joints) | 0.25 to 4 | 1 | 1 | 1 |
| `crashes` (what they damage in the world) | `nothing`, `builds`, `everything` | nothing | nothing | everything |
| `storms` (tornadoes, hurricanes) | `off`, `push`, `damage` | push | push | damage |
| `death` | `keep`, `drop` (the bag, where one died) | keep | keep | drop |
| `fighting` (players hurt players) | `off`, `on` | off | off | on |

The New world form asks for the mode; it's kept in `world.txt` till the world's first start writes its rules.

Creative stays as it is: flying, everything to build with, no health. A public server is never creative unless its owner says so in so many words. A world saved before there were rules is creative with nothing damaged, as it was.

## 2. The bag

The server keeps it; a client only shows it.

- **Material by colour.** Mining a brick gives its colour, as much as the brick is big (counted in 1 × 1 plates). Building an ordinary piece (bricks, plates, tiles, slopes, round ones) in a colour takes as much of that colour. So a hill of 4 × 8s can be built with as anything, without cutting pieces one by one, and a colour is worth finding: that's the ground for extracting, mixing and dyeing later.
- **Parts by number.** Machinery (electrical, wheels, seats…) is made by hand from materials, by a short recipe each, and comes back whole when taken down. Treasure is found, and is what the better parts take.
- **Room.** The bag holds so much in all, by size. A full one mines but doesn't gather: what doesn't fit is lost.
- **What's held** (glider, hook, climbing tools, compass, cable spools) is a part that's made once, on taking it in hand (`ClientMsg::Make`), and kept.
- **The hotbar** shows how many of each there's enough for. A colour that's new in the bag goes to the first slot that has nothing to build with.
- **Tools** for mining aren't in the bag: everyone always has the basic set, it doesn't wear, and it can't be lost, dropped or given away. That's for now: better tools can come as parts.

## 3. Mining

Every colour is of a material (`common/src/survival/material.rs`): earth, sand and snow, plants, wood, stone, deep stone, metal, glass and crystal, and plastic, which is every colour nothing in nature has. How long a brick takes is

    seconds = hardness of its material × size^(2/3)

so a big brick takes longer, but gives more for the time. An earth 2 × 4 takes half a second, a stone one 1.2 s. Parts take 0.4 s whatever their size. Bedrock (what the land has that's black) can't be mined.

The basic set is a pickaxe (stone, metal, glass, crystal), a shovel (earth, sand, snow), an axe (wood, plants) and a hammer (plastic and parts). The right one comes to hand by itself: nobody loses one, so having to choose would only be another key to press. Others see it at work.

The client says what it starts on (`ClientMsg::Mine`) and asks for the edit when it's through. The server keeps an edit that comes early till it's due, so a short wait on the network doesn't cost a brick, and refuses one that's out of reach, was never started on, or whose player is dead. The last 64 pieces somebody built come down at once, as they were likely put wrong; that's also all that Z undoes, and what it puts back takes its material again.

## 4. Health

Ten hearts, in halves. Lost by falling (over about 4 m, softer into water or with a glider), staying under water too long, lava and fire, being run into by something heavy and fast, animals that already hit, and storms. They come back by themselves after 8 seconds without harm. No hunger for now: it would only be a chore until there's farming and cooking to go with it.

Falling, running out of air (20 s) and lava a player's own game says (`ClientMsg::Hurt`), as it's the one that moves them; the rest the server finds by itself.

At none, one gets up at the world's spawn (beds are to come), with the tools, and with the bag or not by `death`. A dropped bag lies there, only its owner's for 10 minutes, then anyone's who walks up to it.

## 5. What survival takes away

Flying, `/tp` and going through walls. The server minds how fast players get along and up: faster than anything on foot, on a rope or gliding goes, they're put back where they were. Walls and the way down aren't looked at. It's there against the plainest cheats, not a copy of the client's movement.

## 6. Coming apart

Only the server works this out, and only when something hits: Rapier reports contact forces, and nothing's looked at below a threshold no ordinary driving or landing reaches.

- A joint between two pieces holds by the studs they share (and pins, axles and so on by their kind), times `toughness`. Pieces themselves don't break in machines.
- A blow is a force at a point. From there it's passed on through the graph of joints, each piece keeping what its mass takes to be sped up; a joint that has to pass more than it holds gives way. So a long arm on one plate goes first, and a solid hull stays whole.
- What's no longer connected becomes constructs of its own, as when somebody cuts one in two, moving on as they were. A vehicle whose wheel's gone drives without it.
- Pieces under a certain size and nobody's touching are cleared after a while, and at most so many joints are worked out a tick: a big crash comes apart over a few ticks rather than stopping the server.
- With `crashes` on, a blow to the world breaks its bricks by their material's hardness, and what no longer holds falls, as when it's mined. `builds` spares what's natural; `everything` doesn't, except bedrock.

## 7. Order of work

1. ~~Rules: saved, sent, set, shown.~~
2. ~~Survival: bag, mining, tools, health, dying, movement checks, and the screens for them.~~ (Being hit by something heavy, crashing in a vehicle and storms don't hurt yet.)
3. Coming apart, then damage to the world.
4. Storms that damage.
5. Both public servers on survival, and Redzone beside bricks1.
