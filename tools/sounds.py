#!/usr/bin/env python3
"""Makes the game's sounds (crates/client/sounds/*.ogg) with ElevenLabs.

    python3 tools/sounds.py [name...]          # what's missing (of those)
    python3 tools/sounds.py --again name_2     # another take of one
    python3 tools/sounds.py --encode           # only trim and encode anew
    python3 tools/sounds.py --check            # whether each is known here

The key is read from $ELEVENLABS_KEY_FILE, saves/.11labskey, or .env
(ELEVENLABS_KEY=...); it needs only the right to make sound effects. Takes are kept as they come in
target/sounds, so that encoding anew costs nothing. Needs ffmpeg with
libvorbis (or $FFMPEG). About 11 credits a second of sound.
"""

import array
import concurrent.futures
import json
import math
import os
import pathlib
import random
import subprocess
import sys
import urllib.error
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent
RAW = ROOT / "target/sounds"
OUT = ROOT / "crates/client/sounds"
RATE = 48000
SPARE = 2048

DRY = "close-up, dry, no reverb, no music"
WILD = "outdoors, natural field recording, no music, no voices"
FAR = "heard from far away, natural outdoor echo, no music, no voices"
BED = "steady seamless ambience, field recording, no music, no voices"

# name: (seconds, takes, what it is). Played once.
ONCE = {
    "place": (0.5, 6, f"One single crisp click of a plastic toy brick snapping onto another brick, {DRY}"),
    "break": (0.8, 5, f"One plastic toy brick popped off, then a few tiny plastic pieces rattle briefly, {DRY}"),
    "step_brick": (0.5, 6, f"One single short dull tap of a shoe heel on hard plastic floor, no scuff, no swish, {DRY}"),
    "step_grass": (0.5, 6, f"One single soft footstep in grass, gentle rustle, {DRY}"),
    "step_sand": (0.5, 6, f"One single footstep in dry sand, soft crunch, {DRY}"),
    "step_snow": (0.5, 6, f"One single footstep in fresh snow, squeaky soft crunch, {DRY}"),
    "step_carpet": (0.5, 5, f"One single soft muffled footstep on office carpet, dull low thud, {DRY}"),
    "step_wood": (0.5, 5, f"One single footstep on a wooden plank, hollow, {DRY}"),
    "swim": (1.0, 5, f"One gentle swimming stroke through water, soft slosh, {DRY}"),
    "land": (0.6, 4, f"One heavy landing thud of a person jumping down onto hard floor, {DRY}"),
    "splash": (1.5, 4, f"One person falling into water, a single splash, {DRY}"),
    "thunder_near": (7, 4, "One very close lightning strike, sharp crack then deep rolling thunder fading out, no rain"),
    "thunder_far": (9, 4, "One distant low thunder rumble rolling over hills and fading away, no rain"),
    "thunder_mid": (7, 4, "One lightning strike about a kilometre away, a dull bang then long rolling thunder fading out, no rain"),
    "thunder_sky": (8, 4, "Lightning crawling from cloud to cloud high overhead, one long crackling tearing thunder rolling across the sky and fading out, no rain"),
    "eruption": (6, 4, "One deep explosive boom of a volcano erupting in the distance, rumbling on and fading out, no music, no voices"),
    "quake": (9, 3, "Earthquake, deep ground rumble swelling up and dying down, things rattling faintly, no music, no voices"),
    # (Not all alike: each its own voice, tune and length.)
    "howl": (5, 4, f"One lone wolf howling, long, rising and falling, {FAR}"),
    "howl_low": (5, 2, f"One big old male wolf howling very low and deep, slow, long and mournful, sinking at the end, {FAR}"),
    "howl_broken": (5, 2, f"Wolf howl that yodels: its voice cracks and flips up an octave, drops back down, and flips up again, {FAR}"),
    "howl_rising": (4, 2, f"Wolf howl like a slow siren going up: starts as a deep moan and slides up two octaves to a thin high note, {FAR}"),
    "howl_short": (3, 2, f"One wolf giving a short soft howl, a low woo that quickly dies away, {FAR}"),
    "howl_bark": (5, 2, f"Two gruff wolf barks, then a howl, the wolf alarmed: woof, woof, awoooo, {FAR}"),
    "howl_young": (3, 3, f"One young wolf pup trying to howl, high, thin and squeaky, wobbling, with a little yip, {FAR}"),
    "growl": (2.5, 4, f"One bear growling low and menacing, {WILD}"),
    "lion_roar": (5, 3, f"One male lion's deep full roar rolling off across the open savanna, ending in short grunts, {WILD}"),
    "tiger_roar": (2.5, 3, f"One tiger's short harsh powerful roar, close by, {WILD}"),
    "big_cat": (2.2, 4, f"One leopard's low rasping growl, like sawing wood, close by, {WILD}"),
    "cougar": (2.5, 3, f"One cougar's eerie high scream at night in the mountains, {WILD}"),
    "cheetah": (1.5, 4, f"One cheetah chirping two or three times, short and bird-like, {WILD}"),
    "snow_leopard": (2.2, 3, f"One snow leopard's soft puffing chuff, then a thin yowl, {WILD}"),
    "bear_roar": (2.5, 4, f"One polar bear's furious open-mouthed roar as it charges, very close, {WILD}"),
    "paw_hit": (0.6, 4, f"One heavy paw's dull thud against a padded body, no voice, {DRY}"),
    "stag": (1.4, 3, f"One stag's angry snort and hoof stamp on turf, {WILD}"),
    "hedgehog": (1.6, 4, f"One hedgehog snuffling and huffing in dry leaves, {WILD}"),
    "skunk_stamp": (1.0, 3, f"Small quick paw stamps on soil and a short animal hiss, {WILD}"),
    "skunk_spray": (0.7, 3, f"One short wet spritz of spray, {DRY}"),
    "rabbit_thump": (0.8, 3, f"One or two dull thumps of a rabbit's hind foot on the ground, {DRY}"),
    "pick_ice": (0.6, 5, f"One steel ice pick struck into hard ice, sharp crisp chop with a few chips falling, {DRY}"),
    "pick_rock": (0.6, 5, f"One steel ice pick struck into rock, hard ringing clink, {DRY}"),
    "pick_snow": (0.6, 4, f"One ice pick driven into packed snow, dull crunchy thump, {DRY}"),
    "pick_soil": (0.6, 4, f"One pick driven into firm soil, dull thud, {DRY}"),
    "pick_wood": (0.6, 4, f"One pick struck into a wooden log, solid chop, {DRY}"),
    "pick_glance": (0.7, 4, f"One steel pick glancing off metal, scraping ping, {DRY}"),
    "pick_scrape": (1.5, 3, f"Two steel picks scraping down a rock wall, gritty screech, {DRY}"),
    "hook_throw": (1.0, 3, f"One grappling hook on a rope thrown, whoosh and rope running out, {DRY}"),
    "hook_catch": (0.8, 4, f"One metal grappling hook catching on stone, clank and the rope pulling tight, {DRY}"),
    "rope_creak": (1.4, 4, f"One thick rope creaking under a heavy load, {DRY}"),
    "wing_open": (1.0, 3, f"One cloth glider wing snapping open, sharp flap of canvas, {DRY}"),
    "wing_fold": (0.9, 3, f"One cloth wing folding up, soft rustle and flap, {DRY}"),
    "gull_long": (2.6, 3, f"One herring gull giving its long laughing call, {DRY}"),
    "gull_alarm": (1.0, 4, f"One seagull's short sharp alarm scream, {DRY}"),
    "gull_mutter": (1.0, 4, f"One seagull muttering softly, low short clucks, {DRY}"),
    "gull_dive": (0.8, 3, f"A small bird plunging into water, one small splash, {DRY}"),
    "gull_flap": (0.8, 3, f"One gull taking off, a few quick wing beats, {DRY}"),
    "claw_brick": (0.6, 4, f"One steel climbing claw catching hold on hard plastic, sharp scratchy click, {DRY}"),
    "glove_pat": (0.5, 4, f"One rubbery glove patting flat on a smooth wall, soft sticky slap, {DRY}"),
    "glove_peel": (0.5, 4, f"One sticky rubber pad peeling off glass, soft short unsticking, {DRY}"),
    "rustle": (0.7, 4, f"Clothes rustling as someone crouches down, soft cloth, {DRY}"),
    "fox_bark": (0.5, 5, f"One single short low hoarse bark of an adult red fox, raspy and throaty, like a small dog with a sore throat, {WILD}"),
    "fox_scream": (1.5, 5, f"One red fox vixen's scream at night, a single long hoarse harrowing shriek, raspy, falling at the end, {WILD}"),
    "quack": (1.2, 5, f"One duck quacking two or three times, {WILD}"),
    "duckling": (1.2, 4, f"A small duckling peeping softly, {WILD}"),
    "songbird": (2.2, 10, f"One small songbird singing a short sweet phrase, clear, {WILD}"),
    "parrot": (1.6, 5, f"One parrot squawking, {WILD}"),
    "deer": (1.4, 4, f"One deer snorting softly, breathy, {WILD}"),
    "raccoon": (1.5, 4, f"One raccoon chittering and chirring quietly, {WILD}"),
    "cat": (1.2, 5, f"One house cat meowing once, friendly, {WILD}"),
    "squirrel": (1.5, 4, f"One squirrel chattering with quick clicking barks, {WILD}"),
    "bee": (2.0, 4, "One bee buzzing past close by, soft, no music"),
    "goose": (1.6, 6, f"Wild geese honking in flight overhead, a few calls, {WILD}"),
    "gull": (2.0, 6, f"One seagull crying a few times, {WILD}"),
    "starlings": (4, 4, f"A flock of starlings chattering and rushing wings passing overhead, {WILD}"),
    "owl": (3, 4, f"One owl hooting at night, {FAR}"),
    "woodpecker": (2, 4, f"One woodpecker drumming on a tree, a single short burst, {FAR}"),
    "crow": (2, 4, f"One crow cawing two or three times, {FAR}"),
    "frog": (1.5, 5, f"One frog croaking at night by a pond, {WILD}"),
    "eagle": (2.5, 3, f"One hawk screeching high up in the sky, {FAR}"),
    "jungle_call": (3, 5, f"One exotic jungle bird or howler monkey calling, {FAR}"),
    "coyote": (4, 3, f"Coyotes yipping and howling in the desert at night, {FAR}"),
    "coyote_yip": (1.0, 6, f"One young coyote yipping excitedly, two or three quick high yips breaking into a short yowl, {WILD}"),
    "cricket": (2.5, 6, f"One single cricket chirping softly a few times, then quiet, {WILD}"),
    "dog": (2, 3, f"One dog barking a few times streets away in a quiet town, {FAR}"),
    "ship_horn": (4, 3, f"One deep ship's horn from a harbour, a single blast, {FAR}"),
    "drip": (2.5, 5, "One water drop falling into a pool in a large cave, long echo, no music"),
    "chat": (0.6, 1, f"Two quick soft bell-like notes, the second higher, a gentle chat message notification in a game, {DRY}"),
    "tick": (0.5, 1, f"One single tiny crisp high click, a menu selection tick in a game, very short, {DRY}"),
    "rockfall": (3, 4, "A few small stones tumbling down in a dark cave, echoing, no music"),
    "ice": (3, 4, "One deep crack and groan of lake ice, eerie, echoing, no music"),
    "groan": (6, 5, "One deep ominous groan of rock and distant roar in a vast fiery cavern, no music"),
    "chime": (4, 5, "One soft magical shimmering glass chime, airy and gentle, fading out, no melody"),
    "hound_growl": (2, 3, f"Low growl of a dog made of rusty metal, rattling, {DRY}"),
    "hound_leap": (0.8, 3, f"Rusty springs released at once with a short metal scrape, {DRY}"),
    "iron_hit": (0.6, 4, f"One dull clank on hollow rusty iron, {DRY}"),
    "falls_apart": (2, 3, f"A pile of scrap metal and plastic toy bricks collapsing, {DRY}"),
    "kindle": (1, 3, f"Embers flaring up, one rising hiss, {DRY}"),
    "ember_burst": (1, 3, f"One small fireball popping, sparks scattering, {DRY}"),
    "wrecker": (3, 3, "One huge creature of concrete and steel groaning, eerie, no music"),
    "creak": (1.2, 3, f"Steel beams creaking under strain, rising, {DRY}"),
    "slam": (1.5, 3, f"One concrete slab slammed on the ground, rubble scattering, {DRY}"),
    "cackle": (2, 4, f"One short playful witch cackle, toy-like, {DRY}"),
    "cast": (1.2, 3, f"One magic chime rising, {DRY}"),
    "blink": (0.8, 3, f"One soft magical pop with sparkles, {DRY}"),
    "star_burst": (0.8, 3, f"One glassy sparkle burst, short, {DRY}"),
    "whinny": (1.8, 3, f"One soft, airy horse whinny with a faint crystal shimmer, gentle, {WILD}"),
    "snort": (1.2, 3, f"One quiet horse snort and breath, calm, close, {WILD}"),
    "fairy": (1.2, 4, f"One tiny high giggle with small glass chimes, playful, {DRY}"),
    "moth": (1, 3, f"Very soft fluttering of large wings, close, quiet, {DRY}"),
    "whale": (8, 3, "One slow, deep, distant whale song with a long echo, peaceful, no music"),
    "bat": (0.7, 3, f"One bat's small high squeaks and leathery wing flaps, {DRY}"),
    "steam": (2.5, 4, "One burst of high-pressure steam venting from a boiler's safety valve, sharp hiss that tapers off, in a concrete basement, no music, no voices"),
    "pipe_knock": (1.5, 4, "Two or three dull metallic knocks travelling along an old heating pipe, water hammer, in a concrete basement, no music, no voices"),
    "tube_flicker": (1.0, 3, "One failing fluorescent tube flickering, a few faint electric ticks and a short buzz, in an empty room, no music, no voices"),
    "door_open": (1.2, 3, "One wooden interior door opened by its handle, latch click then a short soft creak of the hinges, close up, dry, no slam, no music, no voices"),
    "door_shut": (0.9, 3, "One wooden interior door pushed shut, a solid soft thud and the latch clicking home, close up, dry, no music, no voices"),
    "far_door": (3, 3, "One heavy steel fire door slamming shut very far away down long empty corridors, long dull echo, no music, no voices"),
    "breaker_blast": (1.5, 3, "One electrical breaker box exploding, a loud sharp bang of an arc flash, then sparks crackling and small metal bits falling, in a concrete room, no music, no voices"),
    "lights_out": (1.5, 3, "One heavy electrical relay clunk, and rows of fluorescent lights losing power, their hum dying down at once, in a large empty room, no music, no voices"),
    # (Asked for fluorescent tubes, it makes a hiss at 10 kHz and nothing else.)
    "lights_back": (2, 4, "One soft heavy electrical relay clunk, then the deep low hum of a big mains transformer starting up, rising quickly and settling, in a large empty room, no hiss, no bang, no music, no voices"),
    "breaker_lever": (0.8, 4, f"One big electrical breaker lever thrown over by hand, a single short heavy mechanical clack of metal and bakelite, no spark, no explosion, {DRY}"),
    "step_wet": (0.5, 5, f"One single footstep in a thin puddle on a tiled floor, small wet slap, {DRY}"),
    "rifle_shot": (1.0, 4, "One M4 carbine shot fired close up, instant loud snappy crack with tight low-end punch, quick decay, dry outdoor range, single shot, game sound effect"),
    "rifle_far": (3, 3, "One single rifle gunshot heard from several hundred metres away across open hills, dull pop then a long rolling echo, one shot only, no music, no voices"),
    "rifle_dry": (0.5, 2, f"One dry-fire click of a rifle's trigger on an empty chamber, small metallic click, {DRY}"),
    "rifle_mag_out": (0.8, 2, f"One rifle magazine released and pulled out, button click then plastic sliding out of metal, {DRY}"),
    "rifle_mag_in": (0.8, 2, f"One full rifle magazine pushed firmly into the magazine well, clacking home, {DRY}"),
    "rifle_bolt": (0.8, 2, f"One AR-15 bolt release pressed, the bolt carrier slamming forward into battery at once, a single heavy metallic clack, {DRY}"),
    "rifle_select": (0.5, 2, f"One small crisp metallic click of a rifle's selector lever, {DRY}"),
}

