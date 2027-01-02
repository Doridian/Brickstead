# Changelog

What's new for those who play, or run a server. Versions with only small fixes aren't listed.

## Next

Players and servers have to update together: this version and older ones can't play with each other.

- **Packs**: a world or server can add things of its own, with their models and sounds, and everybody who joins has them without installing anything. So far that's things to hold that fire. Two toy laser blasters come as an example; [how to add and make packs](docs/packs.md).
- **Mods**: packs can have code that the server runs, for games and building of all kinds, in a box of its own where it gets at nothing but the world. It only runs once an op has seen what it wants to do and allows it. King of the Hill, a builder of towers and a vault to put things by come as examples; [how to run and write mods](docs/mods.md).
- **Rails and trains**: straight track, bends, ramps and points to build railways with, which snap on to each other's ends, and wheels to go on them. Anything with those wheels holds to the track: wagons roll downhill by themselves, and with motors, a seat and keys wired to them it's a train you drive like any vehicle. Too fast round a tight bend it jumps the rails. E throws points.
- **A minecart and a wagon** are among the ready vehicles. Couplers on their ends hold on to each other when they meet, so you can pull a whole train.
- **Railways between cities**: some bigger cities are joined by a track over bridges and through tunnels, with a station at each end and a minecart waiting to be driven to the other. They come to worlds you have as well: what's been changed there stays as it is, so a track may stop at it.
- **Worlds' folders are named after them**: "My Castle" is kept in `my-castle`, and in the downloaded game renaming a world renames its folder. Those you have stay where they are till you rename them. A server started with `--seed` but no `--world` keeps its world in `worlds/world`, or `world-2` and so on for other seeds. One it has in `worlds/seed-…` is still found there.
- **Volcanoes erupt** now and then. Five minutes before, one rumbles and smokes more; then it throws up fountains of lava and glowing rocks, ash falls round it and down the wind, and lava creeps down its sides in thick glowing tongues, with a dark crust where it slows down, and goes cold as rock that stays, glowing in its cracks for a while yet. It's seen from far away. `/find volcano` leads to the nearest and says when it erupts next, and there's a goal for having seen it. Lava keeps away from what you've built, in the worlds you have too; with the rule `eruptions` at `damage` it burns what isn't stone, metal or glass, and rocks break builds and hurt. At `off` volcanoes only smoke. Ops can wake one with `/weather eruption`.
- **Brooks and waterfalls hold still**: water running thin down steps or off a ledge no longer flickers, breaks up into dry patches or stands up in spikes, and has no black edges in caves. Where it runs off an edge you see the land through it, not a deep blue strip, and none of it shows under a floor of plates. A brook coming down its steps no longer starts to spill when somebody builds in it. A thin fall is one fall rather than bits that blink on and off, and waterfalls are white from afar as well, the land's and yours. At night they're as dark as what's round them. A boat lying in a dry dock floats up when you let the water in. An indoor pool is as dark under water as its hall is. From under water, a pool that moves has no slits in its surface any more, and the foam where a fall comes in shows from below too. Coming up for air you no longer see dry land in the colours of the deep for a moment.
- **Real water in slides**: what runs down them is water like any other, and no longer painted on. Those in the backrooms' pools are fed by springs at the top, and run by the time you get to them; give your own one too, as they're dry without. Dam it and the slide runs dry. In the funnel it goes round and round before it drops. The pipes have the slide's colour all over, and no faces missing at their ends. Where you've changed something round a slide in a world you have, there's no spring, and it's dry.
- **Long straight slides**: most slides in the backrooms' pools are long straight tunnels that go through walls and from hall to hall, some of them steep, with a bend, a stretch of glass or one open on top, and with two or three lanes side by side to race down. They end in a pool, a few by way of a funnel. In worlds you have, they come to the pools as well, but what's been changed there stays as it is, so one may stop at it. There are four new pieces to build your own with: a steep one, a long one, and two that sway to the side.
- **Water keeps its speed**: it shoots on over level ground, turns along walls and goes round in a bowl as a whirlpool, one you build of plain bricks too, and takes what floats in it along. Where it runs fast you see which way, and thin water on slopes is a smooth sheet instead of blocks.
- **Water dries up** where it has run off: stairs, slides and floors no longer stay wet for ever once nothing feeds them. Puddles stay.
- **A lot of glass** one behind the other, as in a long row of panes, slows the game down far less.
- **Water under lamps** shows its ripples, and which way it runs, where there's no sky to reflect.
- **Pools without a bottom**: some in the backrooms go down further than you can see.
- **Builds that are too heavy give way sooner**, where the rule `collapse` is on: long arms took up to many seconds to fall, and a very long one that was several bricks thick never did.
- **Servers keep up better in towns**: windmills, cranes and the like take far less work and a good deal less to send, wired lamps and machines less too, and a server no longer stalls for a moment when the first player comes to a place full of them. With many players about it sends each a third of what it did, so on a slow or bad connection what you do in a busy town shows at once, where it could take seconds.
- **Land appears sooner** when you join a world or fly fast, by about a quarter, and the downloaded game and servers take less memory.
- **Servers with many players flying about** answer at once when somebody builds, and no longer stall for it.
- **Light comes through gaps**: behind a slot a brick high it's no longer pitch black.
- **Faster pictures**: a frame takes the graphics card about a sixth less time at high resolutions, and up to a third less in a town with water behind its houses and lamps on its vehicles.
- **Servers that send far too much**, by mistake or on purpose, are left before they fill the computer's memory, and the game tells you why. Your own worlds may be as big as you like.
- **Smoother where things come loose**: joining a town full of vehicles, or a building that falls apart beside you, no longer holds the picture up for a moment.
- **In the browser, much noise at once** is only loud and no longer rattles, as in the downloaded game.
- **Fixed: loose things slid off turntables**, or were flung off what one lifts or swings round. They ride along.
- **Fixed: streams in caves seemed to run the wrong way**, that of the river over them.
- **Fixed: joining could fail without saying why**: in the browser you might not be asked for a server's password, or not hear why you were kicked. And a server too busy to let you in says so, where it said "not connected".

