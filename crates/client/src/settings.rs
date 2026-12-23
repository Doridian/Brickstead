//! Settings panels for pieces set with sliders (§5.3, §5.5): opened by
//! using one. A motor sets how fast it turns and how hard it can push
//! (and shows the power that draws); an attenuator or amplifier how much
//! it weakens or strengthens a signal, by a share of it or a fixed
//! amount. Each slider's steps are the setting's; the brick's state
//! keeps them.

use glam::Vec2;
use superbrick_common::kinetic::{
    MOTOR_LOAD, MotorSetting, SPEED_STEP, SPEED_STEPS, TORQUE_STEP, TORQUE_STEPS,
};
use superbrick_common::power::{BATTERY, GAIN_STEPS, Gain, PANEL};
use superbrick_common::shape::{ShapeId, ShapeRegistry};
use superbrick_common::world::Brick;

use crate::ui::{self, UiRect};

const WIDTH: f32 = 640.0;
const PAD: f32 = 20.0;
const TOP: f32 = 56.0;
/// Each slider's row: its label, then its track.
const ROW: f32 = 64.0;
pub const LABEL: f32 = 22.0;
pub const TRACK: f32 = 18.0;
/// Each line of text under the sliders.
const LINE: f32 = 22.0;
const FOOT: f32 = 46.0;

const WHITE: [f32; 3] = [0.95, 0.95, 0.95];
const GOLD: [f32; 3] = [1.0, 0.82, 0.35];
const DIM: [f32; 3] = [0.65, 0.68, 0.74];
const WARM: [f32; 3] = [1.0, 0.55, 0.3];

const HINT: &str = "Arrows or drag to set. E or Esc: done";

/// The pieces set with sliders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Motor,
    Attenuator,
    Amplifier,
}

/// Which of those bricks of `shape` are, if any.
pub fn kind(reg: &ShapeRegistry, shape: ShapeId) -> Option<Kind> {
    match reg.get(shape)?.name.as_str() {
        "motor" => Some(Kind::Motor),
        "attenuator" => Some(Kind::Attenuator),
        "amplifier" => Some(Kind::Amplifier),
        _ => None,
    }
}

/// A slider: what it says, how many steps it has, and which (from 1) it's
/// at.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub label: String,
    pub steps: u8,
    pub at: u8,
}

/// How a line of text under the sliders is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tone {
    Dim,
    Gold,
    Warm,
}

/// What a panel shows for a piece set to `state`.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub title: &'static str,
    pub sliders: Vec<Spec>,
    pub lines: Vec<(String, Tone)>,
}

