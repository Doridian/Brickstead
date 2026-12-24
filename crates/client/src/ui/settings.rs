//! The settings of a piece (§5.3, §5.5), opened by using one. A motor sets
//! how fast it turns and how hard it can push (and shows the power that
//! draws); an attenuator or amplifier how much it weakens or strengthens a
//! signal, by a share of it or a fixed amount; a key sensor which key it
//! reads, of all there are to press or click, and the level it drives its
//! fibres at while that's held. Each slider's steps are the setting's; the
//! brick's state keeps them.

use glam::Vec2;
use superbrick_common::kinetic::{
    MOTOR_LOAD, MotorSetting, SPEED_STEP, SPEED_STEPS, TORQUE_STEP, TORQUE_STEPS,
};
use superbrick_common::power::{
    self, BATTERY, GAIN_STEPS, Gain, Key, LEVEL_STEP, LEVEL_STEPS, PANEL, key_level, key_state,
};
use superbrick_common::shape::{ShapeId, ShapeRegistry};
use superbrick_common::world::Brick;
use winit::keyboard::KeyCode;

use crate::ui::{self, UiRect};

const WIDTH: f32 = 640.0;
const PAD: f32 = 20.0;
const TOP: f32 = 56.0;
/// Each slider's row: its label, then its track.
const ROW: f32 = 64.0;
const LABEL: f32 = 22.0;
const TRACK: f32 = 18.0;
/// Each line of text under the sliders.
const LINE: f32 = 22.0;
const FOOT: f32 = 46.0;
/// A key sensor's keys: how many side by side, how big, and how far apart.
const COLS: usize = 11;
const CELL: f32 = 46.0;
const GAP: f32 = 6.0;
/// Room kept for the hotbar under them, in pixels.
const HOTBAR: f32 = 160.0;

const WHITE: [f32; 3] = [0.95, 0.95, 0.95];
const GOLD: [f32; 3] = [1.0, 0.82, 0.35];
const DIM: [f32; 3] = [0.65, 0.68, 0.74];
const WARM: [f32; 3] = [1.0, 0.55, 0.3];

const HINT: &str = "Arrows or drag to set.";
const KEYS_HINT: &str = "Press or click a key.";

/// The pieces with settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Motor,
    Attenuator,
    Amplifier,
    KeySensor,
}

/// Which of those bricks of `shape` are, if any.
pub fn kind(reg: &ShapeRegistry, shape: ShapeId) -> Option<Kind> {
    match reg.get(shape)?.name.as_str() {
        "motor" => Some(Kind::Motor),
        "attenuator" => Some(Kind::Attenuator),
        "amplifier" => Some(Kind::Amplifier),
        _ => power::configurable(reg, shape).then_some(Kind::KeySensor),
    }
}

/// A slider: what it says, how many steps it has, and which (from 1) it's
/// at.
#[derive(Clone, Debug, PartialEq)]
struct Spec {
    label: String,
    steps: u8,
    at: u8,
}

/// How a line of text under the sliders is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tone {
    Dim,
    Gold,
    Warm,
}

/// What a panel shows for a piece set to `state`.
#[derive(Clone, Debug, PartialEq)]
struct View {
    title: String,
    sliders: Vec<Spec>,
    lines: Vec<(String, Tone)>,
}