## 0.5.4 (2026-12-31)

Players and servers have to update together: this version and older ones can't play with each other.

- **What you build shows from afar**: towers, towns, bridges and pits are seen as far as the land is, in their own shape and colours, with their lamps at night. So is what storms and foes have left of them, and water let in or drained. Changes show within seconds while you look on from another hill, and worlds you already have show it all too.
- **Closed water slides**: round pipes, slopes, bends and a funnel to build with, water running down them. Walk in and it takes you, up the walls in the bends and round and round the funnel till you drop through. The backrooms' pools have some that go down a floor.
- **Mountains cast shadows**: valleys lie in the shade in the morning and evening, and a tall tower of yours shades the land behind it. By night the moon does, when there's enough of it.
- **Mountains look worn by water**: spurs and ravines branch down their sides, and valleys lie open between them. In worlds you already have, mountains you haven't touched change too, with the roads, tunnels and rivers among them; what's round your builds stays as it was, so there may be a step where old land meets new.
- **Eyes that adapt**: a cave is black for a moment when you come in from the sun, and daylight dazzles as you come out. How dark nights are stays the same.
- **Brightness** is a new setting, for bright rooms and dark ones.
- **Smooth edges**: bricks, trees and the skyline have no more stair steps. And if you have the world drawn smaller than your window to be faster, it looks sharper. Menus and text stay as crisp as they were; there's a setting to turn it off.
- **Builds can collapse**: in new survival worlds, what juts out too far with nothing under it breaks off a second later. A single row of bricks reaches some 30 studs, a bridge held at both ends more than twice that, and towers stand however high. It's the rule `collapse` (World rules, or `/rule collapse on`): off in creative and in the worlds you have, and `toughness` says how much is too much.
- **What's very bright glows**: lava, lamps and the sun light up the air round them. They were meant to all along.
- **Lamps light the land round them from afar**: a runway, a street or your own porch is lit from as far off as you see it, instead of lighting up as you come near.
- **Trees keep their shape from afar**: they're made of their real tiers, birches with pale trunks and firs with snow on them, so a wood no longer changes as you walk towards it.
- **Bricks have rounded edges** that catch the light.
- **Tornadoes throw up what they stand on**: spray over water, snow and ice where that lies, and dust in the colour of the ground.
- **City buildings are for going into**: stairs lead to every storey, offices, shops and homes are furnished, and most buildings are larger. Here and there a skybridge joins two towers. In worlds you have, cities change too, but not right where you've built or broken something, so an old house may meet a new one there.
- **Water runs like a river**: let one into a cave or a channel and it rushes off down it, as fast for a wide one as for a narrow one, where it used to creep. It comes with a white front, spray and a roar, rises and falls smoothly instead of in steps, and carries off whoever swims in it, boats and loose bricks. Rivers carry swimmers along too.
- **A boat's hold is dry to walk in**, below the waterline as well.
- **Fixed: running water near you looked as it does from afar**, flat and not to be seen through.
- **Softer, truer shade** in corners and round studs: thin things such as railings and grass no longer darken what's behind them.

## 0.5.3 (2026-12-31)