/// What the panel for `kind` set to `state` shows.
pub fn view(kind: Kind, state: u32) -> View {
    match kind {
        Kind::Motor => {
            let m = MotorSetting::from_state(state).unwrap_or_default();
            let watts = m.power();
            View {
                title: "Motor",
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
                title: if up { "Amplifier" } else { "Attenuator" },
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
    }
}

/// `state` for `kind` with slider `k` at `step` (within its limits).
pub fn set(kind: Kind, state: u32, k: usize, step: u8) -> u32 {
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
    }
}

/// `state` for `kind` with slider `k` moved `by` steps.
pub fn nudge(kind: Kind, state: u32, k: usize, by: i32) -> u32 {
    let Some(spec) = view(kind, state).sliders.get(k).cloned() else {
        return state;
    };
    let step = (spec.at as i32 + by).clamp(1, spec.steps as i32) as u8;
    set(kind, state, k, step)
}

/// Where along a slider of `steps` (0 to 1 across its track) the mouse
/// is, as a step.
pub fn step_at(steps: u8, along: f32) -> u8 {
    let n = steps as f32;
    (1.0 + (along.clamp(0.0, 1.0) * (n - 1.0)).round()) as u8
}

/// Draw slider `spec`, its track at `at` of `size` (its label above it),
/// at scale `s`: lit while it's hovered or chosen, outlined while chosen.
pub fn draw_slider(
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
pub fn on_slider(at: Vec2, min: Vec2, size: Vec2, s: f32) -> bool {
    let d = at - min;
    d.x >= -6.0 * s && d.x <= size.x + 6.0 * s && d.y >= -LABEL * s && d.y <= size.y + 4.0 * s
}

/// The panel, open on one piece.
pub struct SettingsPanel {
    /// The piece, as it was when opened (its setting may change since).
    pub brick: Brick,
    pub kind: Kind,
    /// Where the mouse is, in pixels.
    pub cursor: Option<Vec2>,
    /// The slider the arrow keys move.
    pub focus: usize,
    /// The slider being dragged, while the mouse button is down.
    pub dragging: Option<usize>,
}

impl SettingsPanel {
    pub fn new(brick: Brick, kind: Kind) -> Self {
        Self {
            brick,
            kind,
            cursor: None,
            focus: 0,
            dragging: None,
        }
    }

    fn scale(size: Vec2) -> f32 {
        (size.y / 720.0).clamp(0.75, 2.0).min(size.x * 0.95 / WIDTH)
    }

    /// The panel's corner and size, its scale, and each slider's track
    /// (corner and size), for `view`.
    fn layout(size: Vec2, view: &View) -> (Vec2, Vec2, f32, Vec<(Vec2, Vec2)>) {
        let s = Self::scale(size);
        // Its text is drawn in whole pixels: wide enough for that.
        let wide = s.max((2.0 * s).round().max(1.0) / 2.0);
        let n = view.sliders.len() as f32;
        let lines = view.lines.len() as f32;
        let panel = Vec2::new(WIDTH * wide, (TOP + n * ROW + lines * LINE + FOOT) * s);
        let min = ((size - panel) / 2.0).floor();
        let tracks = (0..view.sliders.len())
            .map(|k| {
                (
                    min + Vec2::new(PAD, TOP + k as f32 * ROW + LABEL) * s,
                    Vec2::new(WIDTH * wide - 2.0 * PAD * s, TRACK * s),
                )
            })
            .collect();
        (min, panel, s, tracks)
    }

    /// Whether the mouse is on the panel at all.
    pub fn holds(&self, size: Vec2, state: u32) -> bool {
        let (min, panel, ..) = Self::layout(size, &view(self.kind, state));
        let on = |c: Vec2| c.cmpge(min).all() && c.cmplt(min + panel).all();
        self.cursor.is_some_and(on)
    }

    /// The slider under the mouse, and the step it points at along it,
    /// with the piece set to `state`.
    pub fn hover(&self, size: Vec2, state: u32) -> Option<(usize, u8)> {
        let at = self.cursor?;
        let view = view(self.kind, state);
        let (_, _, s, tracks) = Self::layout(size, &view);
        tracks.into_iter().enumerate().find_map(|(k, (min, sz))| {
            on_slider(at, min, sz, s)
                .then(|| (k, step_at(view.sliders[k].steps, (at.x - min.x) / sz.x)))
        })
    }

    /// While dragging, the step the dragged slider points at.
    pub fn drag(&self, size: Vec2, state: u32) -> Option<(usize, u8)> {
        let k = self.dragging?;
        let at = self.cursor?;
        let view = view(self.kind, state);
        let (_, _, _, tracks) = Self::layout(size, &view);
        let (min, sz) = *tracks.get(k)?;
        Some((k, step_at(view.sliders[k].steps, (at.x - min.x) / sz.x)))
    }

    /// The panel for a screen `size`, showing the piece set to `state`.
    pub fn draw(&self, size: Vec2, state: u32) -> Vec<UiRect> {
        let view = view(self.kind, state);
        let (min, panel, s, tracks) = Self::layout(size, &view);
        let px = (2.0 * s).round().max(1.0);
        let line = (2.0 * s).max(1.0);
        let mut out = Vec::new();
        out.push(UiRect::srgb(min, panel, [0.04, 0.05, 0.07], 0.93));
        ui::outline(&mut out, min, panel, line, [1.0; 3], 0.14);
        ui::text(
            &mut out,
            min + Vec2::new(PAD, 18.0) * s,
            view.title,
            px,
            WHITE,
        );
        let hover = self.hover(size, state).map(|h| h.0);
        for (k, (at, sz)) in tracks.iter().enumerate() {
            let lit = self.focus == k || hover == Some(k) || self.dragging == Some(k);
            draw_slider(
                &mut out,
                *at,
                *sz,
                s,
                &view.sliders[k],
                lit,
                self.focus == k,
            );
        }
        let top = min + Vec2::new(PAD, TOP + view.sliders.len() as f32 * ROW + 4.0) * s;
        for (i, (text, tone)) in view.lines.iter().enumerate() {
            let colour = match tone {
                Tone::Dim => DIM,
                Tone::Gold => GOLD,
                Tone::Warm => WARM,
            };
            ui::text(
                &mut out,
                top + Vec2::new(0.0, i as f32 * LINE) * s,
                text,
                px,
                colour,
            );
        }
        let hint_at = Vec2::new(min.x + PAD * s, min.y + panel.y - (FOOT - 12.0) * s);
        ui::text(&mut out, hint_at, HINT, px, DIM);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel(kind: Kind) -> SettingsPanel {
        SettingsPanel::new(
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
        let (_, _, _, tracks) = SettingsPanel::layout(size, &v);
        let mut p = panel(Kind::Motor);
        let (min, sz) = tracks[1];
        p.cursor = Some(min + Vec2::new(0.0, sz.y / 2.0));
        assert_eq!(p.hover(size, 0), Some((1, 1)));
        p.cursor = Some(min + Vec2::new(sz.x, sz.y / 2.0));
        assert_eq!(p.hover(size, 0), Some((1, TORQUE_STEPS)));
        p.cursor = Some(min + Vec2::new(sz.x / 2.0, sz.y / 2.0));
        let (_, mid) = p.hover(size, 0).unwrap();
        assert!(
            (TORQUE_STEPS / 2..=TORQUE_STEPS / 2 + 1).contains(&mid),
            "{mid}"
        );
        // Dragged past the end, it stays at the end.
        p.dragging = Some(1);
        p.cursor = Some(min + Vec2::new(sz.x * 2.0, 400.0));
        assert_eq!(p.drag(size, 0), Some((1, TORQUE_STEPS)));
        // Away from both, nothing.
        p.cursor = Some(Vec2::ZERO);
        assert_eq!(p.hover(size, 0), None);
        assert!(!p.draw(size, 0).is_empty());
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
}
