//! A motor's settings (§5.5): opened by using one, two sliders for how
//! fast it turns and how hard it can push, and the power that draws.

use glam::Vec2;
use superbrick_common::kinetic::{
    MOTOR_LOAD, MotorSetting, SPEED_STEP, SPEED_STEPS, TORQUE_STEP, TORQUE_STEPS,
};
use superbrick_common::power::{BATTERY, PANEL};
use superbrick_common::world::Brick;

use crate::ui::{self, UiRect};

const WIDTH: f32 = 640.0;
const PAD: f32 = 20.0;
const TOP: f32 = 56.0;
/// Each slider's row: its label, then its track.
const ROW: f32 = 64.0;
const LABEL: f32 = 22.0;
const TRACK: f32 = 18.0;
const READOUT: f32 = 78.0;
const FOOT: f32 = 34.0;

const HINT: &str = "Arrows or drag to set. E or Esc: done";

/// Which slider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slider {
    Speed,
    Torque,
}

impl Slider {
    const ALL: [Slider; 2] = [Slider::Speed, Slider::Torque];

    fn steps(self) -> u8 {
        match self {
            Slider::Speed => SPEED_STEPS,
            Slider::Torque => TORQUE_STEPS,
        }
    }

    fn get(self, m: MotorSetting) -> u8 {
        match self {
            Slider::Speed => m.speed,
            Slider::Torque => m.torque,
        }
    }

    /// `m` with this slider at `step` (within its limits).
    pub fn set(self, m: MotorSetting, step: u8) -> MotorSetting {
        let step = step.clamp(1, self.steps());
        match self {
            Slider::Speed => MotorSetting { speed: step, ..m },
            Slider::Torque => MotorSetting { torque: step, ..m },
        }
    }

    fn label(self, m: MotorSetting) -> String {
        match self {
            Slider::Speed => format!(
                "Speed: {:.2} turns/s  ({} to {})",
                m.turns(),
                SPEED_STEP,
                SPEED_STEP * SPEED_STEPS as f32
            ),
            Slider::Torque => format!(
                "Max torque: {:.1} Nm  ({} to {})",
                m.torque(),
                TORQUE_STEP,
                TORQUE_STEP * TORQUE_STEPS as f32
            ),
        }
    }
}

/// The panel, open on one motor.
pub struct MotorPanel {
    /// The motor, as it was when opened (its setting may change since).
    pub brick: Brick,
    /// Where the mouse is, in pixels.
    pub cursor: Option<Vec2>,
    /// The slider the arrow keys move.
    pub focus: Slider,
    /// The slider being dragged, while the mouse button is down.
    pub dragging: Option<Slider>,
}

impl MotorPanel {
    pub fn new(brick: Brick) -> Self {
        Self {
            brick,
            cursor: None,
            focus: Slider::Speed,
            dragging: None,
        }
    }

    fn scale(size: Vec2) -> f32 {
        (size.y / 720.0).clamp(0.75, 2.0).min(size.x * 0.95 / WIDTH)
    }

    /// The panel's corner and size, its scale, and each slider's track
    /// (corner and size).
    fn layout(size: Vec2) -> (Vec2, Vec2, f32, [(Slider, Vec2, Vec2); 2]) {
        let s = Self::scale(size);
        // Its text is drawn in whole pixels: wide enough for that.
        let wide = s.max((2.0 * s).round().max(1.0) / 2.0);
        let panel = Vec2::new(WIDTH * wide, (TOP + 2.0 * ROW + READOUT + FOOT) * s);
        let min = ((size - panel) / 2.0).floor();
        let track = |k: usize| {
            (
                Slider::ALL[k],
                min + Vec2::new(PAD, TOP + k as f32 * ROW + LABEL) * s,
                Vec2::new(WIDTH * wide - 2.0 * PAD * s, TRACK * s),
            )
        };
        (min, panel, s, [track(0), track(1)])
    }

    /// The slider under the mouse, and the step it points at along it.
    pub fn hover(&self, size: Vec2) -> Option<(Slider, u8)> {
        let at = self.cursor?;
        let (_, _, s, tracks) = Self::layout(size);
        tracks.into_iter().find_map(|(k, min, sz)| {
            let d = at - min;
            // Generous across it: the label above counts too.
            (d.x >= -6.0 * s && d.x <= sz.x + 6.0 * s && d.y >= -LABEL * s && d.y <= sz.y + 4.0 * s)
                .then(|| (k, Self::step_at(k, d.x / sz.x)))
        })
    }

    /// Where along slider `k` (0 to 1 across its track) the mouse is, as
    /// a step.
    fn step_at(k: Slider, along: f32) -> u8 {
        let n = k.steps() as f32;
        (1.0 + (along.clamp(0.0, 1.0) * (n - 1.0)).round()) as u8
    }

    /// While dragging, the step the dragged slider points at.
    pub fn drag(&self, size: Vec2) -> Option<(Slider, u8)> {
        let k = self.dragging?;
        let at = self.cursor?;
        let (_, _, _, tracks) = Self::layout(size);
        let (_, min, sz) = tracks.into_iter().find(|t| t.0 == k)?;
        Some((k, Self::step_at(k, (at.x - min.x) / sz.x)))
    }

    /// The lines of text under the sliders, for the motor set to `now`.
    fn readout(now: MotorSetting) -> [String; 3] {
        let watts = now.power();
        [
            format!("Draws {watts:.2} W running  (as built {MOTOR_LOAD:.0} W)"),
            format!("A 2x2 battery lasts {:.1} days. A sunlit panel: {PANEL:.0} W", 4.0 * BATTERY / watts),
            "Power goes with speed x torque; gears trade them.".to_string(),
        ]
    }

