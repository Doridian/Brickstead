//! `/report <text>` (native only): a dev aid for bug reports. It saves
//! what the player is looking at, where they are and in which world, with
//! their words, in a folder of its own under `reports/` (or
//! `$SUPERBRICK_REPORTS`), so whoever looks into it can go and see:
//! `report.md` and `shot.png` (the next frame drawn).

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// What a report says besides the player's words.
pub struct Facts {
    /// The world: its name and folder, or the server joined.
    pub world: String,
    pub seed: Option<u64>,
    /// Camera position, lattice units, and yaw and pitch in radians.
    pub pos: glam::DVec3,
    pub yaw: f32,
    pub pitch: f32,
    /// The time, in days.
    pub day: f64,
    pub weather: String,
    pub walking: bool,
}

/// Where reports go.
fn root() -> PathBuf {
    std::env::var_os("SUPERBRICK_REPORTS")
        .unwrap_or_else(|| "reports".into())
        .into()
}

/// A UTC date and time from seconds since 1970: ("2026-12-21", "10:12:45").
fn civil(secs: u64) -> (String, String) {
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    // Howard Hinnant's days-to-civil.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (
        format!("{y:04}-{m:02}-{d:02}"),
        format!("{:02}:{:02}:{:02}", rem / 3600, rem % 3600 / 60, rem % 60),
    )
}

/// Write the report's text and make its folder; returns where the
/// screenshot should go.
pub fn write(text: &str, f: &Facts) -> std::io::Result<PathBuf> {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (date, time) = civil(secs);
    let mut dir = root().join(format!("{date}_{}", time.replace(':', "")));
    // Two in one second get folders of their own.
    let mut n = 1;
    while dir.exists() {
        n += 1;
        dir = root().join(format!("{date}_{}-{n}", time.replace(':', "")));
    }
    std::fs::create_dir_all(&dir)?;
    let m = f.pos / 100.0;
    let (yaw, pitch) = (f.yaw.to_degrees(), f.pitch.to_degrees());
    let minutes = (f.day.rem_euclid(1.0) * 24.0 * 60.0) as u32;
    let seed = f.seed.map_or("unknown".into(), |s| s.to_string());
    let body = format!(
        "# Report, {date} {time} UTC\n\n\
         {text}\n\n\
         - World: {world}, seed {seed}, worldgen version {gen}\n\
         - Build: {version}\n\
         - At: x {mx:.2}, y {my:.2}, z {mz:.2} m (units {ux:.0}, {uy:.0}, {uz:.0}), \
         yaw {yaw:.1}°, pitch {pitch:.1}°, {mode}\n\
         - Time of day: {hh:02}:{mm:02} ({day:.3}), weather {weather}\n\
         - Screenshot: shot.png\n\n\
         To look again (a fresh copy of the world, or a new one with its seed):\n\n\
         ```\nSUPERBRICK_SEED={seed} SUPERBRICK_DAY={day:.3} SUPERBRICK_CAMERA=\"@{ux:.0},{uy:.0},{uz:.0},{yaw:.1},{pitch:.1}\"\n```\n\n\
         In game: `/tp {mx:.2} {my:.2} {mz:.2}`\n",
        world = f.world,
        gen = superbrick_common::worldgen::GEN_VERSION,
        version = env!("CARGO_PKG_VERSION"),
        mx = m.x,
        my = m.y,
        mz = m.z,
        ux = f.pos.x,
        uy = f.pos.y,
        uz = f.pos.z,
        mode = if f.walking { "walking" } else { "flying" },
        hh = minutes / 60,
        mm = minutes % 60,
        // (The moon is as it was, too.)
        day = f.day.rem_euclid(superbrick_common::sky::MONTH),
        weather = f.weather,
    );
    std::fs::write(dir.join("report.md"), body)?;
    Ok(dir.join("shot.png"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_civil() {
        assert_eq!(civil(0), ("1970-01-01".into(), "00:00:00".into()));
        assert_eq!(
            civil(1_798_020_765),
            ("2026-12-23".into(), "10:12:45".into())
        );
        assert_eq!(civil(951_782_400), ("2000-02-29".into(), "00:00:00".into()));
    }
}
