//! What a frame draws, sorted, culled and each put in its place.

use brickstead_common::lattice::{MAX_BRICK_EXTENT, SECTION_SIZE};
use glam::{DQuat, DVec3, Mat4, Vec3, Vec3Swizzles};

use super::globals::GRASS_FADE;
use super::meshes::GpuSection;
use super::plans::{Ghosts, Plans};
use super::shared::Place;
use super::world::{Far, World};
use crate::camera::Frustum;
use crate::lod::LodKey;

/// Marks in a draw's rotation (`w` of a quaternion with no xyz, which
/// leaves it the identity): a streamed section, which fades out with
/// distance, and far terrain, which fades in.
const SECTION_MARK: f32 = 2.0;
const LOD_MARK: f32 = -2.0;
/// Far terrain where the sections aren't here yet: it doesn't fade out near
/// by, but still gives way to those that are.
const STAND_IN_MARK: f32 = -4.0;

/// How a frame's seen.
pub(super) struct View {
    pub(super) eye: DVec3,
    pub(super) view_proj: Mat4,
    /// The distance (units) studs are gone by.
    pub(super) stud_end: f32,
    /// How high the sea's waves are.
    pub(super) waves: f32,
}

pub(super) struct Drawn<'a> {
    pub(super) eye: DVec3,
    /// Where each draw goes: the sections' first, then what's below, in that
    /// order, and last the bricks drawn over the frame, from `hud_at`.
    pub(super) places: Vec<Place>,
    /// Nearest first.
    sections: Vec<&'a GpuSection>,
    /// Which of them are in view.
    seen: Vec<u32>,
    pub(super) ghost: Option<(u32, &'a GpuSection)>,
    /// A plan being set down, and the like.
    pub(super) ghosts: Ghosts<'a>,
    figures_at: u32,
    figures: &'a World,
    lods_at: u32,
    lods: Vec<(LodKey, &'a Far)>,
    /// Which of them are in view, nearest first.
    far_seen: Vec<u32>,
    pub(super) particles: Vec<(u32, &'a GpuSection)>,
    moving_at: u32,
    moving: Vec<&'a GpuSection>,
    /// Which of them are in view.
    moving_seen: Vec<u32>,
    /// How many of those cast shadows: all but the gizmo, last.
    casting: usize,
    pub(super) hud_at: u32,
    stud_end: f32,
    /// How high the sea's waves are.
    pub(super) waves: f32,
}

impl World {
    /// What moves on its own: constructs, turning parts, and mooring ropes.
    fn moving(&self, eye: DVec3) -> Vec<((DVec3, DQuat), &GpuSection)> {
        let still = DQuat::IDENTITY;
        let loose = self.constructs.values().flat_map(|c| {
            let sections =
                (c.sections.iter()).map(move |(p, g)| (c.glide.place(p.origin().as_dvec3()), g));
            sections.chain(c.parts.iter().map(move |p| {
                let (at, rot) = c.glide.place(p.pivot);
                let rot = rot * DQuat::from_axis_angle(p.axis, p.angle);
                ((at + rot * (p.origin - p.pivot), rot), &p.mesh)
            }))
        });
        let turners = self.turners.iter().flat_map(|(pos, ts)| {
            let origin = pos.origin().as_dvec3();
            ts.iter().map(move |(at, pivot, axis, _, g)| {
                let turned = self.turned.get(at).copied().unwrap_or(0.0);
                let rot = DQuat::from_axis_angle(*axis, turned);
                ((*pivot + rot * (origin - *pivot), rot), g)
            })
        });
        let mut moving: Vec<_> = loose.chain(turners).collect();
        if let (Some((origin, g)), Some(coil)) = (&self.hanging, &self.coil) {
            moving.push(((*origin, still), g));
            for (_, a, b) in self.moored_near(eye) {
                moving.push(((a, still), coil));
                moving.push((b, coil));
            }
        }
        moving
    }

    /// The mark (see `SECTION_MARK`) of far terrain's node `key`: full detail
    /// hides it near by, once it's here.
    fn far_mark(&self, key: &LodKey) -> Option<f32> {
        match key.level {
            // (A layer too far up or down has no full detail to give way to.)
            _ if !self.detail.contains(&key.layer) => None,
            1 if !(self.whole).contains(&(key.layer, glam::IVec2::new(key.x, key.z))) => {
                Some(STAND_IN_MARK)
            }
            _ => Some(LOD_MARK),
        }
    }

    /// What to draw of it and of `plans`, and after that what goes to `hud`.
    pub(super) fn drawn<'a>(&'a self, plans: &'a Plans, view: &View, hud: &[Place]) -> Drawn<'a> {
        let eye = view.eye;
        let still = DQuat::IDENTITY;
        // Relative to the camera, worked out in f64 so it's exact before the
        // cast.
        let place = |g: &GpuSection, (origin, rot): (DVec3, DQuat), scale: f32| Place {
            light: g.light_from(eye.y),
            part: g.part(),
            ..Place::new((origin - eye).as_vec3(), scale, rot.as_quat())
        };
        let marked = |mut place: Place, mark: Option<f32>| {
            place.rot[3] = mark.unwrap_or(place.rot[3]);
            place
        };
        let mut places: Vec<Place> = Vec::new();

        // Nearest first: what's behind them (all the caves over and under the
        // depths, say) needn't be shaded only to be drawn over.
        let mut sections: Vec<_> = self.sections.iter().collect();
        sections.sort_by_cached_key(|(p, _)| {
            let mid = p.origin().as_dvec3() + SECTION_SIZE as f64 / 2.0;
            mid.distance_squared(eye) as i64
        });
        places.extend(sections.iter().map(|(pos, g)| {
            let there = place(g, (pos.origin().as_dvec3(), still), 1.0);
            marked(there, Some(SECTION_MARK))
        }));

        let ghost = self.ghost.as_ref().map(|(pos, g)| {
            places.push(place(g, self.by_ghost(*pos), 1.0));
            (places.len() as u32 - 1, g)
        });

        let figures_at = places.len() as u32;
        let scale = crate::avatar::SCALE;
        let figures = self.figures.iter().zip(&self.figures_lit);
        places.extend(figures.map(|(&(part, at, size, rot), &light)| Place {
            light,
            ..place(&self.figure_parts[part], (at, rot), size * scale)
        }));
        let shades = self.shades.iter();
        places.extend(shades.map(|&(part, at, size, rot)| {
            place(&self.figure_parts[part], (at, rot), size * scale)
        }));

        let lods_at = places.len() as u32;
        let lods: Vec<(LodKey, &Far)> = (self.lods.iter())
            .map(|(k, far)| (*k, far))
            .filter(|(k, _)| {
                k.level > 1
                    || self.far_mark(k) != Some(LOD_MARK)
                    || !crate::lod::hidden(glam::IVec2::new(k.x, k.z), eye)
            })
            .collect();
        places.extend((lods.iter()).map(|(k, far)| {
            marked(
                place(&far.mesh, (far.origin, still), far.scale),
                self.far_mark(k),
            )
        }));

        let mut particles = Vec::new();
        for (origin, g, scale) in self.particles.iter().chain(&self.cracks) {
            particles.push((places.len() as u32, g));
            places.push(place(g, (*origin, still), *scale));
        }

        let mut moving = self.moving(eye);
        let casting = moving.len();
        if let Some((pos, g)) = &self.gizmo {
            // Turning with the ghost it's round.
            moving.push((self.by_ghost(*pos), g));
        }
        let moving_at = places.len() as u32;
        places.extend((moving.iter()).map(|(at, g)| place(g, *at, 1.0)));
        // Bricks reach up to their largest size past their section.
        let size = Vec3::splat((SECTION_SIZE + MAX_BRICK_EXTENT) as f32);
        let frustum = Frustum::new(view.view_proj);
        let moving_end = places.len() as u32;
        let ghosts = plans.ghosts(eye, &mut places, |min| frustum.sees(min, min + size));
        let hud_at = places.len() as u32;
        places.extend(hud);

        // (The sea's waves reach over it, too.)
        let waves = Vec3::Y * view.waves;
        let sees = |i: usize, size: Vec3| {
            let min = Vec3::from_array(places[i].origin);
            frustum.sees(min - waves, min + size + waves)
        };
        let seen =
            (0..sections.len()).filter(|&i| sees(i, size) && self.hiding.shows(*sections[i].0));
        let seen = seen.map(|i| i as u32).collect();
        let moving_seen = (moving_at..moving_end)
            .filter(|&i| {
                let g = moving[(i - moving_at) as usize].1;
                in_ball(g, &places[i as usize]).is_none_or(|(lo, hi)| frustum.sees(lo, hi))
            })
            .collect();
        let mut far_seen: Vec<u32> = (0..lods.len() as u32)
            .filter(|&i| sees((lods_at + i) as usize, lods[i as usize].1.extent.as_vec3()))
            .filter(|&i| {
                let far = lods[i as usize].1;
                (self.hiding).shows_far(far.origin, far.origin + far.extent)
            })
            .collect();
        far_seen.sort_by_cached_key(|&i| {
            let far = lods[i as usize].1;
            let off = (far.origin + far.extent / 2.0 - eye) * DVec3::new(1.0, 0.0, 1.0);
            off.length() as i64
        });
        Drawn {
            eye,
            places,
            sections: sections.into_iter().map(|(_, g)| g).collect(),
            seen,
            ghost,
            ghosts,
            figures_at,
            figures: self,
            lods_at,
            lods,
            far_seen,
            particles,
            moving_at,
            moving: moving.into_iter().map(|(_, g)| g).collect(),
            moving_seen,
            casting,
            hud_at,
            stud_end: view.stud_end,
            waves: view.waves,
        }
    }
}

/// The box round a moving mesh in its `place`, however it's turned, if it's
/// known.
fn in_ball(g: &GpuSection, place: &Place) -> Option<(Vec3, Vec3)> {
    let (middle, r) = g.ball?;
    let at = Vec3::from_array(place.origin) + glam::Quat::from_array(place.rot) * middle;
    Some((at - r, at + r))
}

/// A draw: which place it goes to, and its mesh.
pub(super) type Draw<'a> = (u32, &'a GpuSection);

impl<'a> Drawn<'a> {
    /// Whether there's nothing of a plan to show in the world.
    pub(super) fn no_ghosts(&self) -> bool {
        let g = &self.ghosts;
        g.ghost.is_empty() && g.blocked.is_empty() && g.frame.is_empty()
    }

    /// All sections, nearest first.
    pub(super) fn sections(&self) -> impl Iterator<Item = Draw<'a>> {
        (0..).zip(self.sections.iter().copied())
    }

    /// Those in view.
    pub(super) fn seen(&self) -> impl Iterator<Item = Draw<'a>> {
        (self.seen.iter()).map(|&i| (i, self.sections[i as usize]))
    }

    /// What moves on its own, and the gizmo, if it's in view.
    pub(super) fn moving(&self) -> impl Iterator<Item = Draw<'a>> {
        (self.moving_seen.iter()).map(|&i| (i, self.moving[(i - self.moving_at) as usize]))
    }

    /// What moves and casts shadows, if `light` sees it.
    pub(super) fn casting(&self, light: &Frustum) -> Vec<Draw<'a>> {
        (self.moving_at..)
            .zip(self.moving[..self.casting].iter().copied())
            .filter(|&(i, g)| {
                let there = in_ball(g, &self.places[i as usize]);
                there.is_none_or(|(lo, hi)| light.sees(lo, hi))
            })
            .collect()
    }

    /// Far terrain in view, nearest first, and whether nothing of it is left
    /// out.
    pub(super) fn far(&self) -> impl Iterator<Item = (u32, &'a Far, bool)> {
        (self.far_seen.iter()).map(|&n| {
            let (i, (key, far)) = (self.lods_at + n, &self.lods[n as usize]);
            (i, *far, self.far_whole(i, key, far))
        })
    }

    /// All far terrain, in view or not.
    pub(super) fn all_far(&self) -> impl Iterator<Item = (u32, &'a Far)> {
        (self.lods_at..).zip(self.lods.iter().map(|(_, far)| *far))
    }

    /// The nodes of all far terrain, and their places.
    pub(super) fn far_keys(&self) -> impl Iterator<Item = (u32, LodKey)> {
        (self.lods_at..).zip(self.lods.iter().map(|(k, _)| *k))
    }

    /// Where draw `i`'s mesh starts, camera-relative.
    pub(super) fn at(&self, i: u32) -> Vec3 {
        Vec3::from_array(self.places[i as usize].origin)
    }

    /// How far (units) section `i`'s nearest point is.
    pub(super) fn distance(&self, i: u32) -> f32 {
        let d = self.at(i);
        let nearest = (-d).clamp(Vec3::ZERO, Vec3::splat(SECTION_SIZE as f32));
        (d + nearest).length()
    }

    /// Whether nothing of section `i` is left out for the far terrain that
    /// takes over from it, nor any of its plants.
    pub(super) fn whole(&self, i: u32, g: &GpuSection) -> bool {
        let size = Vec3::splat((SECTION_SIZE + MAX_BRICK_EXTENT) as f32);
        let min = self.at(i);
        let far = min.abs().max((min + size).abs());
        let fade = crate::lod::fade().0 as f32;
        far.xz().length() < fade && (g.grass_free == 0 || far.length() < GRASS_FADE[0])
    }

    /// Whether nothing of far terrain's node in place `i` is.
    fn far_whole(&self, i: u32, key: &LodKey, far: &Far) -> bool {
        // (There's aether up there, with gaps in it.)
        if key.layer == brickstead_common::layer::Layer::Sky {
            return false;
        }
        let min = self.at(i);
        let nearest = (-min).clamp(Vec3::ZERO, far.extent.as_vec3()) + min;
        nearest.xz().length() > crate::lod::fade().1 as f32
    }

    /// Whether draw `i` is near enough for its studs to show (studs may
    /// overhang by a brick).
    pub(super) fn studs_show(&self, i: u32) -> bool {
        self.distance(i) < self.stud_end + MAX_BRICK_EXTENT as f32
    }

    /// How many faces of other shapes than boxes (that aren't see-through) to
    /// draw of section `i`, if plants show as far off as `reach`.
    pub(super) fn free_within(&self, i: u32, g: &GpuSection, reach: f32) -> u32 {
        if g.grass_free > 0 && self.distance(i) < reach {
            g.free + g.grass_free
        } else {
            g.free
        }
    }

    /// The figures' parts.
    pub(super) fn figures(&self) -> impl Iterator<Item = Draw<'a>> + use<'a> {
        let (at, world) = (self.figures_at, self.figures);
        (at..).zip(world.figures.iter().map(|f| &world.figure_parts[f.0]))
    }

    /// Draw the figures with the pipeline that's set, but for what's nearer
    /// the eye than `from`.
    pub(super) fn draw_figures(&self, pass: &mut wgpu::RenderPass, from: f64) {
        self.draw_parts(pass, self.figures_at, &self.figures.figures, from);
    }

    /// The same for what only casts a shadow of them.
    pub(super) fn draw_shades(&self, pass: &mut wgpu::RenderPass) {
        let at = self.figures_at + self.figures.figures.len() as u32;
        self.draw_parts(pass, at, &self.figures.shades, 0.0);
    }

    /// Draw `parts`, whose places start at `i`. (They're sorted, so all of a
    /// part go in one draw.)
    fn draw_parts(
        &self,
        pass: &mut wgpu::RenderPass,
        mut i: u32,
        parts: &[super::Placed],
        from: f64,
    ) {
        let shows = |p: &super::Placed| {
            from <= 0.0 || crate::avatar::joint_of(p).distance(self.eye) >= from
        };
        for same in parts.chunk_by(|a, b| a.0 == b.0 && shows(a) == shows(b)) {
            if !shows(&same[0]) {
                i += same.len() as u32;
                continue;
            }
            let part = &self.figures.figure_parts[same[0].0];
            part.draw_free(pass, 0..part.free, i..i + same.len() as u32);
            i += same.len() as u32;
        }
    }
}