/// What the panel for `kind` set to `state` shows.
fn view(kind: Kind, state: u32) -> View {
    match kind {
        Kind::Motor => {
            let m = MotorSetting::from_state(state).unwrap_or_default();
            let watts = m.power();
            View {
                title: "Motor".into(),
                sliders: vec![
                    Spec {
                        label: format!(
                            "Speed: {:.2} turns/s  ({} to {})",
                            m.turns(),
                            SPEED_STEP,
                            SPEED_STEP * SPEED_STEPS as f32
                        ),
                        steps: SPEED_STEPS,
                        at: m.speed,
                    },
                    Spec {
                        label: format!(
                            "Max torque: {:.1} Nm  ({} to {})",
                            m.torque(),
                            TORQUE_STEP,
                            TORQUE_STEP * TORQUE_STEPS as f32
                        ),
                        steps: TORQUE_STEPS,
                        at: m.torque,
                    },
                ],
                lines: vec![
                    (
                        format!("Draws {watts:.2} W at full signal  (as built {MOTOR_LOAD:.0} W)"),
                        if watts > MOTOR_LOAD * 1.01 {
                            Tone::Warm
                        } else {
                            Tone::Gold
                        },
                    ),
                    (
                        format!(
                            "A 2x2 battery lasts {:.1} days. A sunlit panel: {PANEL:.0} W",
                            4.0 * BATTERY / watts
                        ),
                        Tone::Dim,
                    ),
                    (
                        "Power goes with speed x torque; gears trade them.".into(),
                        Tone::Dim,
                    ),
                    (
                        "Its signal sets its speed; below 0 it turns back.".into(),
                        Tone::Dim,
                    ),
                ],
            }
        }
        Kind::Attenuator | Kind::Amplifier => {
            let g = Gain::from_state(state).unwrap_or_default();
            let up = kind == Kind::Amplifier;
            let pct = |v: f32| format!("{:+.0}%", v * 100.0);
            let how = |v: f32| pct(if up { g.up(v) } else { g.down(v) });
            let amount = (g.amount() * 100.0).round();
            View {
                title: if up { "Amplifier" } else { "Attenuator" }.into(),
                sliders: vec![
                    Spec {
                        label: if g.fixed {
                            "Mode: by a fixed amount".into()
                        } else {
                            "Mode: by a share of the signal".into()
                        },
                        steps: 2,
                        at: 1 + g.fixed as u8,
                    },
                    Spec {
                        label: match (g.fixed, up) {
                            (true, false) => format!("Takes {amount}% off it  (5 to 100)"),
                            (true, true) => format!("Adds {amount}% to it  (5 to 100)"),
                            (false, false) => format!("Takes {amount}% of it off  (5 to 100)"),
                            (false, true) => format!("Adds {amount}% of it on  (5 to 100)"),
                        },
                        steps: GAIN_STEPS,
                        at: g.step,
                    },
                ],
                lines: vec![
                    (
                        format!(
                            "In +100% -> {}, +50% -> {}, -50% -> {}",
                            how(1.0),
                            how(0.5),
                            how(-0.5)
                        ),
                        Tone::Gold,
                    ),
                    (
                        "Reads its back, drives its front: one way only.".into(),
                        Tone::Dim,
                    ),
                    (
                        if up {
                            "Needs power. Never past +-100%.".into()
                        } else {
                            "Needs no power. Never past 0.".into()
                        },
                        Tone::Dim,
                    ),
                ],
            }
        }
        Kind::KeySensor => {
            let level = key_level(state);
            View {
                title: format!("Key sensor: reads {}", Key::of_state(state).name()),
                sliders: vec![Spec {
                    label: format!("Drives {:+.0}% while held", level * 100.0),
                    steps: LEVEL_STEPS as u8 + 1,
                    at: level_step(level),
                }],
                lines: Vec::new(),
            }
        }
    }
}

/// The step along a key sensor's slider for `level` (from -1, at step 1,
/// to 1), and the level at a step.
pub fn level_step(level: f32) -> u8 {
    ((level + 1.0) / LEVEL_STEP).round() as u8 + 1
}

fn step_level(step: u8) -> f32 {
    (step.max(1) - 1) as f32 * LEVEL_STEP - 1.0
}

/// `state` for `kind` with slider `k` at `step` (within its limits).
fn set(kind: Kind, state: u32, k: usize, step: u8) -> u32 {
    match kind {
        Kind::Motor => {
            let m = MotorSetting::from_state(state).unwrap_or_default();
            let m = match k {
                0 => MotorSetting {
                    speed: step.clamp(1, SPEED_STEPS),
                    ..m
                },
                _ => MotorSetting {
                    torque: step.clamp(1, TORQUE_STEPS),
                    ..m
                },
            };
            m.state()
        }
        Kind::Attenuator | Kind::Amplifier => {
            let g = Gain::from_state(state).unwrap_or_default();
            let g = match k {
                0 => Gain {
                    fixed: step >= 2,
                    ..g
                },
                _ => Gain {
                    step: step.clamp(1, GAIN_STEPS),
                    ..g
                },
            };
            g.state()
        }
        Kind::KeySensor => key_state(Key::of_state(state), step_level(step)),
    }
}

