//! What's drawn flat over the frame: the crosshair, chat, name tags and
//! debug lines (`overlay.wgsl`), menus (`ui.rs`), and the hotbar's and
//! menus' bricks.

use glam::{DVec3, Vec2, Vec3};
use wgpu::{LoadOp, StoreOp};

use super::Renderer;
use super::drawn::Drawn;
use super::frame::{Frame, over};
use super::globals::Globals;
use super::meshes::{GpuSection, draw_whole};
use super::shared::Place;
use crate::camera::Camera;
use crate::mesh::SectionMesh;
use crate::ui::Layer;

/// Name tags drawn at once (the nearest), and debug overlay lines.
const LABELS: usize = 8;
pub const DEBUG_LINES: usize = 8;
pub(super) const TEXT_ROWS: usize = crate::ui::chat::LINES + LABELS + DEBUG_LINES;
/// A text cell's size in pixels (as `CELL * FONT_PX` in overlay.wgsl).
const CELL_PX: Vec2 = Vec2::new(12.0, 20.0);
pub(super) const TEXT_VECS: usize = TEXT_ROWS * crate::ui::chat::LINE_CHARS / 16;
/// Name tags fade out over this range of distances, in units.
const LABEL_FADE: (f32, f32) = (3000.0, 4000.0);

pub(super) type Text = ([[u32; 4]; TEXT_VECS], [[f32; 4]; TEXT_ROWS]);

/// Put `line` in text row `row`, with its opacity and screen position.
fn put_line(text: &mut Text, row: usize, line: &str, alpha: f32, at: [f32; 2]) {
    use crate::ui::chat::LINE_CHARS;
    let mut len = 0;
    for (col, c) in line.chars().take(LINE_CHARS).enumerate() {
        let i = row * LINE_CHARS + col;
        text.0[i / 16][(i / 4) % 4] |= (crate::ui::font::index(c) as u32) << ((i % 4) * 8);
        len = col + 1;
    }
    text.1[row] = [alpha, len as f32, at[0], at[1]];
}

/// A brick shown there: its mesh, the middle of its bounds and their size
/// (units).
type Shown = (GpuSection, Vec3, Vec3);

pub(super) struct Hud {
    /// What the hotbar shows, if it does.
    pub(super) shown: Option<crate::build::Hud>,
    /// Whether the crosshair, hotbar and chat show (not behind a menu).
    pub(super) overlay_shown: bool,
    /// Whether the crosshair shows (with the rest of the overlay).
    pub(super) crosshair: bool,
    /// Each hotbar slot's brick, if it has one.
    pub(super) hotbar: Vec<Option<Shown>>,
    /// The bricks shown in menus like the hotbar's, and where (see
    /// `set_icon_places`).
    icons: Vec<Option<Shown>>,
    icon_places: Vec<(Vec2, f32, f32)>,
    /// Chat text drawn over the hotbar (see `Globals::text`).
    text: Text,
    /// Name tags: where they float and what they say.
    labels: Vec<(DVec3, String)>,
    /// The debug overlay's lines, top first.
    debug_lines: Vec<String>,
    pub(super) font: [[u32; 4]; crate::ui::font::FONT_VECS],
}

impl Hud {
    pub(super) fn new() -> Self {
        Self {
            shown: None,
            overlay_shown: true,
            crosshair: true,
            hotbar: Vec::new(),
            icons: Vec::new(),
            icon_places: Vec::new(),
            text: bytemuck::Zeroable::zeroed(),
            labels: Vec::new(),
            debug_lines: Vec::new(),
            font: crate::ui::font::packed(),
        }
    }

    /// Forget what's of the world being left.
    pub(super) fn clear(&mut self) {
        self.shown = None;
        self.labels.clear();
        self.debug_lines.clear();
    }
}

impl Renderer {
    /// What the hotbar shows.
    pub fn set_hud(&mut self, hud: Option<crate::build::Hud>) {
        self.hud.shown = hud;
    }