- **Water you let out looks like water**: a fall is one sheet from top to bottom instead of a stack of white slices, and a trickle that falls can be seen. Where it runs, its waves go the way it runs, faster where it's steeper.
- **Boats are dry inside**: the sea no longer shows through the floor of one that lies low in it. One with a hole in its side is as wet as you would think.
- **Fixed: water that stopped in mid-air** at the edge of what had been loaded, and stayed there.
- **Fixed: a lighthouse's beam** began in the air beside it. It comes from the lamp, through the window.
- **F3 says how the server's ticks go** in a world of yours: how long they take, the longest, and what takes most of them.
- **Nights are darker, and go by the moon**: by a full one you see your way, without one you want a light. What's dimly lit loses some of its colour, and what's in lamplight keeps it.

## 0.5.2 (2026-12-31)

Players and servers have to update together: this version and older ones can't play with each other.

- **Two brick rifles** are under Tools, Superbrick Arms in white and Bricked Up Arms in gold. Both have satin black metalwork, a studded rail and a curved magazine. Aim through a 2× or 4× red dot scope that magnifies only what's in its glass, turn the selector from SEMI to GIGGLE for automatic fire or to SAFE and watch the rounds disappear from the narrow magazine window as you shoot. Shots break bricks and hurt foes.
- **Text fields work as they do elsewhere**: click or drag to select, two clicks pick a word and three all of it, and copy, cut and paste with the usual keys, in every menu, in the plans and in the chat. Shift Tab goes back a field, and Shift Enter starts a new line in a report.
- **The menus are made of bricks**: buttons have studs, and a colour for what they do: green goes on, grey goes back and red does away with something. Every screen is on a plate, so it can be read over a bright sky too.
- **Fewer commands for running a server**: `/ops`, `/allowlist` and `/bans` each say who's on the list, and change it with `add NAME` and `remove NAME`. They take the place of `/op`, `/deop`, `/allow`, `/disallow`, `/ban`, `/pardon`, `/ban-ip` and `/pardon-ip`. `/help` is short, and `/help bans` says more about one. All of it is in the pause menu too, under Players.
- **Servers can have a password**, set in `server.toml`, or as you open a world of yours. Your game asks for it once and remembers it. With the allowlist on nobody's asked: those on the list get in, and others don't.
- **Open a world to the internet**, not only to your network: "Open to others" in the pause menu. The game asks your router to let your friends in, and has a link for you to send them: they open it to play in the browser, or put it in Add server. A server you run at home can keep its port. It takes a password, as anyone can knock.
- **Doors open over a floor**: a door's sill is a plate high, so it swings over plates or tiles laid level with it. That's also what kept every door in castles shut.
- **Wolves howl in many ways**: low, short, with a voice that breaks, after a bark or two, or as young ones do, and a pack doesn't repeat itself.
- **Lava hardens in water**, with a hiss and a cloud of steam: a lava lake gets a crust of obsidian, and lava that has run somewhere turns to basalt. A storm's rain does it too, in worlds where storms do damage. The sky islands' aether turns to crystal or ice. What the land has by itself stays as it is until somebody lets one run into the other.
- **Breakers in the backrooms sound right**: you hear the lever at the box, whatever it's for, and lights that come back do so with a clunk and a hum instead of a crash.
- **Fixed: dark stripes** on the tubes under bricks.
- **Servers can be watched with Prometheus or OpenTelemetry**: `metrics = "127.0.0.1:9433"` in `server.toml`, or `--metrics`, serves how long ticks take, how many play, how saving goes and more. It's off unless you ask for it, and says nothing of who plays.

## 0.5.1 (2026-12-30)

- **I opens the inventory**, and E only uses what you look at. The mirror is on U in place of I. Keys you've chosen yourself stay as they are.
- **The inventory is easier to look at**: pick a category on the left, and its pieces are shown bigger, by themselves. Everything, at the end of the list, has all of them at once, and the colours are always there.
- **An action can have more than one key**: pick it in Settings, Keys, and press Add key. Chat's second key is one of its own that way.

## 0.5.0 (2026-12-30)

Players and servers have to update together: this version and older ones can't play with each other.

