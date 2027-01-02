# Survival, damage and difficulty

Numbers are first guesses, to be tuned by playing.

## 1. Rules of a world

Each world has its rules (`common/src/rules.rs`): saved with it, sent to players as they join and as they change, set when a world is made and later by its ops (`/rule NAME VALUE`, or World rules in the pause menu), and for a dedicated server in `server.toml` under `[rules]`. The server list says a server's mode, and whether builds can be damaged there. One player may go by another mode than the world's (`/gamemode` or the pause menu, for ops; `server/src/gamemode.rs`): their client is told the rules with that mode in them, and it's kept by their id in `access.json`.

| Rule | Values | New singleplayer world | bricks1 | Redzone |
|---|---|---|---|---|
| `mode` | `creative`, `survival` | asked | survival | survival |
| `breaking` (machines come apart) | `off`, `on` | on | on | on |
| `toughness` (of joints) | 0.25 to 4 | 1 | 1 | 1 |
| `collapse` (builds break under their own weight, §7a) | `off`, `on` | on in survival | off | its owner's to turn on |
| `crashes` (what they damage in the world) | `nothing`, `builds`, `everything` | nothing | nothing | everything |
| `storms` (tornadoes, hurricanes) | `off`, `push`, `damage` | push | push | damage |
| `eruptions` (volcanoes, §7b) | `off`, `spare`, `damage` | spare | spare | its owner's to turn on |
| `seasons` (`common/src/season.rs`) | `off`, `on` | on | on | on |
| `death` | `keep`, `drop` (the bag, where one died) | keep | keep | drop |
| `fighting` (players hurt players) | `off`, `on` | off | off | on |
| `hostiles` (there are foes, §8) | `off`, `on` | on in survival | off | on |
| `danger` (harder further out, [progression.md](progression.md) §1) | `off`, `on` | on in survival | off | its owner's to turn on |
| `ravages` (what foes break) | `nothing`, `builds`, `everything` | nothing | nothing | everything |
| `spectating` (everybody may look on, not only ops) | `off`, `on` | off | on | off |
| `cheers` (others hear of the big goals somebody reaches, [progression.md](progression.md) §3) | `off`, `on` | on | on | on |
| `debris` (small bits that fell or broke off go when nobody has touched them for so long) | `stays`, 1 to 10000 hours | stays | stays | 24 |

The last (`server/src/upkeep.rs`) is only the server's business and isn't sent to players. Debris is what's loose, of up to 12 bricks, without a seat and not tied up: 4 in 10 of the pieces that crashes, felled trees and falling buildings leave. The hours are those the world runs, from when somebody last pushed it or it came loose. Pieces of up to 6 bricks broken off go after two minutes in any case (§6). Whoever wants to keep something small sets it down (G): nothing that's part of the world is ever cleared. Nor is anything bigger, or a vehicle, however long it's been left: far from everyone it costs next to nothing ([tech-design.md](tech-design.md) §6, Away).

A third mode, `spectator`, is only ever a player's own. They fly (and can't do otherwise), through walls too, and look: `send_players` leaves them out for all but other spectators, animals and foes aren't told of them (so none come for them alone either), and the server does nothing they ask of the world (`does_something` in `players.rs`). Ops may always, and with `spectating` everybody for themselves. While it lasts, where they're kept as being stays where they began, and `/gamemode world` puts them back there, as well as they were: it's no way to travel, nor out of being dead. When the rule goes off, or they're no op any more, whoever chose it plays on; whom an op made one stays one until an op says otherwise.

The New world form asks for the mode; it's kept in `world.txt` till the world's first start writes its rules.

Creative stays as it is: flying, everything to build with, no health. A public server is never creative unless its owner says so in so many words. A world saved before there were rules is creative with nothing damaged, as it was.

## 2. The bag

The server keeps it; a client only shows it.