# Goes round and round, in stereo.
ROUND = {
    "patter": (20, f"Light rain, single drops pattering on plastic and in puddles close by, {BED}"),
    "downpour": (20, f"Heavy rain pouring down all around, dense rush, {BED}"),
    "roof": (20, f"Rain drumming on a roof heard from inside a room, muffled, {BED}"),
    "wind": (24, f"Strong wind blowing, rising and falling, low howl, {BED}"),
    "breeze": (22, f"Gentle breeze through grass and leaves on a calm day, very soft, {BED}"),
    "jet": (18, "One jet engine running at steady high thrust heard from close by, deep roar with a thin turbine whine, constant, no change, no music, no voices"),
    "pump": (16, "One small electric water pump running steadily close by, soft low motor hum, water gurgling gently through a pipe, constant, no change, no music, no voices"),
    "woods": (24, f"Woodland on a spring morning, several birds singing here and there, soft leaves, {BED}"),
    "crickets": (28, "Quiet night in the countryside, near silence with a soft breath of air, a few faint far crickets now and then with long pauses, field recording, no music, no voices"),
    "jungle": (24, f"Tropical rainforest by day, insects, exotic birds, humid, {BED}"),
    "jungle_night": (24, f"Tropical jungle at night, frogs and insects, {BED}"),
    "desert": (22, f"Desert, thin dry wind over sand dunes, sparse, {BED}"),
    "sea": (26, f"Calm ocean waves breaking on a sandy beach, slow, {BED}"),
    "stream": (20, f"Small stream babbling over stones, {BED}"),
    "waterfall": (18, f"Waterfall roaring close by, {BED}"),
    "city": (24, "Quiet city street ambience, low distant hum and faint traffic far away, steady seamless, no music, no speech"),
    "heaven": (24, "Calm plaza with small fountains, distant wind chimes and a faint airy harp shimmer, steady seamless, no voices"),
    "cave": (24, "Deep cave ambience, low hollow air, faint distant drips, steady seamless, no music"),
    "depths": (26, "Vast hellish cavern ambience, deep rumble, distant fire and hot wind, steady seamless, no music"),
    "lava": (20, "Lava lake bubbling and hissing slowly, thick gloops, steady seamless, no music"),
    "heights": (26, "High above the clouds, thin airy wind with a faint ethereal shimmer, peaceful, steady seamless, no melody"),
    "hum": (20, "Constant 120 Hz mains hum of old fluorescent ceiling lights in an empty office, deep 60 Hz transformer drone with a harsh buzzing ballast on top, loud and close, perfectly steady, no music, no voices"),
    "boiler": (22, "Boiler room in a deep basement, low steady roar of a burner, deep rumble, faint hiss and gurgle of old pipes, steady seamless, no music, no voices"),
    "baths": (22, "Large empty indoor swimming pool hall, water lapping softly against tiles, long hollow reverb, a faint ventilation drone, steady seamless, no music, no voices"),
    "car_park": (22, "Empty underground car park, low ventilation drone, hollow concrete reverb, steady seamless, no music, no voices, no cars"),
    "underwater": (22, "Underwater ambience, muffled low rumble and a few soft bubbles, steady seamless, no music"),
}