    /// Show or hide the crosshair alone (the view looks back at the
    /// player, so it marks nothing).
    pub fn set_crosshair(&mut self, shown: bool) {
        self.hud.crosshair = shown;
    }

    /// Show or hide the crosshair, hotbar and chat (hidden behind menus).
    pub fn set_overlay_shown(&mut self, shown: bool) {
        self.hud.overlay_shown = shown;
        if !shown {
            self.hud.shown = None;
        }
    }

    /// Lines of text to show over the hotbar, bottom first, with their
    /// opacity.
    pub fn set_text(&mut self, lines: &[(String, f32)]) {
        self.hud.text = bytemuck::Zeroable::zeroed();
        for (row, (line, alpha)) in lines.iter().take(crate::ui::chat::LINES).enumerate() {
            put_line(&mut self.hud.text, row, line, *alpha, [0.0; 2]);
        }
    }

    /// Name tags to float at world positions.
    pub fn set_labels(&mut self, labels: impl IntoIterator<Item = (DVec3, String)>) {
        self.hud.labels.clear();
        self.hud.labels.extend(labels);
    }

    /// Lines for the debug overlay in the top left corner; none hides it.
    pub fn set_debug_lines(&mut self, lines: Vec<String>) {
        self.hud.debug_lines = lines;
    }

    /// The hotbar's bricks, one per slot: a mesh with the middle and size
    /// of its bounds.
    pub fn set_hotbar(&mut self, slots: &[Option<(SectionMesh, Vec3, Vec3)>]) {
        self.hud.hotbar = slots
            .iter()
            .map(|s| {
                s.as_ref()
                    .map(|(mesh, mid, size)| (self.meshes.take(mesh), *mid, *size))
            })
            .collect();
    }

    /// Flat rectangles to draw over the frame (a menu), in pixels.
    pub fn set_ui(&mut self, rects: &[crate::ui::UiRect]) {
        self.ui.set(rects, Layer::Under);
    }

    /// The same over the bricks of a menu.
    pub fn set_ui_over(&mut self, rects: &[crate::ui::UiRect]) {
        self.ui.set(rects, Layer::Over);
    }

    /// Bricks to show in a menu, like the hotbar's; placed by
    /// `set_icon_places`, one place each.
    pub fn set_icons(&mut self, icons: &[Option<(SectionMesh, Vec3, Vec3)>]) {
        self.hud.icons = icons
            .iter()
            .map(|s| {
                s.as_ref()
                    .map(|(mesh, mid, size)| (self.meshes.take(mesh), *mid, *size))
            })
            .collect();
    }

    /// Where each icon goes: the middle of its cell in window pixels (y
    /// down), the cell's size, and a turn (radians) about the vertical.
    pub fn set_icon_places(&mut self, places: Vec<(Vec2, f32, f32)>) {
        self.hud.icon_places = places;
    }

    /// The chat text with the nearest name tags in front of the camera
    /// added, placed on screen.
    pub(super) fn text_with_labels(&self, camera: &Camera, view_proj: glam::Mat4) -> Text {
        let mut text = self.hud.text;
        let size = Vec2::new(self.config.width as f32, self.config.height as f32);
        let lens = self.lens.and_then(|l| {
            let round = l.round(camera, view_proj, size)?;
            Some((round, l.camera(camera).view_proj(size.x / size.y)))
        });
        let mut shown: Vec<(f32, Vec2, &str)> = self
            .hud
            .labels
            .iter()
            .filter_map(|(pos, line)| {
                let rel = (*pos - camera.pos).as_vec3();
                let clip = view_proj * rel.extend(1.0);
                let dist = rel.length();
                if clip.w <= 1.0 || dist >= LABEL_FADE.1 {
                    return None;
                }
                let place = |clip: glam::Vec4| {
                    let ndc = clip.truncate().truncate() / clip.w;
                    (Vec2::new(ndc.x, -ndc.y) * 0.5 + 0.5) * size
                };
                let mut px = place(clip);
                if let Some((round, through)) = &lens {
                    px = round.label(px, place(*through * rel.extend(1.0)))?;
                }
                Some((dist, px, line.as_str()))
            })
            .collect();
        shown.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (k, (dist, px, line)) in shown.into_iter().take(LABELS).enumerate() {
            let alpha =
                1.0 - ((dist - LABEL_FADE.0) / (LABEL_FADE.1 - LABEL_FADE.0)).clamp(0.0, 1.0);
            // Centred over the point.
            let len = line.chars().count().min(crate::ui::chat::LINE_CHARS) as f32;
            let corner = px - Vec2::new(len * CELL_PX.x / 2.0, CELL_PX.y);
            put_line(
                &mut text,
                crate::ui::chat::LINES + k,
                line,
                alpha,
                corner.to_array(),
            );
        }
        for (k, line) in self.hud.debug_lines.iter().take(DEBUG_LINES).enumerate() {
            let corner = Vec2::new(10.0, 10.0 + k as f32 * CELL_PX.y);
            let row = crate::ui::chat::LINES + LABELS + k;
            put_line(&mut text, row, line, 1.0, corner.to_array());
        }
        text
    }

