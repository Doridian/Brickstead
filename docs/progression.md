# Something to play for

For those who play survival to get somewhere. All of it is by the world's rules, and creative knows nothing of it. Numbers are first guesses, to be tuned by playing.

## 1. Further out is harder

A place's **danger** (0 to 5) follows from how far it is from the world's middle, and from its layer: next to nothing by the spawn, more the further one goes, the sky and hell above the land over them. The client says so when one crosses into more. It follows from the place alone (`worldgen`), so everybody's told the same.

- With danger come foes on the land too, at night and in lonely places, none by day near the middle; more at once; and stronger kinds of each, that one can tell by looking at them. What they leave is worth more.
- The rule `danger` (`off`, `on`) turns it off: then foes are only in hell and the sky, as strong everywhere. `hostiles` off is no foes at all, as ever. It never makes anything damage builds: that's `ravages`.
- As for all foes: never near what's built, seen coming, and one can get away.

## 2. Gear

Everyone has the basic tools for good. Better ones are parts (`survival/gear.rs`), made of what's found further out or deeper down, each a step on: faster mining, harder blows, less harm taken. None wears out, and none is needed to build or to get anywhere: they make it quicker and safer. Trowels (building.md §1) are among them.

Four grades of three things. They're made on the Make screen; the best there is of each is used by itself, and others see it in the hand and worn (the server says so, from the bag). All of it is reckoned in `survival/gear.rs`, by both sides: `Kit::of(&bag)`, then `seconds`, `blow`, `blow_to_player` and `through`.

| Grade | Tools mine | A blow, to a foe / a player | Armour takes off | It's made of | Where that is | Had after about |
|---|---|---|---|---|---|---|
| Everyone's | × 1 | 1½ / 1½ hearts | nothing | | | 0 |
| Iron | × 1.5 | 2 / 2 | 20% | metal, copper, wood | iron ore in any cave | 20 minutes |
| Crystal | × 2 | 3 / 2½ | 35% | any crystal, metal, gold | deeper caves, magic woods | 1½ hours |
| Obsidian | × 2.8 | 4½ / 3 | 50% | obsidian, magma, gold, crystal | volcanoes, the deep, hell | 4 hours |
| Heartstone | × 3.5 | 6 / 3½ | 60% | heartstones (9 for all three), obsidian, gold | strong foes far out, and far goals (§3) | 10 hours and more |

The times are a rough reckoning, not measured: 1 rock brick in 55 in a cave's walls is iron ore and 1 in 83 gold, a 2 × 4 of iron ore gives 16 metal and 8 copper, and the iron grade takes 192 metal, so a dozen such bricks. The rest is mostly the way there.

- **Foes** (survival.md §8): a hound takes 3 blows by hand, then 2, 2, 1 and 1 by grade; a witch 4, 3, 2, 2 and 1; a wrecker 12, 9, 6, 4 and 3.
- **Between players** a sword counts for less and armour as much, so a fight between equals lasts as long whatever they have: 7 blows by hand, 8 with all of heartstone.
- **Armour** helps against foes, animals, players, crashes, storms and heat, not against falls or drowning. What's left over of a half heart is kept for the next blow, so small harm isn't lost.
- No grade needs the one before it, and all of them can be had where there are no foes: far goals give enough heartstones (§3).

## 3. Goals

Eight trees of things to do in survival (`common/src/goals.rs`, a table): First steps teaches the game (wood, building, a torch, a bed, iron), then Better gear, Far and wide, Down below, Up above, Building and Machines lead out of it, and Foes is there where `hostiles` is on. None has to be done, nor in order: one further along counts as soon as it's done, and there's no end that closes the game.

- **Noticing.** Whatever sees somebody do something calls `Server::did(i, Feat::…)` (`server/src/goals.rs`), one line, which does nothing in creative or for spectators. Where they are is looked at every two seconds, each player in a tick of their own, with what follows from the seed; places they've been to already aren't looked for. What somebody built doesn't count when mined again.
- **Kept** by goals' names with the bag and hearts in `survival.bin`, so goals can be added and moved. Files from before them are read (`SBL1`). A goal's name is for good.
- **Given** for most: material or parts that help with what comes next. Goals other than Foes give 11 heartstones, and the best gear takes 9: all of it can be had where there are no foes.
- **Told.** A note and a sound for whoever reached it. Of the big ones (hell, a sky island, the last grades of gear…) others hear in the chat, unless the rule `cheers` is off.
- **Seen** on a page beside the bag (J, `client/src/ui/goals.rs`). The next, or one chosen there, stays in view in a corner. A setting has them only told of, or off.