# name: why it isn't made as the others are. Sounds are only synthesized, by a
# script or as the game runs, where that sounds more like the real thing.
SYNTHESIZED = {}


# Asked for one hit there's often more than one: only the loudest is kept, up
# to the next, and at most this long (seconds). Crunches are many small ones
# anyway.
HIT = {"place": 0.25, "step_brick": 0.25, "step_wood": 0.25, "step_carpet": 0.3, "land": 0.5, "fox_bark": 0.4, "tick": 0.1}
CRUNCH = {"step_grass": 0.32, "step_sand": 0.32, "step_snow": 0.32, "step_wet": 0.35}

# A rifle's shot, fired many a second. Takes as they come are each another gun,
# and most of what's loud in them is too low for small speakers. So it's laid
# together: two takes without their lowest, under a crack, a blast and a thump
# that are the same each time. Only the echo differs.
CRACK = {"rifle_shot"}
LAID = ("rifle_shot_4", "rifle_shot_1")


def low(xs, hz):
    """`xs` without what's higher than `hz`."""
    k, y, out = 1 - math.exp(-2 * math.pi * hz / RATE), 0.0, []
    for x in xs:
        y += (x - y) * k
        out.append(y)
    return out


def high(xs, hz):
    return [x - y for x, y in zip(xs, low(xs, hz))]