    /// The bricks drawn over the frame, in the order of `hud_view`'s
    /// offsets: the hotbar's, then the menu's icons.
    fn hud_meshes(&self) -> Vec<&GpuSection> {
        let hotbar = self
            .hud
            .hotbar
            .iter()
            .flatten()
            .filter(|_| self.hud.shown.is_some())
            .map(|(g, _, _)| g);
        let icons = self
            .hud
            .icons
            .iter()
            .zip(&self.hud.icon_places)
            .filter_map(|(icon, _)| Some(&icon.as_ref()?.0));
        let pictures = self.plans.shown(0.0).map(|(_, g)| g);
        let standing = self.standing.shown(0.0).map(|(_, g)| g);
        (hotbar.chain(icons).chain(pictures))
            .chain(standing)
            .collect()
    }

    /// The overlay's and hotbar's globals, from the scene's: a camera in screen pixels
    /// (y up, looking down -z), a fixed light, no fog, shadow or lamps; and
    /// an offset per slot brick placing it in its slot, turned to show its
    /// top, front and side.
    pub(super) fn hud_view(&self, scene: &Globals) -> (Globals, Vec<Place>) {
        let (w, h) = (self.config.width as f32, self.config.height as f32);
        let view_proj = glam::Mat4::from_cols(
            glam::Vec4::new(2.0 / w, 0.0, 0.0, 0.0),
            glam::Vec4::new(0.0, 2.0 / h, 0.0, 0.0),
            glam::Vec4::new(0.0, 0.0, 1.0 / 4000.0, 0.0),
            glam::Vec4::new(-1.0, -1.0, 0.5, 1.0),
        );
        // Everything lands outside the shadow map, so it's all lit.
        let shadow_proj = glam::Mat4::from_cols(
            glam::Vec4::ZERO,
            glam::Vec4::ZERO,
            glam::Vec4::ZERO,
            glam::Vec4::new(5.0, 5.0, 0.5, 1.0),
        );
        let sun = Vec3::new(-0.35, 0.8, 0.5).normalize();
        let globals = Globals {
            view_proj: view_proj.to_cols_array_2d(),
            shadow_proj: shadow_proj.to_cols_array_2d(),
            far_shadow_proj: shadow_proj.to_cols_array_2d(),
            sun: [sun.x, sun.y, sun.z, 1.0],
            sky: [0.0; 4],
            // (The window's size: the scene may be drawn smaller.)
            screen: [w, h, scene.screen[2], scene.screen[3]],
            stud_fade: [1e6, 2e6, 1.0, 0.0],
            lod_fade: [0.0; 4],
            shine: [1.0; 4],
            // Lamps no brighter than white, among the menus.
            refract: [scene.refract[0], scene.refract[1], 1.0, 0.0],
            ..*scene
        };
        // The menu's icons follow the hotbar's bricks.
        let icons = self
            .hud
            .icons
            .iter()
            .zip(&self.hud.icon_places)
            .filter_map(|(icon, place)| Some((icon.as_ref()?, place)))
            .map(|((_, mid, size), &(centre, cell, turn))| {
                let rot = glam::Quat::from_rotation_x(28f32.to_radians())
                    * glam::Quat::from_rotation_y(-35f32.to_radians() + turn);
                // Small pieces look small, up to a size that fills the cell.
                let scale = 0.78 * cell / size.length().max(30.0);
                let centre = Vec3::new(centre.x, h - centre.y, 0.0);
                let origin = centre - rot * (*mid * scale);
                Place::new(origin, scale, rot)
            })
            .chain(self.plans.shown(h).map(|(place, _)| place))
            .chain(self.standing.shown(h).map(|(place, _)| place));
        let Some(hud) = self.hud.shown else {
            return (globals, icons.collect());
        };
        // Matches the overlay's slots (overlay.wgsl).
        use crate::input::touch::{GAP, MARGIN, SLOT};
        let n = self.hud.hotbar.len() as f32;
        let left = (w - (n * SLOT + (n - 1.0) * GAP)) / 2.0;
        let offsets = self
            .hud
            .hotbar
            .iter()
            .enumerate()
            .filter_map(|(i, s)| Some((i, s.as_ref()?)))
            .map(|(i, (_, mid, size))| {
                let selected = i == hud.selected;
                let turn = if selected {
                    hud.orient.quat().as_quat()
                } else {
                    glam::Quat::IDENTITY
                };
                // Three-quarters on: turned as it'll be placed, then about
                // the vertical, then tipped towards the viewer.
                let rot = glam::Quat::from_rotation_x(28f32.to_radians())
                    * glam::Quat::from_rotation_y((-35f32).to_radians())
                    * turn;
                let fit = if selected { 0.8 } else { 0.7 };
                let scale = fit * SLOT / size.length().max(1.0);
                let centre = Vec3::new(
                    left + i as f32 * (SLOT + GAP) + SLOT / 2.0,
                    MARGIN + SLOT / 2.0,
                    0.0,
                );
                let origin = centre - rot * (*mid * scale);
                Place::new(origin, scale, rot)
            })
            .chain(icons)
            .collect();
        (globals, offsets)
    }

