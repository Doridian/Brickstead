# Something to play for

For those who play survival to get somewhere. All of it is by the world's rules, and creative knows nothing of it. Numbers are first guesses, to be tuned by playing.

## 1. Further out is harder

A place's **danger** (0 to 5) follows from how far it is from the world's middle, and from its layer: next to nothing by the spawn, more the further one goes, the sky and hell above the land over them. The client says so when one crosses into more. It follows from the place alone (`worldgen`), so everybody's told the same.

- With danger come foes on the land too, at night and in lonely places, none by day near the middle; more at once; and stronger kinds of each, that one can tell by looking at them. What they leave is worth more.
- The rule `danger` (`off`, `on`) turns it off: then foes are only in hell and the sky, as strong everywhere. `hostiles` off is no foes at all, as ever. It never makes anything damage builds: that's `ravages`.
- As for all foes: never near what's built, seen coming, and one can get away.

## 2. Gear

Everyone has the basic tools for good. Better ones are parts (`survival/gear.rs`), made of what's found further out or deeper down, each a step on: faster mining, harder blows, less harm taken. None wears out, and none is needed to build or to get anywhere: they make it quicker and safer. Trowels (building.md §1) are among them.

## 3. Goals

A tree of things to do (`common/src/goals.rs`): the first ones teach the game, later ones lead outwards, downwards and up, and into building and machines. The server keeps who has done what and says so when one's done; most give something for it. A screen shows the tree, and what's next can be kept in view. They can be turned off in the settings, and there's no end to it that closes the game.
