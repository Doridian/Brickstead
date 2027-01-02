//! What each kind of animal is like, for both sides: one entry each.

use super::{Body, Species, Traits};

/// A kind of animal.
#[derive(Clone, Copy, Debug)]
pub struct Kind {
    /// What its variants are called, in order.
    pub variants: &'static [&'static str],
    /// What its young are called, if not that.
    pub young: Option<&'static str>,
    /// How large they're drawn, next to the grown.
    pub young_size: f64,
    pub traits: Traits,
    /// Times it has to be fed before it's somebody's; none if it never is.
    pub trusts_after: Option<u8>,
    /// The room it takes, standing. None for those so small, or so much in
    /// the air, that it doesn't matter.
    pub body: Option<Body>,
    /// How far before and behind its middle its feet are, if its `body`
    /// doesn't say.
    pub legs: Option<f64>,
    /// It's awake from dusk to dawn, and not by day.
    pub nocturnal: bool,
    /// Rare, and nobody's pets.
    pub big_cat: bool,
    /// It swims on top of the water.
    pub swims: bool,
    /// It takes food from people.
    pub eats: bool,
    /// It's no animal, and means harm.
    pub hostile: bool,
    /// It's on hooves.
    pub hoofed: bool,
}

const KIND: Kind = Kind {
    variants: &[],
    young: None,
    young_size: 0.5,
    traits: traits(0.0, 0.0, 0.0, 0.0, (0, 0, 0), 0.0),
    trusts_after: None,
    body: None,
    legs: None,
    nocturnal: false,
    big_cat: false,
    swims: false,
    eats: true,
    hostile: false,
    hoofed: false,
};

const FOE: Kind = Kind {
    eats: false,
    hostile: true,
    ..KIND
};

const BIG_CAT: Kind = Kind {
    nocturnal: true,
    big_cat: true,
    ..KIND
};

/// Its height and half its length, how fast it walks and runs, how far up
/// and down it steps and how deep it wades, and how shy it is (`Traits`).
const fn traits(
    tall: f64,
    long: f64,
    walk: f64,
    run: f64,
    (up, down, wade): (i64, i64, i64),
    shy: f64,
) -> Traits {
    Traits {
        tall,
        long,
        walk,
        run,
        up,
        down,
        wade,
        shy,
    }
}

/// How far its nose, its rump and its tail are from its middle, half as wide
/// as its trunk and its head are, and how high its belly is (`Body`).
const fn body(nose: f64, rump: f64, tail: f64, half: f64, brow: f64, belly: f64) -> Option<Body> {
    Some(Body {
        nose,
        rump,
        tail,
        half,
        brow,
        legs: 0.65 * rump,
        belly,
    })
}

static KINDS: [Kind; Species::ALL.len()] = {
    let mut all = [KIND; Species::ALL.len()];
    let mut k = 0;
    while k < all.len() {
        all[Species::ALL[k] as usize] = kind(Species::ALL[k]);
        k += 1;
    }
    all
};

impl Species {
    /// All there is to say of its kind.
    pub fn kind(self) -> &'static Kind {
        &KINDS[self as usize]
    }
}

/// Those of the islands in the sky.
const fn skyborn(species: Species) -> Kind {
    match species {
        Species::Unicorn => Kind {
            variants: &["unicorn", "golden unicorn", "moonlit unicorn"],
            young: Some("unicorn foal"),
            young_size: 0.55,
            traits: traits(46.0, 22.0, 46.0, 300.0, (13, 24, 6), 700.0),
            body: body(45.8, 22.0, 40.0, 8.0, 8.0, 25.0),
            hoofed: true,
            ..KIND
        },
        Species::Fairy => Kind {
            variants: &["rose fairy", "leaf fairy", "bluebell fairy", "violet fairy"],
            traits: traits(15.0, 4.0, 95.0, 260.0, (0, 0, 0), 150.0),
            eats: false,
            ..KIND
        },
        Species::Moth => Kind {
            variants: &["moon moth", "rose moth", "amber moth"],
            traits: traits(5.0, 3.0, 40.0, 100.0, (0, 0, 0), 80.0),
            nocturnal: true,
            eats: false,
            ..KIND
        },
        _ => KIND,
    }
}