/// `state` for `kind` with slider `k` moved `by` steps.
fn nudge(kind: Kind, state: u32, k: usize, by: i32) -> u32 {
    let Some(spec) = view(kind, state).sliders.get(k).cloned() else {
        return state;
    };
    let step = (spec.at as i32 + by).clamp(1, spec.steps as i32) as u8;
    set(kind, state, k, step)
}

/// Where along a slider of `steps` (0 to 1 across its track) the mouse
/// is, as a step.
fn step_at(steps: u8, along: f32) -> u8 {
    let n = steps as f32;
    (1.0 + (along.clamp(0.0, 1.0) * (n - 1.0)).round()) as u8
}

/// Draw slider `spec`, its track at `at` of `size` (its label above it),
/// at scale `s`: lit while it's hovered or chosen, outlined while chosen.
fn draw_slider(
    out: &mut Vec<UiRect>,
    at: Vec2,
    size: Vec2,
    s: f32,
    spec: &Spec,
    lit: bool,
    focus: bool,
) {
    let px = (2.0 * s).round().max(1.0);
    let line = (2.0 * s).max(1.0);
    ui::text(
        out,
        at - Vec2::new(0.0, LABEL - 4.0) * s,
        &spec.label,
        px,
        if lit { WHITE } else { DIM },
    );
    // The track, a tick at each step, filled up to the setting.
    let mid = at + Vec2::new(0.0, size.y / 2.0 - line);
    out.push(UiRect::srgb(
        mid,
        Vec2::new(size.x, 2.0 * line),
        [1.0; 3],
        0.18,
    ));
    let n = spec.steps.max(2);
    let x = |step: u8| at.x + size.x * (step.max(1) - 1) as f32 / (n - 1) as f32;
    // Many steps: ticks at every fifth.
    let every = if n > 24 { 5 } else { 1 };
    for step in (1..=n).filter(|k| (k - 1) % every == 0) {
        let tick = Vec2::new(x(step) - line / 2.0, at.y + size.y * 0.3);
        out.push(UiRect::srgb(
            tick,
            Vec2::new(line, size.y * 0.4),
            [1.0; 3],
            0.25,
        ));
    }
    out.push(UiRect::srgb(
        mid,
        Vec2::new(x(spec.at) - at.x, 2.0 * line),
        GOLD,
        0.9,
    ));
    let knob = Vec2::new(10.0 * s, size.y);
    let k_at = Vec2::new(x(spec.at) - knob.x / 2.0, at.y);
    out.push(UiRect::srgb(
        k_at,
        knob,
        if lit { GOLD } else { WHITE },
        1.0,
    ));
    if focus {
        ui::outline(out, k_at - line, knob + 2.0 * line, line, WHITE, 0.9);
    }
}

/// Whether `at` is on a slider whose track is at `min` of `size`, at
/// scale `s` (its label above counts too).
fn on_slider(at: Vec2, min: Vec2, size: Vec2, s: f32) -> bool {
    let d = at - min;
    d.x >= -6.0 * s && d.x <= size.x + 6.0 * s && d.y >= -LABEL * s && d.y <= size.y + 4.0 * s
}

/// Each key's column and row, the keyboard's and then (from a row of its
/// own) a gamepad's, and how many rows that takes.
fn key_grid() -> (Vec<(Key, usize, usize)>, usize) {
    let (mut col, mut row) = (0, 0);
    let mut out = Vec::new();
    let mut last_pad = false;
    for k in Key::all() {
        if (col == COLS) || (k.is_pad() && !last_pad && col > 0) {
            (col, row) = (0, row + 1);
        }
        last_pad = k.is_pad();
        out.push((k, col, row));
        col += 1;
    }
    (out, row + 1)
}

/// Where all of a panel goes: its corner and size, how much bigger than
/// designed it's drawn (to stay legible on a big screen and fit on a small
/// one), each slider's track (corner and size), and each key's cell.
struct Layout {
    min: Vec2,
    size: Vec2,
    scale: f32,
    tracks: Vec<(Vec2, Vec2)>,
    keys: Vec<(Key, Vec2)>,
}

