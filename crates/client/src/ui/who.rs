//! Who's here, held up over the game: their names, and how long what they do
//! takes to reach the server and back.

use glam::Vec2;

use super::{CELL, UiRect, outline, text, text_width};

/// Somebody who's here.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub name: String,
    pub you: bool,
    /// It's their computer the world runs on.
    pub host: bool,
    pub op: bool,
    pub spectates: bool,
    /// There and back, in milliseconds.
    pub ping: Option<u16>,
}

impl Row {
    /// The ping, for people to read. (To one's own computer there's none.)
    pub fn distance(&self) -> String {
        match self.ping {
            _ if self.host => "host".into(),
            Some(0) => "<1 ms".into(),
            Some(ms) => format!("{ms} ms"),
            None => "?".into(),
        }
    }

    fn marks(&self) -> &'static str {
        // (That a host may do all an op may goes without saying.)
        match (self.op && !self.host, self.spectates) {
            (true, true) => "op, spectating",
            (true, false) => "op",
            (false, true) => "spectating",
            (false, false) => "",
        }
    }

    /// Green, yellow, orange or red, the longer it takes.
    fn colour(&self) -> [f32; 3] {
        match self.ping {
            _ if self.host => PLAIN,
            None => PLAIN,
            Some(..=60) => [0.45, 0.95, 0.45],
            Some(..=120) => [0.95, 0.9, 0.4],
            Some(..=250) => [1.0, 0.65, 0.25],
            Some(_) => [1.0, 0.4, 0.35],
        }
    }
}

const PLAIN: [f32; 3] = [0.75; 3];
const OWN: [f32; 3] = [1.0, 0.95, 0.75];

/// Font pixels across a column: a name of 16 letters, marks of 14 and a
/// ping of 7, and between and round them.
const COLUMN: f32 = 39.0 * CELL.x + ROUND;
const ROUND: f32 = 14.0;
/// And from one row to the next.
const LINE: f32 = CELL.y + 2.0;
/// How much of the window's height it may take, and where it starts.
const MOST: f32 = 0.76;
const TOP: f32 = 0.05;

/// The list of `rows` on a window of `size` pixels: as big as they all go on
/// it, and else as many as do.
pub fn draw(size: Vec2, rows: &[Row]) -> Vec<UiRect> {
    // Columns and rows there's room for with font pixels of `px`, besides the
    // heading's.
    let room = |px: f32| {
        let across = (size.x * 0.96 / (COLUMN * px)).floor().max(1.0);
        let down = (size.y * MOST / (LINE * px)).floor() - 2.0;
        (across as usize, down.max(1.0) as usize)
    };
    let widest = (size.x / (COLUMN + 2.0)).floor();
    let most = (size.y / 240.0).floor().min(widest).clamp(1.0, 4.0);
    let least = most.min(2.0);
    let holds = |px: f32| {
        let (across, down) = room(px);
        across * down >= rows.len()
    };
    let mut px = most;
    while px > least && !holds(px) {
        px -= 1.0;
    }
    let (across, down) = room(px);
    let shown = match rows.len() {
        n if n <= across * down => n,
        // (The last place says how many more there are.)
        _ => across * down - 1,
    };
    let places = if shown < rows.len() { shown + 1 } else { shown };
    let columns = places.div_ceil(down).max(1);
    let deep = places.min(down);

    let mut out = Vec::new();
    let panel = Vec2::new(columns as f32 * COLUMN, (deep as f32 + 1.5) * LINE + 6.0) * px;
    let min = Vec2::new((size.x - panel.x) / 2.0, size.y * TOP).floor();
    out.push(UiRect::srgb(min, panel, [0.03, 0.04, 0.08], 0.88));
    outline(&mut out, min, panel, px / 2.0, [0.55, 0.6, 0.8], 0.9);
    let heading = match rows.len() {
        1 => "1 player here".to_string(),
        n => format!("{n} players here"),
    };
    let left = (panel.x - text_width(&heading, px)) / 2.0;
    text(&mut out, min + Vec2::new(left, 3.0 * px), &heading, px, OWN);

    let place = |k: usize| {
        let (column, row) = (k / down, k % down);
        let at = Vec2::new(
            column as f32 * COLUMN + ROUND / 2.0,
            (row as f32 + 1.5) * LINE + 3.0,
        );
        min + at * px
    };
    let right = (COLUMN - ROUND) * px;
    for (k, row) in rows.iter().take(shown).enumerate() {
        let at = place(k);
        let name: String = row.name.chars().take(16).collect();
        text(
            &mut out,
            at,
            &name,
            px,
            if row.you { OWN } else { [1.0; 3] },
        );
        let marks = Vec2::new(17.0 * CELL.x * px, 0.0);
        text(&mut out, at + marks, row.marks(), px, PLAIN);
        let ping = row.distance();
        let end = Vec2::new(right - text_width(&ping, px), 0.0);
        text(&mut out, at + end, &ping, px, row.colour());
    }
    if shown < rows.len() {
        let more = format!("and {} more", rows.len() - shown);
        text(&mut out, place(shown), &more, px, PLAIN);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(n: usize) -> Vec<Row> {
        let row = |k: usize| Row {
            name: format!("SomebodyWithName{k}"),
            you: k == 0,
            op: true,
            spectates: true,
            ping: Some(9999),
            ..Row::default()
        };
        (0..n).map(row).collect()
    }

    #[test]
    fn however_many_are_here_the_list_stays_on_the_window() {
        for (w, h) in [
            (640.0, 480.0),
            (1280.0, 720.0),
            (3840.0, 2160.0),
            (642.0, 1390.0),
            (1390.0, 642.0),
        ] {
            for n in [1, 2, 17, 40, 100, 1000] {
                for r in draw(Vec2::new(w, h), &rows(n)) {
                    let [x, y, rw, rh] = r.rect;
                    let on = x >= 0.0 && y >= 0.0 && x + rw <= w && y + rh <= h;
                    assert!(on, "{n} at {w}x{h}: {:?}", r.rect);
                }
            }
        }
    }

    #[test]
    fn a_ping_is_said_in_words_as_well_as_by_its_colour() {
        let row = |ping, host| Row {
            ping,
            host,
            ..Row::default()
        };
        assert_eq!(row(Some(42), false).distance(), "42 ms");
        assert_eq!(row(None, true).distance(), "host");
        assert_eq!(row(None, false).distance(), "?");
        let colours = [20, 100, 200, 900].map(|ms| row(Some(ms), false).colour());
        for k in 1..4 {
            assert_ne!(colours[k - 1], colours[k]);
        }
    }
}