- **There's space over the sky islands**: things weigh less and less up there, until you, your vehicles and whatever's loose just drift. The sky's black, with stars by day too, and rocks full of ore, metal and crystal float about, worth the trip in survival.
- **There are backrooms under hell**, and they go down without end: yellow rooms, pools, car parks, pipes, hotels and stores, storey under storey. Look for a small yellow house in hell, or ask `/find backrooms`. Stay in the light: two new foes keep to the dark there, in worlds that have foes. The picture's that of an old video tape, which the settings can turn down or off.
- **The backrooms' pools** are big halls with slides, small rooms, and long canals under round ceilings that you wade through. The floors are wet, and water drips from the ceiling. The slides' yellow is a colour of its own to build with: whatever slope you make of it takes you down.
- **The backrooms' boiler rooms** have boilers with a fire in them, tanks, machines, and pipes everywhere that knock and let off steam. The car parks have the cities' cars, and rooms for the janitor and the machines. Every kind of storey sounds different.
- **The yellow rooms are stranger**: there are big halls, some of them two floors high with a gallery, and walls, doorways and pillars that stand about for no reason. Offices and hotel rooms are furnished, with desks, sofas, beds and wardrobes.
- **The backrooms' lights hang on breakers**, in boxes in walls and pillars where nobody would look for them. There are few, and each has many rooms on it. Switch one off and the lights go out: round you, somewhere else, or a floor away. Hit one that's on and it blows up, and they stay out till there's a new one in its place. What lives in the dark down there likes that.
- **Hell is much nearer**: there's less than half as much rock over it, so digging, climbing or flying there takes less than half as long. The backrooms are further under it than they were, down a longer stair. **Worlds from before keep what's near the ground, but what you built in the deep rock or in hell is now in the wrong place**, shut in rock or down among the backrooms: fetch what you need before you update.
- **The backrooms have carpet** that looks and sounds like it, rooms with low and high ceilings and steps in the floor, and furniture that's where it shouldn't be: in the floor, in the wall, or up on the ceiling. The lights hum as real ones do.
- **You can hear where a sound comes from**: it stays where it is as you turn, the ear that's further off hears it softer and duller, and what's behind you sounds duller than what's ahead.
- **Foxes sound like foxes**: a low, hoarse bark, and at night now and then a scream.
- **Doors swing** open and shut, and you hear them, also when somebody else uses them.
- **Birds are heard where there are some**: no more hawks, crows and gulls calling from nowhere, and flocks passing over chatter less.
- **Airports**: some airfields, most of them near cities, have two runways, two hangars with a jet in each, a tower and a terminal. All runways are longer than they were.
- **A new jet**: it has a pointed nose, a cockpit, wings swept back and a tail, needs less room to take off and land, and holds together better.
- **Vehicles don't fall apart over a bump**: tyres take what rough ground, kerbs and stones give them, joints hold a little better, and a knock at a wing's tip no longer shakes the whole plane to pieces. A real crash still breaks things.
- **From behind, all of what you drive is in view**, however big it is (F5 changes the view). The game says so when you first get in.
- **Animals sleep curled up or on their sides**, not all in the same way, and have more games: they box on their hind legs, chase their own tails and hop for joy. Pets play by themselves, too.
- **Fixed: bears that stood threatening you** without end, and animals that turned black lying down.
- **Fixed: hard white patches** on still water that isn't quite level.
- **Fixed: strips of light in dark rooms** along a wall with a lit room behind it.
- **Lamps throw beams**: shut a lamp in with bricks on all sides but one, and its light goes out there in a beam that lights what it falls on, at night and in thick weather. Give your car headlamps, or a building a searchlight; a brick in the metal colour behind the lamp throws the beam further. The hovercraft and the buggy have headlamps built so: L turns them on and off.
- **Vehicles run on power alone**: lamps aboard need it, light only when they're switched on, and stay on after you get out until the battery is flat. Nothing floats on air for free any more, and helicopters use power even when they only hang there. Some vehicles you've built may need changing: lamps need a battery, and what used to hover needs wheels, a fan or water under it.
- **Real hovercraft**: a propeller standing over a hole in the floor blows air under it, and skirts (two new pieces) keep it in. How much it carries depends on the fan, the size of the floor and the holes. It slides with next to no grip, and without power it settles or floats. The ready-made one is built so.
- **Boats with propellers**: put a battery, a motor and a propeller on anything that floats and drive it, forwards and back. A propeller under water pushes harder. There's a boat ready to go in the inventory.
- **Driving goes by the ground and the weather**: roads and grass are slippery in the rain, and earth turns to mud that slows you down. So do sand, snow and deep water, and if you take a puddle too fast you slide. Wheels throw up spray, mud or dust. A roof keeps the ground dry.
- **Lighthouses are real ones**, built of just that: a lamp, and round it a hood with a mirror, turned by a motor (the lamp hood is among the electrical pieces). The beam sweeps over land, sea and houses and lights them. They have a gallery with a railing, too, and no two are close together any more, where one city could have eight.
- **Everybody sees what you do to a beam, from however far away**: a lighthouse you break or switch off is dark from across the sea, and one you build shines there.
- **Cargo ships in ports float**, tied to their pier with ropes, as the small boats do. Untie one and it's yours. In places where somebody has built already, the old ones stay as they are.
- **Ice is slippery**: on foot it takes a moment to get going and to stop, wheels spin, and what you push slides on.
- **Tornadoes do what they look like**: where storms damage, they tear roofs, walls and trees off along their way, in cities nobody has touched as well, and lift and throw boats, vehicles and whatever else is loose. Heavy things get less far.
- **Storms that damage break builds by themselves**: the rule `storms` at `damage` is enough, where it took `crashes` as well before. If your world or server has it so and builds should be safe, set it to `push`. The land itself is only torn up with `crashes` at `everything`. Send for a tornado where storms break nothing, and the game says so.
- For server owners: a tornado no longer holds the server up.
- **The downloaded game shows its window at once**, with a bar of bricks for how far loading is, and is ready sooner: most of all the first time, and after an update of the game or the graphics driver. Coming into a world shows how far it is, too.
- **Fixed: black bricks** in cliffs and other rock, where long bricks reached a bit further than their light did.
- **Storm clouds hide the stars.** With a little snow in the air every cloud was see-through.
- **Tornadoes are dense down to the ground**, with thick dust about their foot.
- **The end of a dark tunnel is dark.** It glowed in the colour of the fog.
- **The sea is alive**: shoals of fish turn together, scatter from swimmers, boats and sharks, and close up again. There are reef fish, tuna, jellyfish that glow at night, mantas, stingrays, turtles, now and then a shark, and on the bottom octopuses, garden eels, seahorses, crabs and starfish. What lives where goes by how warm and deep the water is, and by the time of day; rivers and lakes have minnows and perch.
- **Fishing**: everyone sees the same fish now, and you can do something about them. Swim up to them with a fishing net, or cast a rod from the shore or a boat and pull it in when the float goes under; crabs, starfish and seahorses you pick up by hand. What you catch is in your bag: eat it when you're hurt, or let it go in a pond or a tank of yours, where it stays. A shoal that's fished gets smaller, and grows back in time.
- **Feed the fish** (E with nothing in hand) and they come to you. Turtles and octopuses can be won over like other animals, and you can hold on to a manta or a turtle and be taken along. In survival, mind the jellyfish, the stingrays and the shark.
- **Herds are herds**: reindeer go in herds of up to thirty, deer have more company, and there are more songbirds, bees, butterflies and moths together. They graze, drink, sleep and run as one, with fawns by their mothers.
- **Everybody sees the same birds pass over**: starlings, geese and gulls. Before, each player had their own.
- **Crabs on the beach** can be picked up, like those in the water.
- **Storms at sea**: where storms do damage (the rule `storms`), they raise waves as high as real ones on the open sea, and hurricanes twice as high as storms. Harbours, bays, lakes and rivers stay sheltered.
- **Ponds**: where storms do damage, their rain fills hollows in the land up to three plates deep. The water runs off if you dig beside it, and dries up in warm, dry weather, as does other shallow water in the open on bare land. Rain leaves no puddles on what's built, and pools with a floor of bricks you laid, or deeper than three plates, stay.
- **Castles are worth the trip**: no two are alike, and the biggest are more than twice as wide as before. They have round, square or eight-sided towers, gates with a portcullis, some have a moat and bridges, and big ones a second wall with the keep behind it. Within are a hall, a chapel, barracks, stables, a smithy, houses, market stalls and gardens. You can go into all of it, climb the towers and walk along the walls, and there's treasure in the keep. One in eight is a ruin. In worlds you have, castles are rebuilt too, but for parts where something has been changed.
- **Water where you want it**: water pumps, pipes, hoses, valves and tanks. Put a mouth in the sea or a lake and another in a box of glass, a pump between them, and the box fills evenly, to swim or keep fish in. Turn the pump round to empty it again. Tanks show how full they are. Pumps need power, and switches and logic work them. Look at one to see what it's up to, or what's missing. They're among the electrical pieces and on the ninth page of the hotbar; in survival they're made of metal, copper and glass.
- **Foes' blows can be seen and heard**: bricks they're breaking crack and shed chips before they burst, so you see where one's coming through. Bites, claws, clubs and what's thrown each hit in a way of their own, on you, on other players and on what you ride in, and the ground shakes under the big ones.
- **Airfields are rare, and far from each other**: there's about one in a square kilometre, more of them near cities. Each has a jet in its hangar, ready to fly: get in and it's yours. In worlds you have, most airfields become villages, but for parts where something has been changed.
- **The sky islands sound of wind**, where there was a loud hum. And before a tornado the wind gets up, where something wailed like a ghost.
- **Clouds and tornadoes can be seen from under water**, and tornadoes don't twitch any more.