impl Layout {
    fn new(size: Vec2, kind: Kind, view: &View) -> Self {
        match kind {
            Kind::KeySensor => Self::keys(size),
            _ => Self::sliders(size, view),
        }
    }

    fn sliders(size: Vec2, view: &View) -> Self {
        let s = (size.y / 720.0).clamp(0.75, 2.0).min(size.x * 0.95 / WIDTH);
        // Its text is drawn in whole pixels: wide enough for that.
        let wide = s.max((2.0 * s).round().max(1.0) / 2.0);
        let n = view.sliders.len() as f32;
        let lines = view.lines.len() as f32;
        let panel = Vec2::new(WIDTH * wide, (TOP + n * ROW + lines * LINE + FOOT) * s);
        let min = ((size - panel) / 2.0).floor();
        let track = |k| {
            (
                min + Vec2::new(PAD, TOP + k as f32 * ROW + LABEL) * s,
                Vec2::new(WIDTH * wide - 2.0 * PAD * s, TRACK * s),
            )
        };
        Self {
            min,
            size: panel,
            scale: s,
            tracks: (0..view.sliders.len()).map(track).collect(),
            keys: Vec::new(),
        }
    }

    /// The keys, and one slider under them. Clear of the hotbar below; its
    /// text, in whole pixels, is up to a third bigger than the rest at the
    /// smallest scale.
    fn keys(size: Vec2) -> Self {
        const TOP: f32 = 64.0;
        const FOOT: f32 = 34.0;
        let (keys, rows) = key_grid();
        let inner = Vec2::new(COLS as f32, rows as f32) * (CELL + GAP) - GAP;
        let whole = inner + Vec2::new(2.0 * PAD, TOP + ROW + FOOT + PAD);
        let s = (size.y / 720.0)
            .clamp(0.75, 2.0)
            .min(size.x * 0.95 / whole.x)
            .min((size.y - HOTBAR) * 0.95 / whole.y);
        let min = ((size - whole * s) / 2.0).floor();
        let cell = |(k, col, row): (Key, usize, usize)| {
            let at = Vec2::new(col as f32, row as f32) * (CELL + GAP);
            (k, min + (Vec2::new(PAD, TOP) + at) * s)
        };
        Self {
            min,
            size: whole * s,
            scale: s,
            tracks: vec![(
                min + Vec2::new(PAD, TOP + inner.y + PAD + LABEL) * s,
                Vec2::new(inner.x, TRACK) * s,
            )],
            keys: keys.into_iter().map(cell).collect(),
        }
    }
}

/// What's under the mouse: a key, or a slider and the step along it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    Key(Key),
    Slider(usize, u8),
}

/// The panel, open on one piece. What's done to it says how that's to be
/// set from then on, given how it is.
pub struct Panel {
    /// The piece, as it was when opened (its setting may change since).
    pub brick: Brick,
    kind: Kind,
    /// Where the mouse is, in pixels.
    pub cursor: Option<Vec2>,
    /// The slider the arrow keys move.
    focus: usize,
    /// The slider being dragged, while the mouse button is down.
    dragging: Option<usize>,
}

impl Panel {
    pub fn new(brick: Brick, kind: Kind) -> Self {
        Self {
            brick,
            kind,
            cursor: None,
            focus: 0,
            dragging: None,
        }
    }

    /// Whether the mouse is on the panel at all.
    pub fn holds(&self, size: Vec2, state: u32) -> bool {
        let l = Layout::new(size, self.kind, &view(self.kind, state));
        let on = |c: Vec2| c.cmpge(l.min).all() && c.cmplt(l.min + l.size).all();
        self.cursor.is_some_and(on)
    }

    fn hover(&self, size: Vec2, state: u32) -> Option<Hit> {
        let view = view(self.kind, state);
        self.hit(&Layout::new(size, self.kind, &view), &view)
    }