    /// The panel for a screen `size`, showing the motor set to `now`.
    pub fn draw(&self, size: Vec2, now: MotorSetting) -> Vec<UiRect> {
        const WHITE: [f32; 3] = [0.95, 0.95, 0.95];
        const GOLD: [f32; 3] = [1.0, 0.82, 0.35];
        const DIM: [f32; 3] = [0.65, 0.68, 0.74];
        const WARM: [f32; 3] = [1.0, 0.55, 0.3];
        let (min, panel, s, tracks) = Self::layout(size);
        let px = (2.0 * s).round().max(1.0);
        let line = (2.0 * s).max(1.0);
        let mut out = Vec::new();
        out.push(UiRect::srgb(min, panel, [0.04, 0.05, 0.07], 0.93));
        ui::outline(&mut out, min, panel, line, [1.0; 3], 0.14);
        ui::text(&mut out, min + Vec2::new(PAD, 18.0) * s, "Motor", px, WHITE);
        let hover = self.hover(size).map(|h| h.0);
        for (k, at, sz) in tracks {
            let lit = self.focus == k || hover == Some(k) || self.dragging == Some(k);
            ui::text(
                &mut out,
                at - Vec2::new(0.0, LABEL - 4.0) * s,
                &k.label(now),
                px,
                if lit { WHITE } else { DIM },
            );
            // The track, a tick at each step, filled up to the setting.
            let mid = at + Vec2::new(0.0, sz.y / 2.0 - line);
            out.push(UiRect::srgb(mid, Vec2::new(sz.x, 2.0 * line), [1.0; 3], 0.18));
            let n = k.steps();
            let x = |step: u8| at.x + sz.x * (step - 1) as f32 / (n - 1) as f32;
            for step in 1..=n {
                let tick = Vec2::new(x(step) - line / 2.0, at.y + sz.y * 0.3);
                out.push(UiRect::srgb(tick, Vec2::new(line, sz.y * 0.4), [1.0; 3], 0.25));
            }
            let v = k.get(now);
            out.push(UiRect::srgb(mid, Vec2::new(x(v) - at.x, 2.0 * line), GOLD, 0.9));
            let knob = Vec2::new(10.0 * s, sz.y);
            let k_at = Vec2::new(x(v) - knob.x / 2.0, at.y);
            out.push(UiRect::srgb(k_at, knob, if lit { GOLD } else { WHITE }, 1.0));
            if self.focus == k {
                ui::outline(&mut out, k_at - line, knob + 2.0 * line, line, WHITE, 0.9);
            }
        }
        // What it costs to run.
        let at = min + Vec2::new(PAD, TOP + 2.0 * ROW + 4.0) * s;
        let [draw, runs, note] = Self::readout(now);
        let colour = if now.power() > MOTOR_LOAD * 1.01 { WARM } else { GOLD };
        ui::text(&mut out, at, &draw, px, colour);
        ui::text(&mut out, at + Vec2::new(0.0, 22.0) * s, &runs, px, DIM);
        ui::text(&mut out, at + Vec2::new(0.0, 44.0) * s, &note, px, DIM);
        let hint = HINT;
        let hint_at = Vec2::new(min.x + PAD * s, min.y + panel.y - (FOOT - 4.0) * s);
        ui::text(&mut out, hint_at, hint, px, DIM);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sliders run from their first step at the left of the track to their
    /// last at the right; a click on one picks the step under it.
    #[test]
    fn sliders_pick_the_step_under_the_mouse() {
        let size = Vec2::new(1280.0, 720.0);
        let (_, _, _, tracks) = MotorPanel::layout(size);
        let mut p = MotorPanel::new(Brick {
            kind: superbrick_common::shape::BrickKind {
                shape: superbrick_common::shape::ShapeId(0),
                colour: superbrick_common::shape::Colour(0),
            },
            pos: glam::I64Vec3::ZERO,
            orient: Default::default(),
            flags: Default::default(),
            state: 0,
        });
        let (k, min, sz) = tracks[1];
        p.cursor = Some(min + Vec2::new(0.0, sz.y / 2.0));
        assert_eq!(p.hover(size), Some((k, 1)));
        p.cursor = Some(min + Vec2::new(sz.x, sz.y / 2.0));
        assert_eq!(p.hover(size), Some((k, TORQUE_STEPS)));
        p.cursor = Some(min + Vec2::new(sz.x / 2.0, sz.y / 2.0));
        let (_, mid) = p.hover(size).unwrap();
        assert!((TORQUE_STEPS / 2..=TORQUE_STEPS / 2 + 1).contains(&mid), "{mid}");
        // Dragged past the end, it stays at the end.
        p.dragging = Some(k);
        p.cursor = Some(min + Vec2::new(sz.x * 2.0, 400.0));
        assert_eq!(p.drag(size), Some((k, TORQUE_STEPS)));
        // Away from both, nothing.
        p.cursor = Some(Vec2::ZERO);
        assert_eq!(p.hover(size), None);
        assert!(!p.draw(size, MotorSetting::default()).is_empty());
    }

    /// Its text fits inside it, at every setting's longest.
    #[test]
    fn its_text_fits() {
        let room = WIDTH - 2.0 * PAD;
        for m in [MotorSetting::default(), MotorSetting { speed: 1, torque: 1 }, MotorSetting { speed: SPEED_STEPS, torque: TORQUE_STEPS }] {
            let mut lines = MotorPanel::readout(m).to_vec();
            lines.extend(Slider::ALL.map(|k| k.label(m)));
            lines.push(HINT.to_string());
            for l in lines {
                assert!(ui::text_width(&l, 2.0) <= room, "{l:?} too wide");
            }
        }
    }
}