- **Material by colour.** Mining a brick gives its colour, as much as the brick is big (counted in 1 × 1 plates). Building an ordinary piece (bricks, plates, tiles, slopes, round ones) in a colour takes as much of that colour. So a hill of 4 × 8s can be built with as anything, without cutting pieces one by one, and a colour is worth finding: that's the ground for extracting, mixing and dyeing later.
- **Parts by number.** Machinery (electrical, wheels, seats…) is made by hand from materials, by a short recipe each, and comes back whole when taken down. The Make page (`client/src/ui/making.rs`), a tab beside the bag, shows all there is to make: what each takes, how much of it there is, and where to look for the rest. Treasure is found, and is what the better parts take.
- **Room.** The bag holds so much in all, by size. A full one mines but doesn't gather: what doesn't fit is lost.
- **What's held** (glider, hook, climbing tools, compass, flashlight, fishing net and rod, rifles, trowels, cable spools) is a part that's made once, on taking it in hand (`ClientMsg::Make`), and kept.
- **What's caught** (`common/src/pieces/tools.rs`, a part for each kind) can't be made. Those one eats give back one to four hearts (`Kind::mends`) and are gone; nothing's eaten by who isn't hurt.
- **Light.** A torch is a part of one wood, and burns in the hand as long as there's one, though not under water; it's put on floors and walls, and comes back whole. A flashlight is made once (metal, copper and glass, its battery among that) and never runs down. Where a recipe wants wood, any will do.
- **The hotbar** shows how many of each there's enough for. A colour that's new in the bag goes to the first slot that has nothing to build with.
- **Tools** for mining aren't in the bag: everyone always has the basic set, it doesn't wear, and it can't be lost, dropped or given away. Better ones are gear ([progression.md](progression.md) §2): parts that are used by themselves once they're in the bag, and stay there whoever dies.

Each rifle costs 120 metal, 32 copper, 12 glass and 8 gold. The two finishes are made separately. Spare magazines are free. Shooting a brick gives no materials, even when it breaks.

## 3. Mining

Every colour is of a material (`common/src/survival/material.rs`): earth, sand and snow, plants, wood, stone, deep stone, metal, glass and crystal, and plastic, which is every colour nothing in nature has. How long a brick takes is

    seconds = hardness of its material × size^(2/3) ÷ how good the tools are