    fn hit(&self, l: &Layout, view: &View) -> Option<Hit> {
        let at = self.cursor?;
        let slider = l.tracks.iter().enumerate().find_map(|(k, &(min, sz))| {
            let step = step_at(view.sliders[k].steps, (at.x - min.x) / sz.x);
            on_slider(at, min, sz, l.scale).then_some(Hit::Slider(k, step))
        });
        slider.or_else(|| {
            let on = |min: Vec2| {
                let d = at - min;
                d.cmpge(Vec2::ZERO).all() && d.cmplt(Vec2::splat(CELL * l.scale)).all()
            };
            l.keys.iter().find(|k| on(k.1)).map(|k| Hit::Key(k.0))
        })
    }

    /// Clicked where the mouse is: a slider's held from then on.
    pub fn press(&mut self, size: Vec2, state: u32) -> Option<u32> {
        match self.hover(size, state)? {
            Hit::Key(k) => self.read_key(k, state),
            Hit::Slider(k, step) => {
                self.focus = k;
                self.dragging = Some(k);
                Some(self.slide(k, step, state))
            }
        }
    }

    pub fn release(&mut self) {
        self.dragging = None;
    }

    /// The mouse moved: a slider held goes with it.
    pub fn drag(&self, size: Vec2, state: u32) -> Option<u32> {
        let (k, at) = (self.dragging?, self.cursor?);
        let view = view(self.kind, state);
        let (min, sz) = *Layout::new(size, self.kind, &view).tracks.get(k)?;
        let step = step_at(view.sliders[k].steps, (at.x - min.x) / sz.x);
        Some(self.slide(k, step, state))
    }

    /// Slider `k` put at `step`.
    pub fn slide(&self, k: usize, step: u8, state: u32) -> u32 {
        set(self.kind, state, k, step)
    }

    /// A key sensor set to read `key`, at the level it has.
    pub fn read_key(&self, key: Key, state: u32) -> Option<u32> {
        (self.kind == Kind::KeySensor).then(|| key_state(key, key_level(state)))
    }

    /// A key pressed: the one a key sensor's to read, or else left and
    /// right move the chosen slider a step, up and down choose another.
    pub fn key(&mut self, code: KeyCode, repeat: bool, state: u32) -> Option<u32> {
        if self.kind == Kind::KeySensor {
            let key = crate::input::keys::of(code).filter(|_| !repeat)?;
            return self.read_key(key, state);
        }
        let count = view(self.kind, state).sliders.len();
        let by = match code {
            KeyCode::ArrowLeft | KeyCode::KeyA => -1,
            KeyCode::ArrowRight | KeyCode::KeyD => 1,
            KeyCode::ArrowDown | KeyCode::KeyS | KeyCode::Tab => {
                self.focus = (self.focus + 1) % count;
                return None;
            }
            KeyCode::ArrowUp | KeyCode::KeyW => {
                self.focus = (self.focus + count - 1) % count;
                return None;
            }
            _ => return None,
        };
        Some(nudge(self.kind, state, self.focus, by))
    }

    /// The panel for a screen `size`, showing the piece set to `state`.
    /// `key` shuts it.
    pub fn draw(&self, size: Vec2, state: u32, key: &str) -> Vec<UiRect> {
        let view = view(self.kind, state);
        let l = Layout::new(size, self.kind, &view);
        let s = l.scale;
        let px = (2.0 * s).round().max(1.0);
        let line = (2.0 * s).max(1.0);
        let mut out = Vec::new();
        out.push(UiRect::srgb(l.min, l.size, [0.04, 0.05, 0.07], 0.93));
        ui::outline(&mut out, l.min, l.size, line, [1.0; 3], 0.14);
        let title_at = l.min + Vec2::new(PAD, 18.0) * s;
        ui::text(&mut out, title_at, &view.title, px, WHITE);
        let hit = self.hit(&l, &view);
        let sensor = self.kind == Kind::KeySensor;
        for (k, (at, sz)) in l.tracks.iter().enumerate() {
            let over = matches!(hit, Some(Hit::Slider(h, _)) if h == k);
            // (With one there's nothing to choose.)
            let focus = !sensor && self.focus == k;
            let lit = focus || over || self.dragging == Some(k);
            draw_slider(&mut out, *at, *sz, s, &view.sliders[k], lit, focus);
        }
        for &(k, at) in &l.keys {
            let chosen = k == Key::of_state(state);
            draw_key(&mut out, at, s, k, chosen, hit == Some(Hit::Key(k)));
        }
        let top = l.min + Vec2::new(PAD, TOP + view.sliders.len() as f32 * ROW + 4.0) * s;
        for (i, (text, tone)) in view.lines.iter().enumerate() {
            let colour = match tone {
                Tone::Dim => DIM,
                Tone::Gold => GOLD,
                Tone::Warm => WARM,
            };
            let at = top + Vec2::new(0.0, i as f32 * LINE) * s;
            ui::text(&mut out, at, text, px, colour);
        }
        let (hint, up) = if sensor {
            (KEYS_HINT, 30.0)
        } else {
            (HINT, 34.0)
        };
        let hint_at = Vec2::new(l.min.x + PAD * s, l.min.y + l.size.y - up * s);
        ui::text(
            &mut out,
            hint_at,
            &format!("{hint} {key} or Esc: done"),
            px,
            DIM,
        );
        out
    }
}