## 0.4.5 (2026-12-28)

- **Accounts are safer**: adding a passkey takes having signed in just before, or one of the passkeys you have. Your account's page can sign you out in all other browsers, and changing your e-mail address does so too.
- If you open the link that activates your account in another browser than the one you made it in, that one is signed out, and passkeys you added there have to be added again.
- **Signing a device out works at once**: it has to leave the server it's on, and can't join any with accounts. Before, it could for up to a day. For that, servers have to be updated too, and the hub first.
- **Official servers have a checkmark** in the list.
- **The first visit to a server is safer**: the game asks the public list who's at an address you type in. For servers that aren't listed, their owners can give you the address with its key (`host:port#KEY`), which the server prints when it starts. If the game can't tell, it says so.
- For those who run a hub: `--official KEY` gives a server the checkmark.

## 0.4.4 (2026-12-28)

- **You choose your account's name once your e-mail address is confirmed**, so nobody can keep names from others with accounts they never activate.

## 0.4.3 (2026-12-28)

- **Accounts have an e-mail address**: a link sent there activates a new account, and signs you in if you have no passkey at hand. If you have an account already it works as before; add an address on its page, so that you can get back in should you lose your passkeys.
- For those who run a hub: new accounts need `--mail-server` and `--mail-from`. Without them nobody can make one.

