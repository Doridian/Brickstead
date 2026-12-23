# Survival, damage and difficulty

Planned; of the order of work (§7), the first step is built, but for showing the rules: worlds have them, and nothing goes by them yet. What's decided is said plainly; numbers are first guesses, to be tuned by playing.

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

Creative stays as it is: flying, everything to build with, no health. A public server is never creative unless its owner says so in so many words. A world saved before there were rules is creative with nothing damaged, as it was.

## 2. The bag

The server keeps it; a client only shows it.

- **Material by colour.** Mining a brick gives its colour, as much as the brick is big (counted in 1 × 1 plates). Building an ordinary piece (bricks, plates, tiles, slopes, round ones) in a colour takes as much of that colour. So a hill of 4 × 8s can be built with as anything, without cutting pieces one by one, and a colour is worth finding: that's the ground for extracting, mixing and dyeing later.
- **Parts by number.** Machinery (electrical, wheels, seats…) is made by hand from materials, by a short recipe each, and comes back whole when taken down. Treasure is found, and is what the better parts take.
- **Room.** The bag holds so much in all, by size. A full one mines but doesn't gather; what doesn't fit is left lying.
- **Tools** aren't in the bag: everyone always has the basic set, it doesn't wear, and it can't be lost, dropped or given away. That's for now: better tools can come as parts.

## 3. Mining

Every colour is of a material: earth, sand and snow, plants, wood, stone, deep stone, metal, glass and crystal, ice, and bedrock, which can't be mined. How long a brick takes is

    seconds = hardness of its material × size^(2/3) / speed of the tool on that material

so a big brick takes longer, but gives more for the time. The basic set is a pickaxe (stone, metal, crystal, ice), a shovel (earth, sand, snow), an axe (wood, plants) and a hammer (takes down what's been built: quick on anything not natural). The right tool is 4 times as fast as a wrong one, and a wrong one still gets there: nobody's ever stuck. An earth 2 × 4 takes about half a second with the shovel, a stone one 1.2 s with the pickaxe.

The client says what it starts mining (`ClientMsg::Mine`) and asks for the edit when it's through; the server takes it only if that long has passed (a little less, for the network), it's within reach, and the bag's owner is alive. Others see and hear it worked on, with cracks.

## 4. Health

Ten hearts, in halves. Lost by falling (over about 4 m, softer into water or with a glider), staying under water too long, lava and fire, being run into by something heavy and fast, animals that already hit, and storms. They come back by themselves after 8 seconds without harm. No hunger for now: it would only be a chore until there's farming and cooking to go with it.

At none, one wakes up at the last bed or the world's spawn, with the tools, and with the bag or not by `death`. A dropped bag lies there as a box only its owner can open for 10 minutes, then anyone.

## 5. What survival takes away

Flying, `/tp` and going through walls. The server now has to mind where players are: it takes a position only if it's no further from the last than walking, falling, gliding, the hook or a vehicle could get them, and puts them back otherwise. It's a check against cheats made with ordinary care, not a full copy of the client's movement.

## 6. Coming apart

Only the server works this out, and only when something hits: Rapier reports contact forces, and nothing's looked at below a threshold no ordinary driving or landing reaches.

- A joint between two pieces holds by the studs they share (and pins, axles and so on by their kind), times `toughness`. Pieces themselves don't break in machines.
- A blow is a force at a point. From there it's passed on through the graph of joints, each piece keeping what its mass takes to be sped up; a joint that has to pass more than it holds gives way. So a long arm on one plate goes first, and a solid hull stays whole.
- What's no longer connected becomes constructs of its own, as when somebody cuts one in two, moving on as they were. A vehicle whose wheel's gone drives without it.
- Pieces under a certain size and nobody's touching are cleared after a while, and at most so many joints are worked out a tick: a big crash comes apart over a few ticks rather than stopping the server.
- With `crashes` on, a blow to the world breaks its bricks by their material's hardness, and what no longer holds falls, as when it's mined. `builds` spares what's natural; `everything` doesn't, except bedrock.

## 7. Order of work

1. Rules: saved, sent, set, shown.
2. Survival: bag, mining, tools, health, dying, movement checks, and the screens for them.
3. Coming apart, then damage to the world.
4. Storms that damage.
5. Both public servers on survival, and Redzone beside bricks1.
