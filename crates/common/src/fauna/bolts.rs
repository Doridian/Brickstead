//! What foes throw: embers, snowballs and boulders in an arc, or a slow star
//! straight ahead.
//! Players are told of it once, as it leaves; where it goes from there both
//! sides work out the same way.

use glam::DVec3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, bitcode::Encode, bitcode::Decode)]
pub enum BoltKind {
    /// A cinder's: it comes down where one stood, and bursts there.
    Ember,
    /// A witch's: it goes straight, till it meets somebody or something.
    Star,
    /// A snowman's: it comes down where one stood.
    Snowball,
    /// A colossus's, as large as whoever it's thrown at: the same.
    Boulder,
}

impl BoltKind {
    /// How hard it falls (units a second, each second).
    fn weight(self) -> f64 {
        match self {
            Self::Ember | Self::Snowball => 600.0,
            Self::Star => 0.0,
            Self::Boulder => 500.0,
        }
    }

    /// How fast it goes over the ground (units a second).
    fn speed(self) -> f64 {
        match self {
            Self::Ember | Self::Snowball => 420.0,
            Self::Star | Self::Boulder => 380.0,
        }
    }

    /// Seconds till it's burnt out.
    pub fn lasts(self) -> f64 {
        match self {
            Self::Ember | Self::Snowball => 3.0,
            Self::Boulder => 4.0,
            Self::Star => 5.0,
        }
    }

    /// How near (units) one has to be to where it bursts, or goes by.
    pub fn reach(self) -> f64 {
        match self {
            Self::Ember => 52.0,
            Self::Star => 24.0,
            Self::Snowball => 34.0,
            Self::Boulder => 76.0,
        }
    }
}

/// One as it's thrown.
#[derive(Clone, Copy, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Bolt {
    pub kind: BoltKind,
    from: [f64; 3],
    /// How fast it leaves (units a second).
    way: [f32; 3],
}

impl Bolt {
    /// One from `from`, to be at `to` in a while.
    pub fn new(kind: BoltKind, from: DVec3, to: DVec3) -> Self {
        let secs = Self::takes(kind, from, to);
        let up = DVec3::Y * 0.5 * kind.weight() * secs;
        let way = (to - from) / secs + up;
        Self {
            kind,
            from: from.to_array(),
            way: way.as_vec3().to_array(),
        }
    }

    /// Seconds one takes from `from` to `to`: never too few to step aside.
    pub fn takes(kind: BoltKind, from: DVec3, to: DVec3) -> f64 {
        (from.distance(to) / kind.speed()).max(0.6)
    }

    /// Where it is after `secs`.
    pub fn at(&self, secs: f64) -> DVec3 {
        let fall = DVec3::Y * 0.5 * self.kind.weight() * secs * secs;
        DVec3::from_array(self.from) + glam::Vec3::from_array(self.way).as_dvec3() * secs - fall
    }

    /// Whether it's something there can be.
    pub fn sane(&self) -> bool {
        self.from.iter().all(|v| v.is_finite()) && self.way.iter().all(|v| v.is_finite())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_comes_down_where_it_was_thrown_at() {
        let from = DVec3::new(1e7, 90.0, -40.0);
        for (kind, far) in [
            (BoltKind::Ember, 700.0),
            (BoltKind::Ember, 60.0),
            (BoltKind::Star, 900.0),
            (BoltKind::Snowball, 500.0),
            (BoltKind::Boulder, 1000.0),
        ] {
            let to = from + DVec3::new(far, -80.0, 0.3 * far);
            let bolt = Bolt::new(kind, from, to);
            let secs = Bolt::takes(kind, from, to);
            assert!(secs >= 0.6, "there's time to step aside");
            assert!(bolt.at(secs).distance(to) < 0.1, "{}", bolt.at(secs) - to);
            assert_eq!(bolt.at(0.0), from);
        }
    }
}