## 0.4.2 (2026-12-26)

- **Back to the server by itself**: when a server restarts, the downloaded game joins it again. It only said "UnknownIssuer" till one joined by hand.
- **The game starts again after an update** on Linux, also where what runs AppImages ends all of it when the old one quits, as on NixOS: there it only quit.

## 0.4.1 (2026-12-26)

- For server owners: a new world gets a random seed unless you give one with `--seed`, which also takes a word. The world keeps it in `world.txt` in its folder, so `--seed` is only needed the first time. Worlds you have stay as they are, but if you started the server with neither `--world` nor `--seed`, add `--seed 1` to go on with yours: new ones are in `worlds/world`.

## 0.4.0 (2026-12-26)

Players and servers have to update together: this version and older ones can't play with each other. It's best to start new worlds: older ones still load, but in them those who play without an account are taken for somebody new, and what was in their bag is gone.

- **The game is called Brickstead**: it was SuperBrick till now. The downloaded game can't update itself to this version, so get it by hand once. It keeps its worlds and settings in a folder of the new name: to take yours along, rename the old one (`~/.local/share/superbrick`, `%APPDATA%\SuperBrick` or `~/Library/Application Support/SuperBrick`) before you start it. In the browser your worlds are still there, but settings start afresh and you sign in again.
- For server owners: the programs are `brickstead-server` and `brickstead-hub`, and what was set with `SUPERBRICK_...` is now `BRICKSTEAD_...`.

## 0.3.2 (2026-12-25)

- **Updates in the browser**: when there's a new version the game says so, and Reload brings you back to the server or world you were in. In the main menu, or while a server restarts for the update, it reloads by itself.
- **Reports go to us or nowhere**: the desktop game no longer saves them on your computer, where nobody read them. To send one, sign in to an account. If sending fails, what you wrote is still there when you open "Report a problem" again. Folders of old reports can be deleted.
- **The game updates itself** on Windows and Linux: it gets a new version while you play, and the menu offers to restart into it, right back to where you were. If you don't, it's there the next time you start. You can turn it off in Settings. For this you have to download the game by hand one last time. On macOS the menu says when there's a new version, and leads to it.
- **The game for Windows is signed.** Windows may still warn about it until enough people have it.

## 0.3.1 (2026-12-24)

- **Tornadoes and volcanoes' smoke are whole in snow**: they were cut off where the sky began.
- For ops: `/animal` calls up foes in hell in creative, too.

## 0.3.0 (2026-12-24)

Players and servers have to update together: this version and older ones can't play with each other. Worlds load as they are.