/// Draw key `k`'s cell at `at`, with its glyph as on the sensor's cap.
fn draw_key(out: &mut Vec<UiRect>, at: Vec2, s: f32, k: Key, chosen: bool, lit: bool) {
    let cell = Vec2::splat(CELL * s);
    let (alpha, edge) = match (lit, chosen) {
        (true, true) => (0.24, Some((GOLD, 0.95))),
        (true, false) => (0.24, Some((WHITE, 0.85))),
        (false, true) => (0.18, Some((GOLD, 0.95))),
        (false, false) => (0.07, None),
    };
    out.push(UiRect::srgb(at, cell, [1.0; 3], alpha));
    if let Some((colour, alpha)) = edge {
        ui::outline(out, at, cell, (2.0 * s).max(1.0), colour, alpha);
    }
    let big = (3.0 * s).round().max(1.0);
    let glyph = crate::mesh::key_glyph(k);
    let o = (at + (cell - Vec2::new(glyph.width as f32, 7.0) * big) / 2.0).floor();
    let colour = if chosen { GOLD } else { WHITE };
    for y in 0..7 {
        for x in (0..glyph.width).filter(|&x| glyph.lit(x, y)) {
            let p = o + Vec2::new(x as f32, y as f32) * big;
            out.push(UiRect::srgb(p, Vec2::splat(big), colour, 1.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel(kind: Kind) -> Panel {
        Panel::new(
            Brick {
                kind: superbrick_common::shape::BrickKind {
                    shape: ShapeId(0),
                    colour: superbrick_common::shape::Colour(0),
                },
                pos: glam::I64Vec3::ZERO,
                orient: Default::default(),
                flags: Default::default(),
                state: 0,
            },
            kind,
        )
    }

    /// Sliders run from their first step at the left of the track to their
    /// last at the right; a click on one picks the step under it.
    #[test]
    fn sliders_pick_the_step_under_the_mouse() {
        let size = Vec2::new(1280.0, 720.0);
        let v = view(Kind::Motor, 0);
        let tracks = Layout::new(size, Kind::Motor, &v).tracks;
        let mut p = panel(Kind::Motor);
        let (min, sz) = tracks[1];
        p.cursor = Some(min + Vec2::new(0.0, sz.y / 2.0));
        assert_eq!(p.hover(size, 0), Some(Hit::Slider(1, 1)));
        p.cursor = Some(min + Vec2::new(sz.x, sz.y / 2.0));
        assert_eq!(p.hover(size, 0), Some(Hit::Slider(1, TORQUE_STEPS)));
        p.cursor = Some(min + Vec2::new(sz.x / 2.0, sz.y / 2.0));
        let Some(Hit::Slider(1, mid)) = p.hover(size, 0) else {
            panic!("not on it");
        };
        assert!(
            (TORQUE_STEPS / 2..=TORQUE_STEPS / 2 + 1).contains(&mid),
            "{mid}"
        );
        // Dragged past the end, it stays at the end.
        p.dragging = Some(1);
        p.cursor = Some(min + Vec2::new(sz.x * 2.0, 400.0));
        assert_eq!(p.drag(size, 0), Some(p.slide(1, TORQUE_STEPS, 0)));
        // Away from both, nothing.
        p.cursor = Some(Vec2::ZERO);
        assert_eq!(p.hover(size, 0), None);
        assert!(!p.draw(size, 0, "E").is_empty());
    }

    /// Setting a slider and reading it back agree, within limits; an
    /// attenuator's mode slider picks a share or a fixed amount.
    #[test]
    fn sliders_set_the_state() {
        let s = set(Kind::Motor, 0, 0, 12);
        assert_eq!(view(Kind::Motor, s).sliders[0].at, 12);
        assert_eq!(
            nudge(Kind::Motor, s, 0, 100),
            set(Kind::Motor, 0, 0, SPEED_STEPS)
        );
        let g = set(Kind::Attenuator, 0, 0, 2);
        assert!(Gain::from_state(g).unwrap().fixed);
        let g = set(Kind::Attenuator, g, 1, 5);
        assert_eq!(
            Gain::from_state(g),
            Some(Gain {
                fixed: true,
                step: 5
            })
        );
        assert_eq!(
            nudge(Kind::Attenuator, g, 0, -1),
            Gain {
                fixed: false,
                step: 5
            }
            .state()
        );
    }

    /// Its text fits inside it, at every setting's longest.
    #[test]
    fn its_text_fits() {
        let room = WIDTH - 2.0 * PAD;
        let motors = [
            0,
            MotorSetting {
                speed: 1,
                torque: 1,
            }
            .state(),
            MotorSetting {
                speed: SPEED_STEPS,
                torque: TORQUE_STEPS,
            }
            .state(),
        ];
        let gains = [
            0,
            Gain {
                fixed: true,
                step: 1,
            }
            .state(),
            Gain {
                fixed: false,
                step: GAIN_STEPS,
            }
            .state(),
        ];
        let all = motors.iter().map(|&s| view(Kind::Motor, s)).chain(
            gains
                .iter()
                .flat_map(|&s| [view(Kind::Attenuator, s), view(Kind::Amplifier, s)]),
        );
        for v in all {
            let mut lines: Vec<String> = v.lines.into_iter().map(|l| l.0).collect();
            lines.extend(v.sliders.into_iter().map(|s| s.label));
            lines.push(HINT.to_string());
            for l in lines {
                assert!(ui::text_width(&l, 2.0) <= room, "{l:?} too wide");
            }
        }
    }

    /// A key sensor's text fits across its keys, and its slider's steps
    /// and levels agree.
    #[test]
    fn a_key_sensors_text_fits_and_levels_step() {
        // At the smallest scale, its text drawn at 1.
        let room = (COLS as f32 * (CELL + GAP) - GAP) * 0.75;
        assert!(ui::text_width(KEYS_HINT, 2.0) <= room);
        for k in Key::all() {
            for l in [-1.0, -0.55, 0.0, 1.0] {
                let v = view(Kind::KeySensor, key_state(k, l));
                assert!(ui::text_width(&v.title, 2.0) <= room, "{}", v.title);
                assert!(ui::text_width(&v.sliders[0].label, 2.0) <= room);
            }
        }
        for step in 1..=LEVEL_STEPS as u8 + 1 {
            let state = set(Kind::KeySensor, key_state(Key::A, 0.0), 0, step);
            assert_eq!(view(Kind::KeySensor, state).sliders[0].at, step);
            assert_eq!(Key::of_state(state), Key::A);
        }
        assert_eq!(
            (step_level(1), step_level(LEVEL_STEPS as u8 + 1)),
            (-1.0, 1.0)
        );
    }

    /// Clicking a key's cell sets a key sensor to read it, and nothing but
    /// key sensors read keys.
    #[test]
    fn a_click_on_a_key_reads_it() {
        let size = Vec2::new(1280.0, 720.0);
        let state = key_state(Key::A, 0.5);
        let mut p = panel(Kind::KeySensor);
        for (k, at) in Layout::keys(size).keys {
            p.cursor = Some(at + 1.0);
            assert_eq!(p.press(size, state), Some(key_state(k, 0.5)));
        }
        assert_eq!(panel(Kind::Motor).read_key(Key::A, 0), None);
    }
}