    /// The overlay, over the finished picture, no brighter than white.
    pub(super) fn draw_overlay(&self, frame: &mut Frame) {
        if !self.hud.overlay_shown {
            return;
        }
        let depth = (
            &self.targets.shown_depth,
            LoadOp::Clear(0.0),
            StoreOp::Discard,
        );
        let mut pass = frame.pass("overlay", &[over(&self.targets.shown_view)], Some(depth));
        pass.set_bind_group(0, &self.shared.hud_bind, &[]);
        pass.set_pipeline(&self.pipelines.overlay);
        pass.draw(0..3, 0..1);
    }

    /// The hotbar's bricks (and a menu's), over everything, in their own
    /// depth.
    pub(super) fn draw_hud_bricks(&self, frame: &mut Frame, drawn: &Drawn) {
        let meshes = self.hud_meshes();
        if meshes.is_empty() {
            return;
        }
        let depth = (
            &self.targets.shown_depth,
            LoadOp::Clear(0.0),
            StoreOp::Discard,
        );
        let mut pass = frame.pass("hotbar", &[over(&self.targets.shown_view)], Some(depth));
        pass.set_bind_group(0, &self.shared.hud_bind, &[]);
        self.meshes.corners.bind(&mut pass);
        pass.set_bind_group(2, &self.shadow.bind, &[]);
        let meshes: Vec<_> = (drawn.hud_at..).zip(meshes).collect();
        draw_whole(&mut pass, &meshes, &self.pipelines.whole);
        for &(i, g) in meshes.iter().filter(|(_, g)| g.cables + g.glass_cables > 0) {
            pass.set_pipeline(&self.pipelines.cable);
            g.draw_cables(&mut pass, 0..g.cables + g.glass_cables, i);
        }
    }
}