/// Those that mean harm. (None of them is shy. Players walk 140 units a second
/// and run 224: on foot one gets away from all of these.)
const fn foe(species: Species) -> Kind {
    match species {
        Species::RustHound => Kind {
            variants: &["rust hound"],
            traits: traits(30.0, 21.0, 60.0, 205.0, (13, 40, 0), 0.0),
            body: body(33.0, 17.0, 30.0, 7.0, 7.0, 13.0),
            ..FOE
        },
        Species::Cinder => Kind {
            variants: &["cinder"],
            traits: traits(26.0, 12.0, 45.0, 95.0, (0, 0, 0), 0.0),
            ..FOE
        },
        Species::Wrecker => Kind {
            variants: &["wrecker"],
            traits: traits(84.0, 34.0, 55.0, 110.0, (25, 60, 0), 0.0),
            body: body(34.0, 20.0, 20.0, 22.0, 18.0, 26.0),
            ..FOE
        },
        Species::Bramble => Kind {
            variants: &["bramble", "tumbleweed"],
            traits: traits(34.0, 17.0, 40.0, 110.0, (13, 30, 4), 0.0),
            body: body(17.0, 17.0, 17.0, 17.0, 17.0, 0.0),
            ..FOE
        },
        Species::Scarecrow => Kind {
            variants: &["scarecrow"],
            traits: traits(66.0, 12.0, 40.0, 205.0, (25, 40, 8), 0.0),
            body: body(12.0, 11.0, 11.0, 11.0, 26.0, 21.0),
            ..FOE
        },
        Species::Snowman => Kind {
            variants: &["snowman"],
            traits: traits(60.0, 18.0, 35.0, 85.0, (13, 30, 4), 0.0),
            body: body(18.0, 18.0, 18.0, 17.5, 19.0, 0.0),
            ..FOE
        },
        Species::Colossus => Kind {
            variants: &["mossy colossus", "sandstone colossus", "frozen colossus"],
            traits: traits(150.0, 50.0, 45.0, 100.0, (38, 70, 50), 0.0),
            body: body(52.0, 40.0, 40.0, 48.0, 48.0, 50.0),
            ..FOE
        },
        Species::Grin => Kind {
            variants: &["grin"],
            traits: traits(50.0, 15.0, 45.0, 200.0, (13, 40, 0), 0.0),
            body: body(15.0, 14.0, 14.0, 12.0, 12.0, 0.0),
            ..FOE
        },
        Species::Wireman => Kind {
            variants: &["wireman"],
            traits: traits(64.0, 13.0, 40.0, 190.0, (13, 40, 0), 0.0),
            body: body(16.0, 11.0, 11.0, 14.0, 14.0, 24.0),
            ..FOE
        },
        // (Full, there's something of somebody's in it.)
        Species::Snatchbox => Kind {
            variants: &["snatchbox", "full snatchbox"],
            traits: traits(32.0, 15.0, 45.0, 180.0, (13, 40, 0), 0.0),
            body: body(14.0, 13.5, 13.5, 15.5, 15.5, 8.5),
            ..FOE
        },
        // (Only ever in the water.)
        Species::BathDuck => Kind {
            variants: &["bath duck"],
            traits: traits(38.0, 24.0, 35.0, 120.0, (0, 0, 4000), 0.0),
            swims: true,
            ..FOE
        },
        // (As it goes about, edge on.)
        Species::Papercut => Kind {
            variants: &["papercut", "hotel papercut"],
            traits: traits(57.0, 9.0, 40.0, 112.0, (13, 40, 0), 0.0),
            body: body(14.0, 14.0, 14.0, 2.0, 2.0, 25.0),
            ..FOE
        },
        _ => Kind {
            variants: &["witch", "wizard"],
            traits: traits(44.0, 24.0, 90.0, 190.0, (0, 0, 0), 0.0),
            ..FOE
        },
    }
}

/// Those about the flowers.
const fn insect(species: Species) -> Kind {
    match species {
        Species::Bee => Kind {
            variants: &["bee"],
            traits: traits(2.0, 1.5, 85.0, 140.0, (0, 0, 0), 0.0),
            eats: false,
            ..KIND
        },
        Species::Hive => Kind {
            variants: &["beehive"],
            traits: traits(12.0, 5.0, 0.0, 0.0, (0, 0, 0), 0.0),
            eats: false,
            ..KIND
        },
        Species::Butterfly => Kind {
            variants: &["orange butterfly", "blue butterfly", "white butterfly"],
            traits: traits(4.0, 2.0, 48.0, 110.0, (0, 0, 0), 90.0),
            eats: false,
            ..KIND
        },
        _ => KIND,
    }
}