def even(xs):
    """`xs` with 1 for its highest point."""
    peak = max(map(abs, xs)) or 1
    return [x / peak for x in xs]


def crack(name):
    """The shot, its echo as `name` has it."""
    n = RATE * 55 // 100
    same, differs = random.Random(556), random.Random(name)

    def noise(rng, lo, hi, fades):
        xs = even(low(low(high([rng.uniform(-1, 1) for _ in range(n)], lo), hi), hi))
        return [x * math.exp(-i / RATE / fades) for i, x in enumerate(xs)]

    def taken(name):
        both = array.array("h", (RAW / f"{name}.pcm").read_bytes())
        mono = [(l + r) / 65536 for l, r in zip(both[::2], both[1::2])]
        peak = max(map(abs, mono))
        on = max(next(i for i, v in enumerate(mono) if abs(v) > 0.35 * peak) - RATE // 2000, 0)
        xs = even(high(high(mono[on : on + n], 220), 220))
        return [x * math.exp(-i / RATE / 0.09) for i, x in enumerate(xs)] + [0.0] * (n - len(xs))

    snap = noise(same, 1800, 14000, 0.005)
    blast = noise(same, 350, 3800, 0.026)
    thump = [math.sin(2 * math.pi * (75 * i / RATE + 1.9 * (1 - math.exp(-i / RATE / 0.018)))) * math.exp(-i / RATE / 0.045) for i in range(n)]
    one, other = map(taken, LAID)
    out = [1.3 * a + 1.5 * b + 0.55 * c + 0.9 * d + 0.5 * e for a, b, c, d, e in zip(snap, blast, thump, one, other)]
    air = noise(differs, 250, 1700, 0.13)
    echoes = [(differs.uniform(0.03, 0.045), 0.2), (differs.uniform(0.07, 0.1), 0.13), (differs.uniform(0.13, 0.17), 0.08)]
    dull = low(out, 1500)
    for i in range(n):
        out[i] += 0.3 * air[i] * min(i / RATE / 0.012, 1)
    for after, much in echoes:
        k = int(after * RATE)
        for i in range(k, n):
            out[i] += much * dull[i - k]
    # Pressed together, as an ear or a microphone has it that near.
    return [math.tanh(2.6 * v) for v in out]


def one_hit(mono, most, crunch):
    """Where the loudest hit in `mono` starts and ends."""
    step = RATE // 250
    env = [max(map(abs, mono[i : i + step])) for i in range(0, len(mono) - step, step)]
    # (Over 20 ms, or a deep thud's own waves look like hits.)
    env = [max(env[i : i + 5]) for i in range(len(env))]
    if crunch:
        # The loudest stretch, of that length.
        n = min(int(most * 250), len(env))
        first = max(range(len(env) - n + 1), key=lambda i: sum(env[i : i + n]))
        return first * step, (first + n) * step
    top = max(range(len(env)), key=env.__getitem__)
    first = top
    while first > 0 and top - first < 10 and env[first - 1] > 0.08 * env[top]:
        first -= 1
    last, least = top + 1, env[top]
    while last < len(env) and last - first < most * 250:
        least = min(least, env[last])
        if env[last] < 0.02 * env[top] or env[last] > max(3 * least, 0.15 * env[top]):
            break
        last += 1
    return first * step, last * step


def the_key():
    file = pathlib.Path(os.environ.get("ELEVENLABS_KEY_FILE", ROOT / "saves/.11labskey"))
    if file.exists():
        return file.read_text().strip()
    for line in (ROOT / ".env").read_text().splitlines():
        name, _, value = line.partition("=")
        if name.strip() == "ELEVENLABS_KEY":
            return value.strip().strip("\"'")
    raise SystemExit("no key: see the top of this file")


def generate(name, seconds, text, loop):
    body = {
        "text": text,
        "duration_seconds": seconds,
        "prompt_influence": 0.5,
        "loop": loop,
        "model_id": "eleven_text_to_sound_v2",
    }
    ask = urllib.request.Request(
        f"https://api.elevenlabs.io/v1/sound-generation?output_format=pcm_{RATE}",
        data=json.dumps(body).encode(),
        headers={"xi-api-key": the_key(), "content-type": "application/json"},
    )
    try:
        with urllib.request.urlopen(ask, timeout=180) as answer:
            cost = int(answer.headers.get("character-cost", 0))
            (RAW / f"{name}.pcm").write_bytes(answer.read())
            return cost
    except urllib.error.HTTPError as e:
        raise SystemExit(f"{name}: {e.code} {e.read()[:300]}")


def encode(name, loop):
    both = array.array("h", (RAW / f"{name}.pcm").read_bytes())
    if loop:
        # The end runs over into the start, so that there's no click.
        over = RATE // 4
        n = (len(both) - 2 * over) // 6 * 6
        for i in range(2 * over):
            k = (i // 2) / over * math.pi / 2
            mixed = both[i] * math.sin(k) + both[n + i] * math.cos(k)
            both[i] = max(-32768, min(32767, int(mixed)))
        both = both[:n]
        # All as loud as each other: the game says how loud each is.
        rms = math.sqrt(sum(v * v for v in both) / len(both)) or 1
        peak = max(map(abs, both)) or 1
        gain = min(0.1 * 32768 / rms, 0.95 * 32768 / peak)
        filters, channels, rate, quality = f"volume={gain}", 2, 32000, 0
        # Vorbis is rough at a file's ends, so there's a bit more of the round
        # at each, which the game cuts off (`SPARE` in sound/unpack.rs).
        spare = 2 * SPARE * RATE // rate
        samples = both[-spare:] + both + both[:spare]
    else:
        mono = [(l + r) / 2 for l, r in zip(both[::2], both[1::2])]
        kind = name.rpartition("_")[0]
        if most := HIT.get(kind) or CRUNCH.get(kind):
            first, last = one_hit(mono, most, kind in CRUNCH)
            mono = mono[first:last]
        if kind in CRACK:
            mono = crack(name)
        peak = max(map(abs, mono)) or 1
        # From just before it starts to where it's faded away.
        loud = [i for i, v in enumerate(mono) if abs(v) > (0.01 if kind in CRACK else 0.03) * peak]
        first = max(loud[0] - RATE // 500, 0)
        last = min(loud[-1] + RATE // 20, len(mono))
        gain = 0.9 * 32767 / peak
        samples = array.array("h", (int(v * gain) for v in mono[first:last]))
        fade = min(0.05, len(samples) / RATE / 3)
        filters = f"afade=t=out:st={len(samples) / RATE - fade}:d={fade}"
        channels, rate, quality = 1, 44100, 3
    subprocess.run(
        [os.environ.get("FFMPEG", "ffmpeg"), "-v", "error", "-y", "-f", "s16le"]
        + ["-ar", str(RATE), "-ac", str(channels), "-i", "-", "-af", filters]
        + ["-ar", str(rate), "-c:a", "libvorbis", "-q:a", str(quality)]
        + ["-map_metadata", "-1", "-fflags", "+bitexact", str(OUT / f"{name}.ogg")],
        input=samples.tobytes(),
        check=True,
    )


def check():
    """Whether the game's sounds are those that are asked for here."""
    asked = {f"{n}_{k + 1}" for n, (_, c, _) in ONCE.items() for k in range(c)} | set(ROUND)
    there = {p.stem for p in OUT.iterdir()}
    for name in sorted(there - asked - set(SYNTHESIZED)):
        print(f"{name}: no prompt for it. Make it with ElevenLabs, or say in SYNTHESIZED why not")
    for name in sorted((asked | set(SYNTHESIZED)) - there):
        print(f"{name}: there's no such file")
    for name in sorted(n for n, why in SYNTHESIZED.items() if n in asked or not why.strip()):
        print(f"{name}: has a prompt as well, or no reason to be synthesized")
    return there == asked | set(SYNTHESIZED) and not asked & set(SYNTHESIZED) and all(
        why.strip() for why in SYNTHESIZED.values()
    )


def main():
    args = sys.argv[1:]
    if "--check" in args:
        sys.exit(not check())
    again, only = "--again" in args, "--encode" in args
    names = [a for a in args if not a.startswith("--")]
    todo = [(f"{n}_{k + 1}", s, t, False) for n, (s, c, t) in ONCE.items() for k in range(c)]
    todo += [(n, s, t, True) for n, (s, t) in ROUND.items()]
    todo = [t for t in todo if not names or t[0] in names or t[0].rpartition("_")[0] in names]
    RAW.mkdir(parents=True, exist_ok=True)
    OUT.mkdir(parents=True, exist_ok=True)

    def one(t):
        name, seconds, text, loop = t
        cost = 0
        if not only and ((again and names) or not (RAW / f"{name}.pcm").exists()):
            cost = generate(name, seconds, text, loop)
        encode(name, loop)
        return cost

    with concurrent.futures.ThreadPoolExecutor(3) as pool:
        print(sum(pool.map(one, todo)), "credits for", len(todo), "sounds")


main()