- **Animals and players no longer turn black** when they face certain ways.
- **Gear**, in survival: better tools to mine with, a sword and armour, each in four grades: iron, crystal, obsidian and heartstone. You use the best you have by itself, others see it on you, and you never lose it.
- **A page for making things** (K, or the Make tab above your bag): everything you can make, what it takes, what you're still missing and where to look for it.
- **Goals**, in survival: over fifty things to do, from your first piece of wood to hell, the sky islands, a jet and the best of gear, most with something given for them. J shows them, and the next one stays in view; Settings can turn that off.
- For server owners: the rule `cheers` says whether everybody's told in the chat when somebody reaches one of the big goals.
- For ops: `/give metal 48` or `/give iron_sword` puts something in your bag, or in a named player's, in survival.
- **Plans**: anything you've built can be kept and built again, in any world. P opens your library: each plan as a small picture, the chosen one big and turning, how big it is, how many pieces, and what it takes against what's in your bag. The ready-made vehicles are in it too. Each is a file of its own that you can give to others.
- **Marking a box**: O marks a box in the world by two corners. Pull its sides, or have it fit what's built, then keep it as a plan, copy it or cut it out. The land in it, with its grass and flowers, stays out unless you ask for it.
- **Setting down with a ghost**: a plan, a copy or a ready-made vehicle shows as a ghost where you point, with what has no room in red and what nothing would hold in orange. Turn it, mirror it, move it by a stud or a plate, or hold it in place and walk round it. In creative it's there in a moment; in survival it's built piece by piece with what's in your bag, and a vehicle is set down loose, all at once, after as long as building it would take. Undo takes all of it back.
- **Models of real bricks**: Import in your plans, or dropping a file on the game, brings in models made with other programs (LDraw's .ldr and .mpd, and Studio's .io) as plans, and says what it has no pieces for. Export saves any plan as one, for others to open or to build for real.
- **More than a hundred new pieces**: longer bricks, plates and tiles, corners, steep, shallow and curved slopes, roof ridges, arches, round and slanted plates, studs on the side, brackets, grooved, log and stone-faced bricks, windows with glass, fences and wall panels. The inventory has two more pages for them, and with a mouse all of a page's shapes are reached with the wheel.
- **Doors** that open and shut: E on one, as on a switch. They stay as they are while something's in the way.
- Pieces go on studs wherever those are, also between the usual places, as on a jumper plate or on what's built out from a wall.
- Copying works in survival worlds, and for up to 20,000 pieces. What you copy from the world is built in again, not set down loose, unless you ask for that.
- **Rows, walls, floors, rooms and stairs in one pull**: hold the button that places and look along. A ghost shows all of it with how many pieces and what they take, with what doesn't fit in red or orange, and it's built when you let go. The wheel makes it thicker, higher or wider. A click is still one piece. N chooses how you build, and Z takes back all of it. To have a held button place piece after piece as before, choose "One by one".
- **Brushes**: paint what you go over, or swap it for the piece in your hand; or do it with all that's joined and alike.
- **A mirror** for building: press I where it's to stand, and what you build on one side is built on the other, too.
- **Trowels** for survival: with one in your bag you build further off, faster, and far more at once. There are three, under Tools in the inventory. Bare hands do rows of 16.
- **Harder further out**: in survival, the further you go from the middle of the world, the more dangerous it gets, from 0 to 5. Skulls over the hotbar show how much, and you're told when it changes. The rule `danger` turns it on or off: new survival worlds have it on, those you have don't until you turn it on (it needs `hostiles`).
- **Foes on the land**, where it's dangerous, mostly at night: brambles that roll at you, scarecrows that only move while you're not looking, snowmen with snowballs, and far out, if you're unlucky, a hill that gets up. Towns are safe, and so is what you've built.
- **Hardened and dread foes** of every kind: tougher, and worth more. You'll know them by their iron spikes and gold crowns.
- **Heartstones**, for the best of gear: they can't be made. The strongest foes leave them, and there are some with treasure far out. There's more to coins and gold bars there, too.

## 0.2.8 (2026-12-24)

- **Spectators**: `/gamemode spectator` has you fly about and look, unseen by those who play, and `/gamemode world` puts you back where you were. Ops always can. The rule `spectating` lets everybody.
- **Screens for running a game**, from the pause menu: your game mode, the world's rules with what each does, and the players. Ops can kick, ban and pardon there, make ops, change the allowlist and set somebody's mode. The commands are still there for those who prefer them.
- **A list of who's here** while you hold Tab, with everyone's ping. By touch it's under Players in the pause menu.
- `/kick`, `/ban-ip` and `/gamemode` take a player's id for a name, too.
- **Land nobody has changed is generated anew**, for floors in every doorway of towers, mushroom houses and banks, and for market stalls that keep clear of a clock tower's door. What you've built stays as it is.
- **Every key can be changed** under Settings, Keys, mouse buttons too, and what the game tells you names the key you've set. Tab is kept for the player list, so the hotbar's pages are on Q, and Shift Q for the one before.
- **Report a problem** from the pause menu, or with F2: say what's wrong, and choose whether a screenshot goes with it. For who runs a hub: reports may now come without a picture.
- **Lamps on vehicles light the way**: headlights shine forwards, and a lantern on a mast all round.
- **Others' torches and flashlights** no longer shine through walls, and cast shadows.
- Coming to a place where a great many loose things lie no longer makes the server stutter.

## 0.2.7 (2026-12-24)