so a big brick takes longer, but gives more for the time. (Both sides reckon it by `Kit::seconds` in `survival/gear.rs`; the numbers here are for the basic tools.) An earth 2 × 4 takes half a second, a stone one 1.2 s. Parts take 0.4 s whatever their size. The rock of the deep, between the ground and hell, is the hardest there is: four seconds for a 2 × 4 at its top, and six by the time one's down at hell (only where it lies: built again somewhere else it's as at the top). All of it can be mined. Bedrock (what the land has that's black, at the bottom of the world) can't be.

The basic set is a pickaxe (stone, metal, glass, crystal), a shovel (earth, sand, snow), an axe (wood, plants) and a hammer (plastic and parts). The right one comes to hand by itself: nobody loses one, so having to choose would only be another key to press. Others see it at work.

The client says what it starts on (`ClientMsg::Mine`) and asks for the edit when it's through. The server keeps an edit that comes early till it's due, so a short wait on the network doesn't cost a brick, and refuses one that's out of reach, was never started on, or whose player is dead. The last 64 pieces somebody built come down at once, as they were likely put wrong; that's also all that Z undoes, and what it puts back takes its material again.

## 4. Health

Ten hearts, in halves. Lost by falling (over about 4 m, softer into water or with a glider), staying under water too long, lava and fire, being run into by something heavy and fast, animals that hit, storms, foes, and with `fighting` on other players. They come back by themselves after 8 seconds without harm. Whoever joins or gets up again isn't hurt until 3 seconds after they have the land round them (at most 15 in all, however slow their network), unless they hit someone first. Armour takes its share off most harm, but not off falls or drowning. No hunger for now: it would only be a chore until there's farming and cooking to go with it.

Falling, running out of air (20 s) and lava a player's own game says (`ClientMsg::Hurt`), as it's the one that moves them; the rest the server finds by itself.

At none, one gets up by the bed they last used (E on it; `server/src/beds.rs`) if it still stands and there's room, or at the world's spawn, with the tools and all gear, and with the bag or not by `death`. A dropped bag lies there, or on what's under it if that's in the air, only its owner's for 10 minutes, then anyone's who walks up to it.

## 5. What survival takes away

Flying, `/tp` and going through walls. The server minds how fast players get along and up: faster than anything on foot, on a rope or gliding goes, they're put back where they were. Whoever drives has to be by what they drive, and whoever comes back is where they left, whatever their game says first. Walls and the way down aren't looked at. It's there against the plainest cheats, not a copy of the client's movement.

Someone run into by something of more than 30 g that goes over 5 m/s faster than they do is hurt and thrown; whoever's aboard is hurt by a change of course of over 8 m/s. Either way it's half a heart for each metre a second beyond.

## 6. Coming apart

Only the server works this out (`server/src/apart.rs`), and only when something hits. A blow is a body changing course by more than 3 m/s within a step of the physics (120 a second), with something touching it (`physics/blows.rs`): gravity, motors and water never do that. What weighs what is as in physics, where a 2 × 4 brick is 10 g.

- A joint between two pieces holds by the studs they share (an axle counts as 8), times `toughness`: 0.12 N s for each. Pieces themselves don't break in machines.
- What was struck stops at once; everything behind it has to be stopped through the joints. From the furthest piece inwards, each hands what it takes on to those nearer the blow, and a joint that has to pass more than it holds gives way. So a long arm on one plate goes first, and a solid hull stays whole. Each piece counts with how it changed course itself: a knock at a wing's tip turns the rest a little, and that's all the rest has to hold.
- Tyres take the first 4 m/s of a blow that only wheels took: a kerb, or the edge of a plate at speed. So nothing comes off by driving over rough land (`bumps_and_kerbs_break_nothing_off`).
- What's no longer connected becomes constructs of its own: what was struck goes on as it does after the blow, the rest as it went before. Whoever drove stays in their seat, on what's left.
- Pieces of up to 6 bricks are cleared after two minutes, unless someone pushes, drives or sets them down. A machine falls into 12 parts at most, the smallest beyond that are lost; and in a tick only 3000 bricks' joints are worked out.
- With `crashes` on, a blow to the world breaks its bricks from where it fell outwards, by how long each takes to mine: a second's worth takes 6 J. What no longer holds falls, as when it's mined. `builds` spares the land itself (trees and towns stand on it, and aren't spared); `everything` doesn't, except bedrock.
- Players near by are told (`ServerMsg::Crash`), to hear it and see the bits.

The showroom's vehicles, dropped: all whole from 10 m, a wheel or two off from 14 m, more from 20 m. A slab of 2000 bricks falling to pieces takes 11 ms in its worst tick (`how_long_a_big_crash_takes`).

## 7. Storms

- `off`: tornadoes move nothing.
- `push`: they drag along what's loose, and whoever's on foot. Nothing is lifted, boats tug at their ropes but stay tied up, and nothing that's built is touched.
- `damage` (`server/src/tearing.rs`, `gusts.rs`): besides,
  - being out in more than 16 m/s without a roof costs half a heart a second;
  - what's loose near a tornado, vehicles and boats too, is drawn in, lifted, whirled round and thrown (`Physics::whirl`): the more so the less it weighs for its size. In more than 15 m/s boats come off their ropes. A harbour's own boat goes on being its berth's, so there's one there again for whoever comes later, unless it fell to pieces or somebody took it;
  - and storms tear at what stands there, whether players built it or it came with the world: roofs, walls and trees go, in bits of up to 20 bricks that fly off, and what they held falls or is gone as well. This doesn't take `crashes`, but the land itself is spared unless that's `everything`.

The wind pulls by how wide a brick is, and joints hold by their studs. A brick held by all of its studs stays in any hurricane, one held by half of them goes at 18 m/s. Right by a tornado it's sucked at 1.8 times as hard, which takes well held ones too (from 20 m/s), unless `toughness` is 1.8 or more. Loose earth, sand and plants hold less than half as well. So it pays to build well, but not to stand in a tornado's way. The bits are cleared away after 40 seconds. (What moves at once is limited, or the server couldn't keep up: with 60 things about, what's torn off is just gone, and with 80 nothing more is.)

Storms and hurricanes also raise waves as high as real ones on the open sea: 8 and 16 m by a figure's size, which is over 2 and 4 m of the game's. They run up beaches and turn small boats over; behind a headland, in harbours, on lakes and rivers it stays as calm as by the other settings (`worldgen/src/swell.rs`). Their rain gathers in hollows under the open sky, up to three plates deep, and dries up again when it's warm and dry (`server/src/rain.rs`), as does any other water that shallow on bare land that isn't part of a sea, lake or river. Floors, roofs and streets get no puddles, and shallow pools on a laid floor stay.

## 7a. Weight

With `collapse` on, what's built breaks where it bears more than its studs hold (`server/src/strain.rs`). A second after somebody has built or broken something, what hangs together there is looked at: each brick weighs by its size, each stud gives a little as a spring does, and from that follows how hard each is pulled at. One stud holds what 100 bricks of 2 × 4 weigh, times `toughness`. Bricks that each hang on half of the last then reach 32 studs out, a bridge held at both ends more than twice that, and with two layers of bricks across each other much more. Pressing breaks nothing, so towers and walls stand however high. Studs that bear too much give way, the worst first, till the rest holds; what they held falls in one piece, and can be lifted back.

- It isn't looked at again when something falls onto a build, or lands: only when somebody, a foe, a crash or a storm changes it. Nor when the rule is turned on, so what's there stays till it's touched.
- While jobs (plans, fills) run, it waits for them, a minute at most: what's half done may not hold.
- What bricks beside each other press against each other isn't counted, so an arch holds less than a real one.
- Of a build of more than 4096 bricks, the nearest so many count, and those further off are taken to stand.
- Generated land and towns stand by themselves, as ever.
- It costs the tick up to 0.6 ms while a build is gathered (300 bricks of 2 µs). Solving is done on a thread of its own, in 2 to 530 ms for 4000 bricks (`what_strain_costs`; [tech-design.md](tech-design.md) §7.6, A graphics card, has what it took before), and again each time something has given way.

## 7b. Eruptions

- `off`: volcanoes only smoke.
- `spare`: they erupt (fountains, rocks, ash, and lava that runs down and goes cold as rock), but lava that comes within four studs of what's built or parked, or runs into what's been dug, dries up; and rocks do nothing.
- `damage` (`server/src/erupting.rs`): lava burns or melts what it touches that's built, a few bricks at a time, unless it's stone, metal or glass: those hold it off, so a wall or a ditch leads it away. A rock breaks up to 14 bricks where it lands (the land too if `crashes` is `everything`), and costs up to five hearts within 9 studs.

## 8. Foes

Animals never mean harm; foes do, and there are some only where `hostiles` is on, in survival. (In a creative world `/animal rust hound` still calls one up, in hell and on the sky islands too, and it goes for nobody.) What counts is the player's own mode, if they've one (`/gamemode`): whoever is in creative in a survival world is left alone. A world that doesn't say has none. In hell and the sky there are some everywhere; on the land only with the rule `danger`, and where a place's danger isn't 0 ([progression.md](progression.md) §1). They never leave where they belong:

| Foe | Where | Hearts | What it does | How one sees it coming | What it leaves |
|---|---|---|---|---|---|
| Rust hound | Hell, in threes and fours | 4 | Goes round its prey, and two at a time leap: 1½ hearts | Crouches and shakes for 0.6 s | Metal, copper |
| Cinder | Hell, one to three | 3 | Throws embers from the air: 1 heart to all within 5 studs | Its shell opens for 0.8 s; the ember takes 0.6 s or more | Lamp, gold |
| Wrecker | Hell's ruins, by itself | 18 | Brings both arms down: 3 hearts; goes through walls where it may | Arms up for 1.1 s | Much metal and copper, a gold bar |
| Witch, wizard | Sky islands, rare, never in a heavenly city; magic land from danger 3 | 6 | Keeps 6 m off and throws slow stars: 1½ hearts; is elsewhere when one gets near | Wand up for 1.1 s; the star takes 0.6 s or more | Coins, gold, lamp |
| Bramble; tumbleweed where it's dry | The land, in twos and threes | 4½ | Goes round like the bush it looks like, then rolls over where one stood: 1½ hearts | Rattles for 0.7 s; then lies there dizzy for 2 s | Bark (or sand), copper |
| Scarecrow | Fields and meadows, one to three | 6 | Comes only while nobody looks at it, and has its rake down on one's back: 2 hearts | It's nearer every time one looks. Turning round stops it, with its rake up too | Planks, tan, a coin |
| Snowman | Where it's cold, in twos and threes | 5 | Keeps 3 to 5 m off and throws snowballs: 1 heart | Arm back for 0.7 s; after three it needs 4 s to roll new ones | Snow, glass |
| Grin | The dark of the backrooms, in twos and threes | 3½ | Creeps up from behind, then leaps: see below | Teeth and eyes shine in the dark; crouches for 0.7 s | Lamp, glass, 2 coins |
| Wireman | The same, by itself | 10 | Can't see. Goes for whoever it hears: 3 hearts | Arms up for 0.9 s | Much copper, gold, a gold bar, sometimes a heartstone |
| Papercut | The papered rooms and the hotel, lit or dark, by itself | 5 | Comes edge on, slower than one walks, and never stops; cuts: 1½ hearts | A thin upright line, and a rustle; then it unfolds for 0.9 s | Wallpaper, a coin |
| Bath duck | The pools' deep water, lit or dark, by itself | 7 | Turns its face to you and drifts nearer; dives for whoever's in the water, or at its edge, and comes up under them: 2 hearts | Tips over for 0.8 s, then only its eyes show; bubbles for 1.1 s where it comes up | Yellow and orange bricks, 3 coins |
| Snatchbox | The stores, lit or dark, by itself | 3½ | Hurts nobody. Comes nearer while nobody looks, takes a tenth of what you have most of (480 at most) and makes off with it | A carton with eyes in its handles; its lid rattles for 0.8 s | What it took, cardboard, a coin |
| Colossus: mossy, of sandstone, frozen | The land from danger 4, one at a time, rare | 24 | Throws boulders from afar (2½ hearts), stamps near by (3 hearts to all within 1.9 m who are on the ground) | A hill that walks. Boulder up for 1.5 s, foot up for 1.5 s: walk away, or be in the air as it comes down | Much rock, metal and gold, 2 gold bars, coins, a heartstone |

**Grades.** With `danger` on every kind comes stronger, too, the more so the more dangerous it is there:

| | Hearts | Blows | Looks | Leaves |
|---|---|---|---|---|
| Plain | × 1 | × 1 | As it is | As above |
| Hardened | × 1.6 | × 1¼ | Of iron, a tenth larger, a crest of iron spikes | × 1½, 2 coins, sometimes a heartstone |
| Dread | × 2.4 | × 1¾, 5 hearts at most | Black and red, a fifth larger, a gold crown | × 2½, 4 coins, a gold bar, a heartstone in one of two |

A wrecker leaves a heartstone one time in four in any case. A colossus's hide takes half of any blow, but for the 3 seconds it's stuck after a stamp, when what it lives by is laid open: a blow then counts double.

**What one meets on the land:**

| Danger | By day | By night | At once at most | Of ten there are | Hearts lost, by day / by night |
|---|---|---|---|---|---|
| 0 | none | none | 0 | | 0 / 0 |
| 1 | none | 2.8 | 3 | 10 plain | 0 / 52 |
| 2 | none | 3.2 | 4 | 7 plain, 3 hardened | 0 / 99 |
| 3 | 1.7, in woods | 4.7 | 5 | 4 plain, 5 hardened, 1 dread | 103 / 279 |
| 4 | 6 | 6 | 6 | 5 or 6 hardened, 4 or 5 dread; hardly any plain | 360 / 630 |
| 5 | 7.8 | 8 | 8 | 3 hardened, 7 dread | 611 / 699 |

That's how many come to one player in ten minutes in one place, on average of six places in a world (`whom_one_meets` in `server/src/fauna/tests/measures.rs`; it's by chance, so the last column can be half or twice as much another time). They stood still and never hit back, and got their hearts back every second: whoever moves on or hits back loses far less. In 24 such stays at 4 and 5 there were 7 colossi.

**In the backrooms** it's light that counts, for most. Neither grins nor wiremen go where a lamp shines (1.6 m round it, and under it), whether it was there or somebody put it up, and a lamp that's switched off or broken shines for nobody. In the dark some come every 10 to 24 seconds, to somebody in the light every 40 to 80, to wait at its edge; whoever's just come down has 12 seconds.

- A grin stops where a flashlight's beam meets it, and is slower near a torch. While it's looked at it only creeps.
- A wireman hears somebody who runs 15 m off, who walks less far, who crouches less still, and who stands still not at all.

Some there don't mind lamps, each in its own kind of storey. They're rare: whoever's there meets one every two to ten minutes, and not in the first 35 seconds, three at once at most; those who've had nobody to go for in a minute are gone once nobody sees them.

- A papercut gets those who stand about: whoever walks on is rid of it. Edge on a blow does half to it, unfolded (as it cuts, and for 1.3 s after) double. It keeps 2.6 m from a fire, a torch in hand too. Ten minutes of standing still in each of six lit places in papered rooms cost 830 hearts, of hitting back none (`whom_one_meets_in_the_rooms`, in `server/src/fauna/foes/tests/rooms.rs`).
- A bath duck gets nobody who keeps 0.4 m from deep water. Who swims on from the bubbles gets away, and after its leap it's dizzy for 2.7 s. In less than 0.2 m of water it only lies there: let its pool out, or fill it in.
- A snatchbox that's looked at is only a carton, unless it's within 0.9 m. With what it's got it runs slower than you do, and stops for breath every few seconds: beat it and you have it all back. Forty seconds later, and out of sight, it's gone for good, and what it took with it; so it is if the server stops. It takes no parts or tools, and nothing from who has less than 240 of everything.

**For all of them:**

- **Hitting back**: the left button, with a tool in hand or none, 1½ hearts a blow, or more with a sword ([progression.md](progression.md) §2), twice a second. It stops all but the wrecker in what they're about. Those in the air come down to get their breath after three throws, for 4 seconds: that's the time to go for them.
- **Getting away**: a blow comes down where it was aimed, so a step aside does. What's thrown is aimed as it leaves. All are slower than somebody running. Those on the ground can't get at anyone four bricks up. Unseen for 8 seconds, or kept from their prey for 20, they give up and leave it for a while.
- **On the land** most are of the night: they come once it's dark, and at dawn fall to bits, with nothing to be had for it. From danger 3 they're about in dense woods by day too, from 4 everywhere. Towns and calm places are havens: nobody's followed into one.
- **When they come**: at least 20 m from the player they come near, 17 m from any other, only past 27 m in front of them; not in the first 40 seconds there, nor within a minute of building or mining something, nor for a while after some have come or one's been beaten. Never where anybody has built or dug within a column. In hell only out in the open, where they can get about, not in a house. At most 8 round a player (on the land 3, 4, 5, 6 and 8, by danger) and 60 in the world. In hell most are in the ruined cities, elsewhere there one place in seventeen will do. They're gone when nobody's near.
- **What they break** (`ravages`, as `crashes`): a wrecker after somebody behind a wall smashes that, 8 seconds of mining a blow and 14 bricks at most; an ember what takes less than a second. All of them together break at most 40 bricks a second (60 at once, after a quiet while). It goes the way crashes do: what's lost its hold falls, and bedrock stays. With `builds`, as there, the land is spared but not the towns on it. Foes break things only on their way to somebody: where nobody is, nothing happens. A wall that didn't give is left alone for 12 seconds. Bricks crack as the blow falls and give a quarter of a second later; cracks in those beside them show how much of it they got, and close up again.