const fn kind(species: Species) -> Kind {
    match species {
        Species::Bear => Kind {
            variants: &["brown bear", "black bear", "polar bear"],
            young: Some("bear cub"),
            traits: traits(34.0, 26.0, 42.0, 170.0, (13, 24, 14), 260.0),
            body: body(40.0, 22.0, 26.0, 12.0, 12.0, 10.0),
            ..KIND
        },
        Species::Wolf => Kind {
            variants: &["grey wolf", "white wolf"],
            traits: traits(24.0, 18.0, 70.0, 220.0, (13, 24, 8), 700.0),
            body: body(33.0, 17.0, 34.0, 7.0, 9.0, 10.0),
            nocturnal: true,
            ..KIND
        },
        Species::Coyote => Kind {
            variants: &["coyote", "desert coyote"],
            young: Some("coyote pup"),
            traits: traits(20.0, 15.0, 60.0, 210.0, (13, 24, 6), 620.0),
            body: body(28.0, 14.0, 30.0, 5.0, 7.0, 9.0),
            nocturnal: true,
            ..KIND
        },
        Species::Fox => Kind {
            variants: &["fox", "arctic fox", "desert fox"],
            young: Some("fox kit"),
            traits: traits(14.0, 12.0, 48.0, 190.0, (13, 24, 4), 520.0),
            trusts_after: Some(4),
            body: body(23.0, 11.0, 27.0, 5.0, 7.0, 5.0),
            nocturnal: true,
            ..KIND
        },
        Species::Raccoon => Kind {
            variants: &["raccoon"],
            young: Some("raccoon kit"),
            traits: traits(12.0, 9.0, 34.0, 120.0, (13, 24, 5), 330.0),
            trusts_after: Some(3),
            body: body(20.0, 10.0, 24.0, 6.0, 7.0, 4.0),
            nocturnal: true,
            ..KIND
        },
        Species::Cat => Kind {
            variants: &["wild cat", "ocelot", "sand cat"],
            traits: traits(13.0, 10.0, 40.0, 200.0, (13, 36, 2), 420.0),
            trusts_after: Some(4),
            body: body(17.0, 9.0, 21.0, 4.0, 6.0, 6.0),
            nocturnal: true,
            ..KIND
        },
        Species::Cougar => Kind {
            variants: &["cougar"],
            young: Some("cougar cub"),
            traits: traits(28.0, 21.0, 50.0, 235.0, (13, 40, 4), 620.0),
            body: body(26.0, 16.0, 37.0, 6.0, 6.0, 10.0),
            ..BIG_CAT
        },
        Species::SnowLeopard => Kind {
            variants: &["snow leopard"],
            young: Some("snow leopard cub"),
            traits: traits(25.0, 20.0, 46.0, 225.0, (13, 48, 4), 700.0),
            body: body(25.0, 15.0, 42.0, 6.0, 7.0, 7.0),
            ..BIG_CAT
        },
        Species::Cheetah => Kind {
            variants: &["cheetah"],
            young: Some("cheetah cub"),
            traits: traits(30.0, 21.0, 55.0, 420.0, (13, 24, 4), 640.0),
            body: body(26.0, 17.0, 36.0, 5.0, 5.0, 14.0),
            big_cat: true,
            ..KIND
        },
        Species::Lion => Kind {
            // The males have manes.
            variants: &["lion", "lioness"],
            young: Some("lion cub"),
            traits: traits(35.0, 27.0, 44.0, 235.0, (13, 24, 6), 420.0),
            body: body(35.0, 20.0, 43.0, 8.0, 13.0, 12.0),
            ..BIG_CAT
        },
        Species::Tiger => Kind {
            variants: &["tiger"],
            young: Some("tiger cub"),
            traits: traits(34.0, 28.0, 46.0, 230.0, (13, 30, 40), 460.0),
            body: body(36.0, 20.0, 44.0, 9.0, 10.0, 12.0),
            ..BIG_CAT
        },
        Species::Panther => Kind {
            variants: &["black panther", "leopard", "jaguar"],
            traits: traits(27.0, 21.0, 46.0, 230.0, (13, 36, 6), 600.0),
            body: body(28.0, 16.0, 37.0, 7.0, 8.0, 8.0),
            ..BIG_CAT
        },
        Species::Squirrel => Kind {
            variants: &["red squirrel", "grey squirrel"],
            traits: traits(8.0, 5.0, 65.0, 160.0, (13, 24, 1), 330.0),
            // (They're shorter, but a stud's the least there is to a slope.)
            legs: Some(10.0),
            ..KIND
        },
        Species::Rabbit => Kind {
            variants: &["rabbit", "white rabbit", "desert rabbit"],
            young: Some("bunny"),
            traits: traits(9.0, 6.0, 34.0, 235.0, (13, 24, 1), 380.0),
            // (They're shorter, but a stud's the least there is to a slope.)
            legs: Some(10.0),
            ..KIND
        },
        Species::Hedgehog => Kind {
            variants: &["hedgehog"],
            traits: traits(7.0, 5.0, 15.0, 34.0, (13, 13, 2), 170.0),
            // (They're shorter, but a stud's the least there is to a slope.)
            legs: Some(10.0),
            nocturnal: true,
            ..KIND
        },
        Species::Skunk => Kind {
            variants: &["skunk"],
            young: Some("skunk kit"),
            // (It needn't hurry.)
            traits: traits(11.0, 8.0, 25.0, 80.0, (13, 24, 4), 330.0),
            body: body(15.0, 9.0, 25.0, 5.0, 5.0, 3.0),
            nocturnal: true,
            ..KIND
        },
        Species::Deer => Kind {
            // Of each kind, a hind and a stag.
            variants: &["deer", "stag", "reindeer", "reindeer bull"],
            young: Some("fawn"),
            young_size: 0.58,
            traits: traits(36.0, 18.0, 40.0, 260.0, (13, 24, 6), 850.0),
            body: body(39.0, 18.0, 23.0, 7.0, 13.0, 20.0),
            hoofed: true,
            ..KIND
        },
        Species::Duck => Kind {
            variants: &["duck", "drake"],
            young: Some("duckling"),
            traits: traits(9.0, 6.0, 26.0, 85.0, (13, 24, 4000), 300.0),
            swims: true,
            ..KIND
        },
        Species::Parrot => Kind {
            variants: &["scarlet macaw", "blue macaw", "green parrot"],
            traits: traits(9.0, 5.0, 200.0, 280.0, (5, 12, 0), 330.0),
            trusts_after: Some(3),
            ..KIND
        },
        Species::Songbird => Kind {
            variants: &["robin", "blue tit", "goldfinch"],
            traits: traits(6.0, 3.0, 170.0, 240.0, (5, 12, 0), 300.0),
            ..KIND
        },
        Species::Crow => Kind {
            variants: &["crow"],
            traits: traits(9.0, 5.0, 185.0, 260.0, (5, 12, 1), 340.0),
            ..KIND
        },
        Species::Gull => Kind {
            variants: &["seagull"],
            young: Some("young seagull"),
            // (Only their feathers show they're young.)
            young_size: 1.0,
            traits: traits(10.0, 6.0, 125.0, 235.0, (13, 24, 4000), 250.0),
            swims: true,
            ..KIND
        },
        Species::Sea => Kind {
            variants: &super::band::sea::NAMES,
            // (Each kind has its own: `band::sea::Kind::swims`.)
            traits: traits(6.0, 8.0, 40.0, 150.0, (0, 0, 4000), 0.0),
            ..KIND
        },
        Species::Flock => Kind {
            variants: &super::band::air::NAMES,
            // (Each kind has its own: `band::air::Kind::traits`.)
            traits: traits(8.0, 8.0, 270.0, 330.0, (0, 0, 0), 0.0),
            eats: false,
            ..KIND
        },
        Species::Bee | Species::Hive | Species::Butterfly => insect(species),
        Species::RustHound | Species::Cinder | Species::Wrecker | Species::Witch => foe(species),
        Species::Bramble | Species::Scarecrow | Species::Snowman | Species::Colossus => {
            foe(species)
        }
        Species::Grin | Species::Wireman => foe(species),
        Species::Papercut | Species::BathDuck | Species::Snatchbox => foe(species),
        Species::Unicorn | Species::Fairy | Species::Moth => skyborn(species),
    }
}