- **Seasons.** Leaves turn and fall, snow lies in winter, trees blossom in spring, and the days grow longer and shorter. A year is 32 days of the game. The rule `seasons` turns them off.
- **Jet engines and wings.** Anything flat on a vehicle is a wing: once it's fast enough, it flies.
- **Copy what you've built** in creative: Control C, X and V copy, cut and set down a vehicle or anything else that's loose. The inventory has a hovercraft, a buggy, a cart, a helicopter and a jet ready to go.
- **Solid rock down to hell**: the empty space under the ground is dark, hard rock that can be mined all the way down. Chimneys wind up into it from hell's roof, and where the rock turns red and warm, one is near. What you built down there stays, with room around it.
- **Caves to get lost in**: they join up into halls and galleries on two levels, with more than one way out, and some have stalactites and stalagmites. Bats roost there and fly up when you come near.
- **Caves are dark**, so there are torches to put up and lights to hold. Castles, vaults and mines have torches of their own.
- **Burnt cities in hell**: towers with open floors to climb through, some still on fire, over streets that rusty iron grows across. `/find ruins` says where one is.
- **Foes** for those who play for survival: rust hounds, cinders and wreckers in hell, and now and then a witch or a wizard over the sky islands. They're there in new worlds. In others the rule `hostiles` turns them on, and `ravages` says what they may break.
- **Heavenly cities**: rare islands in the sky with white and gold towers, baths, libraries, gardens and falling water, all to be walked through. No foes come there. `/find heaven` says where one is.
- **Life on the sky islands**: unicorns, fairies, glowing moths, and whales that swim between the islands. Stand still for a while and some come to you.
- **New sounds**: foes, unicorns, fairies, bats and whales have voices of their own, and the heavenly cities have fountains and chimes.
- **Airstrips** out in the country, with hangars, a tower and a runway.
- **Big buildings fall** without holding up everyone on the server.
- **You have a body**: look down and there it is.
- Places with a great deal built in them draw about twice as fast.
- **Graphics settings** for slower machines and big screens: light, medium or full, or resolution, detail distance, clouds, shadows and more each by itself. They're under Settings, Graphics.
- The game starts on Macs, and rests while its window is covered.
- Servers can run for months: loose vehicles and wreckage far from everyone cost next to nothing, however much there is. The rule `debris` clears away small loose bits after so many hours, if you want that.
- For who runs a hub: `--issues` files what players `/report` as issues on a Forgejo, too.
- For servers: `/gamemode` has one player build in creative in a survival world, or the other way round. The setting `master` is called `hub`, and the old name isn't read any longer.

## 0.2.6 (2026-12-24)

- **Overturned vehicles** can be set upright: press E on the seat.
- The game joins a server again by itself when the connection drops, tells new players how to begin, and fits a phone.
- Vehicles move evenly on slow networks, and riders stay aboard.
- You can delete your account on the website.

## 0.2.5 (2026-12-24)

- Vehicles drive and fly just as well however far you are from the start.
- Nothing hurts you after joining until the land round you is there.

## 0.2.2 (2026-12-23)

- Smoother frames, above all when flying, and a quarter less memory in the browser.
- Servers take half as long for each tick.

## 0.2.0 (2026-12-23)

- **Survival.** Mine what you build with, carry it in your bag, and mind falls, deep water and lava. You're asked for survival or creative when you make a world.
- **Machines come apart** when they crash.
- **Storms do damage**: tornadoes and hurricanes tear at what's badly held.
- **Beds**: use one, and that's where you get up after dying.
- Each world has its rules for how dangerous all this is. `/rule` shows and changes them.

## 0.1.9 (2026-12-23)

- The browser game loads in less than half the time, and shows how far it is.

## 0.1.8 (2026-12-23)

- `/report` sends us what's wrong, with a screenshot, if you're signed in.

## 0.1.6 (2026-12-23)

- **Weather that moves.** Fronts drift over the land and can be seen coming, warm air lifts gliders, and now and then there's a tornado or a hurricane.
- Land appears twice as fast.
- Servers manage far more animals, vehicles and players at once.

## 0.1.5 (2026-12-23)

- **Phones and tablets**: touch controls in the browser.
- Light graphics, a setting for slower devices.
- Big machines cost servers far less.

## 0.1.3 (2026-12-23)

- **A website**, with downloads, and the browser game at `/play`, signed in as the site is.
- Worlds saved from this version on keep loading in later ones.

## 0.1.1 (2026-12-23)

- The browser game starts faster, no longer freezes at the start, and sounds as it should.

## 0.1.0 (2026-12-23)

The first release, for Windows, macOS, Linux and the browser.

- **A world of bricks** without end: forests, jungles, deserts and snow, worn mountains, volcanoes, rivers and oceans, caves and mines, islands above the clouds and burning depths far below.
- **Places people made**: cities with harbours, villages, castles and lighthouses, joined by roads, bridges and tunnels.
- **Building** with hundreds of shapes and colours. What nothing holds up falls.
- **Machines**: motors, gears, belts, wheels and propellers, run by solar panels and batteries, and steered by switches, sensors and logic.
- **Animals** in families, packs, herds and shoals, which sleep, hunt, play and mind you.
- **Weather, waves and water** that move boats and whatever else floats.
- **Getting about**: ice picks, a grappling hook, a glider, claws and gecko gloves.
- **Together** on public servers, on your own network, or alone.
