//! A frame, step by step: hear from the server, move, bring what's drawn
//! up to date, and draw it.

use std::time::Duration;

use brickstead_common::power::{Input, Key};
use brickstead_common::rules::{Eruptions, Storms};
use brickstead_common::season;
use brickstead_common::weather::Weather;
use brickstead_worldgen::{biome, swell, weather as climate};
use glam::DVec3;
use web_time::Instant;

use super::aim::View;
use super::{App, OWN_FIGURE, TitleStats};
use crate::avatar::{Figure, Stance};
use crate::camera::Camera;
use crate::input::bindings::{Act, On};
use crate::input::keys;
use crate::lit_air::LitAir;
use crate::renderer::{DAYLIGHT, Renderer};
use crate::session::SEATED_EYE;
use crate::sight::{Light, Whose};
use crate::sky::Sky;
use crate::sound::{Ambience, Sound};
use crate::terrain::TerrainEvent;
use crate::tools::Tool;

/// Longest frame step fed to movement, so a stall doesn't teleport the camera.
const MAX_DT: f32 = 0.1;
/// Distance (units) between the ripples a wader or a moving construct
/// leaves.
const WADE_STEP: f64 = 30.0;
/// How far above a player's eye their name tag floats, in units.
const LABEL_ABOVE_EYE: f64 = 20.0;
/// Nearer the eye than this, the player's own figure isn't drawn: the view
/// would be inside it.
const VIEW_IN_FIGURE: f64 = 14.0;
const VIEW_HIDE_FIGURE: f64 = 30.0;
/// How far off (units) others' torches and lamps on vehicles still light
/// what's about them.
const LIGHTS_SEEN: f64 = 20_000.0;

impl App {
    /// Do and draw a frame. True when the app should exit.
    pub(super) fn frame(&mut self) -> bool {
        self.times.start();
        self.apply_options();
        let now = Instant::now();
        let elapsed = self
            .last_frame
            .map_or(0.0, |last| (now - last).as_secs_f64());
        let dt = (elapsed as f32).min(MAX_DT);
        self.last_frame = Some(now);
        self.list_held &= self.pointer_locked() && !self.busy();
        let secs = dt as f64;
        let t = (now - self.started).as_secs_f64();

        if std::mem::take(&mut self.lost) {
            self.lost_world();
        }
        #[cfg(target_arch = "wasm32")]
        if self.see_to_update(now) {
            return false;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.see_to_update(now) {
            return true;
        }
        self.go_on_rejoining(now);
        self.show_backdrop();
        self.take_spawn(now);
        self.send_kept(false);
        // With a key sensor's settings open, a gamepad's button pressed or
        // stick pushed sets it.
        if let Some(k) = self.pads.poll() {
            self.set_panel(|p, state| p.read_key(k, state));
        }
        self.feel_sea();
        self.get_about(dt, elapsed);
        self.survive(dt);
        self.step_wilds(dt);
        self.times.done("move");
        if self.hear_server() {
            return true;
        }
        self.times.done("terrain");
        if self.renderer.is_none() {
            return false;
        }
        self.move_loose(dt);
        if let Some(t) = self.session.terrain() {
            self.fly.ride_along(&mut self.camera, t);
        }
        self.sit();
        self.times.done("loose");
        self.show_figures(secs);
        self.times.done("figures");
        self.dev_action(now);
        self.click_again(now);
        self.mine_on(dt);
        self.see_to_plans(dt);
        self.show_ui();
        self.hear_chat();
        self.make_splashes(t);
        self.show_text(now);
        self.times.done("ui");
        let picture = self.dev_picture(now);
        let exit = picture.is_some();
        #[cfg(not(target_arch = "wasm32"))]
        if let (Some(path), Some(renderer)) = (picture, &mut self.renderer) {
            renderer.save_next_frame(path);
        }
        let Some((sky, quake)) = self.show_weather(secs) else {
            return false;
        };
        self.times.done("weather");
        self.show_particles(secs);
        self.times.done("particles");
        let view = self.shaken(quake.max(self.fights.shake()), t);
        self.show_water(&view, secs, t);
        self.show_dark(&view, secs);
        self.times.done("water");
        if let Some(renderer) = &mut self.renderer {
            renderer.set_crosshair(self.view != View::Front && !self.fly.gear.rifle.aiming());
            renderer.set_lens(self.fly.gear.rifle_lens(&view));
            renderer.render(&view, sky, &mut self.times);
        }
        if !std::mem::replace(&mut self.shown, true) {
            #[cfg(not(target_arch = "wasm32"))]
            log::info!(
                "first frame after {:.2} s",
                self.started.elapsed().as_secs_f64()
            );
            #[cfg(target_arch = "wasm32")]
            {
                log::info!(
                    "first frame {:.1} s after the page",
                    crate::web::page::age()
                );
                crate::web::page::loaded();
            }
        }
        self.show_report();
        self.say_reports();
        self.show_title(now);
        if let Some(said) = self.times.end() {
            log::info!("frames: {said}");
            log::info!("  each: {}", crate::times::ASKED.tell());
            let jobs = self.session.terrain().and_then(|t| t.job_times().tell());
            if let Some(jobs) = jobs {
                log::info!("  jobs: {jobs}");
            }
        }
        exit
    }

    /// Go by the settings, as they are now.
    pub(super) fn apply_options(&mut self) {
        let o = self.menu.options;
        #[cfg(not(target_arch = "wasm32"))]
        self.updating.allow(o.updates);
        self.audio.volume = o.volume as f32 / 100.0;
        self.audio.weather = o.weather as f32 / 100.0;
        self.fly.mouse = o.mouse as f32 / 100.0;
        self.fly.invert_y = o.invert_y;
        self.camera.fov_y = (o.fov as f32).to_radians();
        if let Some(r) = &mut self.renderer {
            r.set_vsync(o.vsync);
            r.set_graphics(o.graphics);
        }
        let reach = o.graphics.distance as i32;
        crate::lod::set_reach(reach);
        if self.session.is_playing() && self.reach_said != Some(reach) {
            self.reach_said = Some(reach);
            self.session.reach(reach);
        }
        self.inventory.set_touch(self.touch.on);
        // (Natively only its size changes that, which it's told of. Asking
        // for it each frame waits for the X server: a quarter of a
        // millisecond, and now and then three.)
        #[cfg(target_arch = "wasm32")]
        self.fit();
        #[cfg(target_arch = "wasm32")]
        {
            use crate::web::page;
            // (Each frame, so soon enough after the click or key for it that
            // the browser allows it.)
            let was = self.fullscreen_set.unwrap_or(false);
            if o.fullscreen != was {
                if o.fullscreen {
                    page::fill_screen();
                } else {
                    page::leave_full_screen();
                }
                self.fullscreen_set = Some(o.fullscreen);
            } else {
                // Left by holding Escape, or filled for a tap.
                let is = page::is_full_screen();
                self.menu.options.fullscreen = is;
                self.fullscreen_set = Some(is);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(w) = &self.window
            && self.dev.hidden.is_none()
            && w.fullscreen().is_some() != o.fullscreen
            && self.fullscreen_set != Some(o.fullscreen)
        {
            // Asked for once: not every window system obliges.
            self.fullscreen_set = Some(o.fullscreen);
            let full = winit::window::Fullscreen::Borderless(None);
            w.set_fullscreen(o.fullscreen.then_some(full));
        }
    }

    /// The time to draw, in days: the server's, or the morning until it's
    /// said.
    pub(super) fn day(&self) -> f64 {
        if let Some(day) = self.dev.day {
            return day;
        }
        if self.session.is_backdrop() {
            return 0.31;
        }
        self.session.day().unwrap_or(0.35)
    }

    /// The weather clock and forced weather, from the server.
    fn weather_clock(&self) -> Option<crate::weather::Clock> {
        if self.session.is_backdrop() {
            let secs = self.session.weather().map_or(0.0, |c| c.0);
            return Some((secs, Some(Weather::Cloudy.into())));
        }
        #[cfg(not(target_arch = "wasm32"))]
        return crate::weather::asked_for(self.session.weather(), self.camera.pos);
        #[cfg(target_arch = "wasm32")]
        self.session.weather()
    }

    /// How high the sea's waves are round (x, z), and the wind there.
    fn waves_round(&self, (x, z): (f64, f64)) -> Option<(swell::Sizes, [f32; 2], f64)> {
        let seed = self.session.terrain()?.seed();
        let (secs, forced) = self.weather_clock()?;
        // (As the server has it: `Weathered`.)
        let wild = self.session.rules().storms == Storms::Damage;
        let look = |x, z| climate::at(seed, x, z, secs, forced);
        let sizes = swell::Sizes::round(seed, x, z, wild, look);
        Some((sizes, look(x, z).wind, secs))
    }

    /// The sea as it stands now, for walking and for the view.
    fn feel_sea(&mut self) {
        let (x, z) = (self.camera.pos.x, self.camera.pos.z);
        let seed = self.session.terrain().map(|t| t.seed());
        if let (Some(seed), Some((sizes, wind, secs))) = (seed, self.waves_round((x, z))) {
            let sea = if biome::icebound(seed, x, z) {
                swell::Sea::new(0.0)
            } else {
                swell::Sea::sized(sizes.at(x, z), wind).surging()
            };
            self.session.set_surface(crate::physics::Surface {
                sea,
                sizes: Some((sizes, wind)),
                secs,
                wake: self.wakes.height(x, z),
            });
        }
    }

    /// Walk, swim or fly on, unless we're riding.
    fn get_about(&mut self, dt: f32, elapsed: f64) {
        let riding = self.session.riding().is_some();
        self.crashes();
        if let Some(push) = self.session.take_shove().filter(|_| !riding) {
            self.fly.shove(push);
        }
        self.take_tool(riding);
        if self.busy() && matches!(self.fly.gear.held(), Some(Tool::Rifle(_) | Tool::Given(_))) {
            self.fly.gear.hold(None);
        }
        if riding {
            // (They get out as they are then, not onto where they stood on
            // it as they got in, turned as far as it has since.)
            self.fly.settle();
            self.let_go_of_it();
        } else if self.session.is_playing() && !self.is_dead() {
            let pad = self.pad_on_foot();
            self.fly.set_pad(pad);
            // Keep the automatic cadence through slow frames. Don't replay a
            // long pause such as a browser tab coming back into view.
            let sprint = self.fly.running();
            self.fly
                .gear
                .step_rifle(&self.camera, sprint, elapsed.min(0.25));
            (self.fly.gear).step_blaster(&self.camera, sprint, elapsed.min(0.25));
            let clock = self.weather_clock();
            (self.fly).feel(&self.weather, self.camera.pos, self.day(), clock);
            self.fly
                .update(&mut self.camera, dt, self.session.terrain());
            if let Some(push) = self.fly.pushing() {
                self.session.push(push);
            }
            if self.fly.drifts() && !std::mem::replace(&mut self.drift_told, true) {
                self.tell_of_drifting();
            }
            self.drawn_along(dt as f64);
        }
    }

    /// What the server says, and the terrain made for drawing. True if
    /// that's the end of a dev run.
    pub(super) fn hear_server(&mut self) -> bool {
        // Before there's anything to draw with, the world can already load.
        let (renderer, early) = (&mut self.renderer, &mut self.early);
        if let Some(r) = renderer {
            early.drain(..).for_each(|event| show_terrain(r, event));
        }
        let update = self.session.update(
            self.camera.pos,
            (self.camera.yaw, self.camera.pitch),
            (
                self.fly.gear.holding(),
                self.fly.gear.light(),
                self.fly.posture(),
            ),
            |event| match renderer {
                Some(r) => show_terrain(r, event),
                None => early.push(event),
            },
        );
        use brickstead_common::protocol::RifleSkin;
        for skin in [RifleSkin::Superbrick, RifleSkin::BrickedUp] {
            if std::mem::take(&mut self.session.empty_rifles[skin as usize]) {
                self.fly.gear.rifle.empty(skin);
            }
        }
        for after in self.fly.gear.rifle.bangs.drain(..) {
            self.audio.play_in_row(Sound::RifleShot, after);
        }
        if !self.fly.gear.rifle.shots.is_empty() {
            let (at, right) = self.fly.gear.rifle.ejection(&self.view_camera());
            for dir in self.fly.gear.rifle.shots.drain(..) {
                self.session.shoot(dir);
                self.particles.brass(at, right);
            }
        }
        self.hear_packs();
        if update.is_err() {
            log::error!("lost connection to the server");
            if self.dev.picture.is_some() {
                return true;
            }
            self.lost = true;
        }
        false
    }

    /// Bring what isn't fixed to the world up to now: labels, loose
    /// constructs, ropes and what turns.
    fn move_loose(&mut self, dt: f32) {
        let secs = self.weather_clock().map_or(0.0, |c| c.0);
        let plumbing = self.plumbing_label();
        let sea = self.sea_label();
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        renderer.set_labels(
            self.animals
                .labels(self.aimed_animal, self.camera.pos)
                .into_iter()
                .chain(sea)
                .chain(
                    self.session.players().map(|(id, at)| {
                        (at.eye + DVec3::Y * LABEL_ABOVE_EYE, self.session.name(id))
                    }),
                )
                .chain(plumbing)
                .chain(self.gizmo_keys.iter().map(|(at, key)| (*at, key.clone()))),
        );
        renderer.advance(dt);
        self.session.constructs_drawn(renderer.constructs_drawn());
        // Now and then: what stands in mooring ropes' way hardly changes.
        self.posts_in -= dt;
        if self.posts_in < 0.0
            && let Some(t) = self.session.terrain()
        {
            self.posts_in = 0.7;
            let ropes = renderer.ropes_near(self.camera.pos);
            let posts = ropes.into_iter().map(|(rope, space)| {
                let mut all = Vec::new();
                t.solid_boxes(space, |b| all.push(b));
                (rope, all)
            });
            renderer.set_posts(posts.collect());
        }
        if let Some(t) = self.session.terrain() {
            renderer.turn(dt as f64, secs, t.spins());
            renderer.set_beams(self.camera.pos, t.beams(secs));
        }
    }

    /// The keys that what they drive goes by, a bit each.
    pub(super) fn keys_read(&self) -> u64 {
        let ride = self.session.riding();
        ride.and_then(|r| Some(self.session.terrain()?.keys_read(r.id)))
            .unwrap_or(0)
    }

    /// Whether what they drive goes by a key of `act`.
    pub(super) fn drives_with(&self, act: Act) -> bool {
        let read = self.keys_read();
        self.keys().of(act).iter().any(|b| match b.on {
            On::Key(code) => keys::of(code).is_some_and(|k| read & k.bit() != 0),
            On::Mouse(_) => false,
        })
    }

    /// Riding: sit in the seat, turning with the vehicle, and send the
    /// controls when they change.
    fn sit(&mut self) {
        let Some(ride) = self.session.riding() else {
            self.ride_yaw = None;
            self.driven = Default::default();
            self.touch.lamps = false;
            return;
        };
        if self.touch.on {
            self.touch.lamps = self.keys_read() & Key::L.bit() != 0;
        }
        let seat = (self.renderer.as_ref())
            .and_then(|r| r.construct_point(ride.id, DVec3::from_array(ride.seat)));
        if let Some((seat, rot)) = seat {
            self.camera.pos = seat + DVec3::Y * SEATED_EYE;
            let ahead = rot * DVec3::from_array(ride.forward);
            // Face the way the seat does on getting in, then turn
            // with the vehicle.
            let (yaw, turned) = turned_with(self.ride_yaw, ahead);
            match self.ride_yaw {
                Some(_) => self.camera.yaw += turned as f32,
                None => {
                    self.camera.yaw = yaw as f32;
                    self.tell_of_views();
                }
            }
            self.ride_yaw = Some(yaw);
        }
        let input = if self.chat.is_typing()
            || self.panel.is_some()
            || (!self.pointer_locked() && self.dev.keys == 0)
        {
            Input::default()
        } else {
            let mut held = both(self.pads.input(), self.by_touch(true));
            held.keys |= self.keys_held.bits() | self.dev.keys;
            held
        };
        if input != self.driven {
            self.driven = input;
            self.session.drive(input);
        }
    }

    /// What the gamepad holds, for getting about on foot: nothing while
    /// something else is open. Its shoulder buttons go along the hotbar.
    pub(super) fn pad_on_foot(&mut self) -> Input {
        let busy = self.busy();
        let pad = if busy {
            Input::default()
        } else {
            self.pads.on_foot()
        };
        let was = std::mem::replace(&mut self.pad_keys, pad.keys);
        for (key, by) in [(Key::PAD_LB, 1), (Key::PAD_RB, -1)] {
            if pad.keys & !was & key.bit() != 0 && !self.session.looks_on() {
                self.builder.scroll(by);
                self.tick();
            }
        }
        let touch = if busy {
            Input::default()
        } else {
            self.by_touch(false)
        };
        let mut held = both(pad, touch);
        held.keys |= self.dev.keys;
        held
    }

    /// Everyone else and the animals, and the player too when seen from
    /// outside.
    fn show_figures(&mut self, dt: f64) {
        let riding = self.session.riding().is_some();
        let first = self.view == View::First || self.fly.gear.rifle.aiming();
        let outside = !first && self.view_camera().pos.distance(self.camera.pos) > VIEW_HIDE_FIGURE;
        let own = Stance {
            // (Going down as smoothly as the view does.)
            eye: self.camera.pos + DVec3::Y * self.fly.bend(),
            yaw: self.camera.yaw as f64,
            pitch: self.camera.pitch as f64,
            seated: riding,
            holding: self.fly.gear.holding(),
            light: self.fly.gear.light(),
            posture: self.fly.posture(),
            kit: self.kit(),
            grips: self.session.grips(self.fly.gear.holding()),
        };
        // The player's own is kept apart from the others' by its number,
        // which the server doesn't give out.
        // (Who only looks on has none.)
        let own = (!self.session.looks_on()).then_some((OWN_FIGURE, own));
        let all: Vec<(u32, Stance)> = self.session.players().chain(own).collect();
        self.figures.retain(|id, _| all.iter().any(|p| p.0 == *id));
        for &(id, at) in &all {
            self.figures
                .entry(id)
                .or_insert_with(|| Figure::new(at))
                .step(at, dt);
        }
        // Nor anyone we're standing in: all there'd be to see is their
        // inside.
        let view = self.view_camera();
        let within: Vec<u32> = (all.iter())
            .filter(|(_, at)| {
                let d = at.eye - view.pos;
                d.with_y(0.0).length() < VIEW_IN_FIGURE && d.y.abs() < 60.0
            })
            .map(|p| p.0)
            .collect();
        for (news, moves) in self.session.take_animals() {
            self.animals.told(news, moves, self.camera.pos);
        }
        for news in self.session.take_bands() {
            self.flocks.told(&news);
            self.animals.told_of_bands(&news);
            self.sealife.told(news, self.camera.pos);
        }
        self.show_zoo();
        let secs = self.weather_clock().map_or(0.0, |c| c.0);
        if let Some(seed) = self.session.terrain().map(|t| t.seed()) {
            self.whales.step(seed, self.camera.pos, secs);
            for at in self.whales.take_songs() {
                self.audio.play_at(Sound::Whale, at);
            }
        }
        let clock = self.sealife.clock();
        self.animals
            .step(dt, clock, self.camera.pos, self.session.terrain());
        self.flocks.fly(dt, clock);
        self.audio
            .hear_from(self.camera.pos, self.camera.yaw as f64);
        for (sound, at) in (self.animals.take_heard().into_iter()).chain(self.flocks.take_heard()) {
            self.audio.play_at(sound, at);
        }
        for (at, colour) in self.animals.take_motes() {
            self.particles.mote(at, colour.0);
        }
        for (at, dir) in self.animals.take_puffs() {
            self.particles.puff(at, dir);
        }
        self.show_thrown(dt);
        self.show_sealife(&view, dt);
        self.aimed_animal = self.look_at_animal();
        self.aimed_sea = self.look_at_sea().filter(|_| self.aimed_animal.is_none());
        self.show_line();
        // What the player sees of themselves, and what of them only casts a
        // shadow.
        let (own_body, own_shade) = match self.figures.get(&OWN_FIGURE) {
            Some(f) if first && self.session.is_playing() => f.own(self.tool_parts),
            _ => Default::default(),
        };
        // The player's own hands, if there's a tool in them.
        let mut own_hands = Vec::new();
        if first && !riding && self.session.is_playing() {
            let view = self.view_camera();
            own_hands = (self.fly.gear).first_person(&view, self.tool_parts, self.kit(), dt);
            own_hands.extend(self.shown_fish(&view));
        }
        let tool_parts = self.tool_parts;
        let going = self.going();
        let bags: Vec<_> = (self.bags_lying())
            .map(|at| crate::tools::show::left_lying(tool_parts, at, going))
            .collect();
        let given = tool_parts + crate::tools::show::given();
        let bolts: Vec<_> = (self.animals.thrown.placed())
            .chain(self.bolts.placed(given))
            .collect();
        let secs = self.weather_clock().map_or(0.0, |c| c.0);
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        let air = self.session.terrain().map(LitAir::new);
        renderer.set_figures(
            self.figures
                .iter()
                .filter(|&(&id, _)| (id != OWN_FIGURE || outside) && !within.contains(&id))
                .flat_map(|(&id, f)| {
                    let look = if id == OWN_FIGURE { 0 } else { id };
                    f.pose(look)
                        .into_iter()
                        .chain(f.worn(tool_parts))
                        .chain(f.tool(tool_parts))
                })
                .chain(own_body)
                .chain(own_hands)
                .chain(bags)
                .chain(self.animals.placed(&view, renderer.aspect()))
                .chain(bolts)
                .chain(self.flocks.placed())
                .chain(self.whales.placed())
                .chain(self.sealife.placed()),
            own_shade,
            |p| air.as_ref().map_or(DAYLIGHT, |a| a.packed(p)),
        );
        // The nearest of all lights that move about.
        let mut lights: Vec<Light> = (self.figures.iter())
            .filter(|&(&id, _)| id != OWN_FIGURE || outside)
            .filter_map(|(&id, f)| {
                let shines = f.shines()?;
                Some(Light {
                    whose: Whose::Player(id),
                    shines,
                    soon: shines.dir,
                    by: f.eye(),
                })
            })
            .collect();
        if !outside {
            let own = self.fly.gear.own_light(&view);
            lights.extend(own.map(|shines| Light {
                whose: Whose::Own,
                shines,
                soon: shines.dir,
                by: view.pos,
            }));
        }
        drop(air);
        lights.extend(self.bolts.lights(view.pos));
        if let Some(terrain) = self.session.terrain_mut() {
            lights.extend(terrain.lamps());
            lights.extend(terrain.beams(secs).filter_map(|b| b.light()));
            let far = |l: &Light| l.shines.at.distance_squared(view.pos);
            lights.retain(|l| far(l) < LIGHTS_SEEN * LIGHTS_SEEN);
            lights.sort_by(|a, b| far(a).total_cmp(&far(b)));
            renderer.set_hand_lights(terrain.show_lights(&lights));
        } else {
            renderer.set_hand_lights(Default::default());
        }
        let mut treads: Vec<_> = self.figures.values().flat_map(|f| f.treads()).collect();
        let eye = self.camera.pos;
        treads.sort_by(|a, b| {
            let far = |t: &(DVec3, f32)| t.0.distance_squared(eye);
            far(a).total_cmp(&far(b))
        });
        renderer.set_walkers(treads);
    }

    /// What lives in the water about `view`.
    fn show_sealife(&mut self, view: &Camera, dt: f64) {
        let day = self.day();
        let Some(renderer) = &self.renderer else {
            return;
        };
        let now = crate::sealife::Now {
            day,
            view: crate::animals::View::new(view, renderer.aspect()),
        };
        // (Who only looks on frightens nobody.)
        let people: Vec<_> = self.figures.values().map(|f| f.eye()).collect();
        let (terrain, strays) = (self.session.terrain(), self.animals.strays());
        self.sealife.step(dt, &now, terrain, &people, strays);
        self.sealife.pose(&now.view);
    }

    /// What foes have thrown, and the bits that fly.
    fn show_thrown(&mut self, dt: f64) {
        for bolt in self.session.take_bolts() {
            self.animals.thrown.add(bolt);
        }
        let me = self.camera.pos - DVec3::Y * 20.0;
        let shown = (self.animals.thrown).step(dt, me, self.session.terrain());
        for (at, colour) in shown.trails {
            self.particles.chip(at, colour);
        }
        for (at, way, kind) in shown.leave {
            self.particles.leaves(kind, at, way);
        }
        let mut heard = shown.heard;
        for (at, kind) in shown.bursts {
            self.bursts(kind, at, &mut heard);
        }
        for (sound, at) in heard {
            self.audio.play_at(sound, at);
        }
        self.show_fights(dt);
        for (at, colour) in self.animals.take_bits() {
            let round = DVec3::splat(12.0);
            self.particles.burst(at - round, at + round, colour);
        }
    }

    fn hear_chat(&mut self) {
        if let Some(text) = self.clipboard.pasted() {
            if self.menu.is_open() {
                self.menu.paste(&text);
            } else if self.plans.shelf.is_open() {
                self.plans.shelf.enter(&text);
            } else {
                self.chat.type_text(&text);
            }
        }
        let mut chatted = false;
        let said = self.session.take_chat();
        for line in said.into_iter().filter(|_| self.session.is_playing()) {
            self.chat.push(line);
            chatted = true;
        }
        if chatted {
            self.audio.play(Sound::Chat, 1.0);
        }
    }

    /// The splashes, rings and sounds of getting about.
    fn make_splashes(&mut self, t: f64) {
        for (sound, volume) in self.fly.take_sounds() {
            if sound == Sound::Splash {
                self.ripples.add(self.camera.pos, t, volume);
                self.wakes.splash(self.camera.pos, volume);
            }
            self.audio.play(sound, volume);
        }
        for (at, colour) in self.fly.gear.take_chips() {
            self.particles.chip(at, colour.0);
        }
        self.make_ripples(t);
    }

    /// The sky and weather, and what's heard and flies about in it: what
    /// to draw the sky as, and how hard the ground shakes.
    fn show_weather(&mut self, dt: f64) -> Option<(Sky, f64)> {
        // A server only says which world it is once we've joined.
        if let Some(seed) = self.session.seed().filter(|&s| s != self.weather.seed()) {
            self.weather = crate::weather::WeatherState::new(seed);
        }
        let day = self.day();
        let year = season::year(day, self.session.rules().seasons);
        let sky = crate::sky::in_season(day, year.sun);
        let clock = self.weather_clock();
        let Some(renderer) = &mut self.renderer else {
            return None;
        };
        renderer
            .climes
            .set(self.weather.seed(), year, self.camera.pos);
        let terrain = self.session.terrain();
        let world = terrain.map(|t| (t.registry(), t.world()));
        let made = terrain.map(|t| t.generated());
        self.weather.year = year;
        self.weather.still = self.session.rules().storms == Storms::Off;
        self.weather.erupt = self.session.rules().eruptions != Eruptions::Off;
        let (view, sounds) = (self.weather).update(dt, self.camera.pos, clock, world, made);
        for (sound, volume, at) in sounds {
            self.audio.play_towards(sound, volume, at);
        }
        let eye = self.camera.pos;
        let warm = brickstead_worldgen::biome::temperature(self.weather.seed(), eye.x, eye.z);
        let winter = (season::colder(&year, warm) / 0.3).min(1.0) as f32;
        // (Where there's a winter to come.)
        let coldest = season::Year { chill: 1.0, ..year };
        let shed = if season::colder(&coldest, warm) > 0.15 {
            (year.turned * (1.0 - year.withered)) as f64
        } else {
            0.0
        };
        let mut mix = [0.0; Ambience::ALL.len()];
        if let Some(t) = terrain {
            let out = crate::soundscape::Out {
                hour: day.rem_euclid(1.0),
                rain: view.here[1],
                roofed: self.weather.under_roof(),
                winter,
            };
            let falls = self.currents.falls();
            mix = self.soundscape.update(dt, self.camera.pos, &out, &falls, t);
            for (sound, share) in [(Ambience::Stream, 1.0), (Ambience::Waterfall, 0.5)] {
                let heard = &mut mix[sound as usize];
                *heard = heard.max(share * self.soundscape.rushing());
            }
            for (sound, volume, way) in self.soundscape.take_calls() {
                let (z, x) = (way as f64).sin_cos();
                let at = eye + 10_000.0 * DVec3::new(x, 0.0, z);
                self.audio.play_towards(sound, volume, at);
            }
        }
        // (Under water there's no weather.)
        if mix[Ambience::Underwater as usize] == 0.0 {
            self.weather.ambience(view.here, &mut mix);
        }
        self.fly.gear.ambience(&mut mix);
        let jets = (self.session.terrain().into_iter()).flat_map(|t| t.jets());
        mix[Ambience::Jet as usize] = crate::soundscape::jets(self.camera.pos, jets);
        let pumps = (self.session.terrain().into_iter()).flat_map(|t| t.pumps());
        mix[Ambience::Pump as usize] = crate::soundscape::pumps(self.camera.pos, pumps);
        // (Not from in the water, which is one dull sound anyway.)
        self.audio.muffle(self.weather.shut_in());
        self.audio.ambience(mix);
        let quake = view.quake as f64;
        let (sky, fog) = crate::weather::sky(sky, &view);
        let warm = self.soundscape.warm();
        let (sky, fog) = crate::weather::realm_sky(sky, fog, self.camera.pos.y, warm);
        let sky = crate::weather::firelight(sky, &view);
        let wind = crate::weather::wind(&view) as f64;
        let out = crate::flocks::Out::new(day, view.here);
        self.animals.set_hour(out.hour);
        renderer.set_weather(view, fog);
        if let Some(t) = self.session.terrain() {
            self.particles
                .blow(self.camera.pos, wind, &self.weather, t, shed, dt);
            if self.dev.flocks {
                let asks = self.flocks.all_come(dt);
                asks.into_iter().for_each(|a| self.session.chat(a));
            }
            self.flocks.step(dt, self.camera.pos, &out, t);
            (self.flocks).soar(dt, self.camera.pos, &out, (&self.weather, clock));
        }
        Some((sky, quake))
    }

    fn show_particles(&mut self, dt: f64) {
        let clock = self.weather_clock().unwrap_or((0.0, None));
        let erupt = self.session.rules().eruptions != Eruptions::Off;
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        self.particles.update(dt);
        if let Some(t) = self.session.terrain_mut() {
            let news = t.take_news();
            for at in news.blown {
                self.particles.blows_up(at);
            }
            let mut steam = news.steam;
            if self.weather.rains() {
                steam.extend(news.cooled);
            }
            self.particles.quenched(steam, self.camera.pos, dt);
            self.particles.rushes(self.camera.pos, &news.fronts);
            (self.soundscape).rush(dt, self.camera.pos, &news.fronts);
            for (at, open) in news.doors {
                let sound = if open {
                    Sound::DoorOpen
                } else {
                    Sound::DoorShut
                };
                self.audio.play_at(sound, at);
            }
            for at in news.levers {
                self.audio.play_at(Sound::Lever, at);
            }
            let eye = self.camera.pos;
            let here = brickstead_worldgen::realms::rooms::circuit(t.seed(), eye.as_i64vec3());
            // (Not of what was so before one came.)
            let changed = news.changed.iter().filter(|_| t.is_loaded());
            if let Some((_, on)) = changed.into_iter().find(|n| Some(n.0) == here) {
                let sound = if *on {
                    Sound::LightsBack
                } else {
                    Sound::LightsOut
                };
                self.audio.play_at(sound, eye + 60.0 * DVec3::Y);
            }
        }
        if let Some(seed) = self.session.terrain().map(|t| t.seed()) {
            let vents = crate::particles::vents_near(seed, self.camera.pos, clock);
            self.particles.vents(self.camera.pos, &vents, dt);
            let eye = self.camera.pos;
            for at in self.particles.eruptions(seed, eye, clock, erupt, dt) {
                self.audio.play_at(Sound::Blast, at);
            }
            let far = |v: &&crate::particles::Vent| v.at.distance_squared(self.camera.pos);
            let crater =
                (vents.iter().filter(|v| !v.underwater)).min_by(|a, b| far(a).total_cmp(&far(b)));
            renderer.set_crater(crater.map(|v| (v.at, v.radius as f32)));
            self.particles
                .spray(self.camera.pos, &self.currents.falls(), dt);
            if let Some(t) = self.session.terrain() {
                self.particles.lava(self.camera.pos, t, &vents, dt);
                self.particles.jets(self.camera.pos, t.jets(), dt);
                let wet = self.weather.wet();
                self.particles.wheels(self.camera.pos, t, wet, dt);
                self.particles.drips(self.camera.pos, t, dt);
                self.particles.rooms(self.camera.pos, t, dt);
                for (sound, at) in self.particles.take_heard() {
                    self.audio.play_at(sound, at);
                }
            }
        }
        let mut bits = Vec::new();
        bits.extend(self.particles.mesh().map(|m| (m, crate::particles::SCALE)));
        bits.extend((self.particles.far_mesh()).map(|m| (m, crate::particles::FAR_SCALE)));
        bits.extend(self.particles.eruption_meshes());
        bits.retain(|((_, mesh), _)| !mesh.quads.is_empty());
        let air = self.session.terrain().map(LitAir::new);
        let lit = air.map_or(DAYLIGHT, |a| a.packed(self.camera.pos));
        renderer.set_particles(&bits, lit);
        renderer.set_cracks(self.fights.cracks.meshes(self.camera.pos), lit);
    }

    /// The view, with the ground shaking (only what's seen: aiming stays
    /// steady).
    fn shaken(&self, quake: f64, t: f64) -> Camera {
        let mut view = self.view_camera();
        if quake > 0.0 && !self.fly.gear.rifle.aiming() {
            let shake = |a: f64, b: f64| 0.6 * (a * t).sin() + 0.4 * (b * t).sin();
            view.pos +=
                DVec3::new(shake(41.0, 67.0), shake(53.0, 79.0), shake(47.0, 71.0)) * (2.5 * quake);
            view.pitch += (0.005 * quake * shake(37.0, 61.0)) as f32;
            view.yaw += (0.004 * quake * shake(33.0, 57.0)) as f32;
        }
        if let Some(terrain) = self.session.terrain() {
            view.pos = crate::water::clear_of_surface(terrain, view.pos);
        }
        view
    }

    fn show_water(&mut self, view: &Camera, dt: f64, t: f64) {
        let round = self.waves_round((view.pos.x, view.pos.z));
        let pushes = self.session.take_waves();
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        let body = self.fly.body(&self.camera);
        if let Some(land) = self.session.terrain_mut() {
            land.clock = t;
            // (Standing in a boat's hold under the sea's level is being dry.)
            let mid = body.map(|b| (b.min + b.max) / 2.0);
            let low = body.map(|b| ((b.min + b.max) / 2.0).with_y(b.min.y + 6.0));
            land.in_hold = mid.filter(|_| low.is_some_and(|p| renderer.in_hull(p)));
        }
        let terrain = self.session.terrain();
        let underwater = terrain.and_then(|terrain| crate::water::under(terrain, view.pos));
        renderer.set_water(t, self.ripples.live(t), underwater);
        renderer.set_detail(terrain.map_or(&[], |t| t.detail()));
        if let Some(terrain) = terrain {
            renderer.set_whole(terrain.whole());
            self.wakes.update(terrain, view.pos, dt, &pushes);
            self.currents
                .update(terrain.seed(), terrain.world(), view.pos, dt);
        }
        renderer.set_waves(self.wakes.take());
        renderer.set_currents(self.currents.take());
        if let (Some(seed), Some((sizes, wind, secs))) =
            (self.session.terrain().map(|t| t.seed()), round)
        {
            let (x, z) = (view.pos.x, view.pos.z);
            let warmth = biome::water_warmth(seed, x, z);
            renderer.set_swell(&sizes, wind, (x, z), secs, warmth);
        }
    }

    /// Ripples from wading through water and from constructs moving in or
    /// over it.
    pub(super) fn make_ripples(&mut self, t: f64) {
        let Some(terrain) = self.session.terrain() else {
            return;
        };
        let wading = self
            .fly
            .body(&self.camera)
            .filter(|b| crate::physics::wet(terrain, *b));
        match (wading, self.waded) {
            (Some(_), Some(from)) if from.distance(self.camera.pos) < WADE_STEP => {}
            (Some(_), _) => {
                self.ripples.add(self.camera.pos, t, 0.4);
                self.waded = Some(self.camera.pos);
            }
            (None, _) => self.waded = None,
        }
        let Some(renderer) = &self.renderer else {
            return;
        };
        let centres = renderer.construct_centres();
        self.construct_ripples
            .retain(|id, _| centres.iter().any(|(c, _)| c == id));
        for (id, at) in centres {
            let last = self.construct_ripples.get(&id);
            if last.is_some_and(|l| l.distance(at) < WADE_STEP) {
                continue;
            }
            self.construct_ripples.insert(id, at);
            // Its centre may ride well above the water (a hovercraft).
            self.ripples
                .disturb(terrain, at - DVec3::Y * 30.0, 30.0, t, 0.6);
        }
    }

    fn show_title(&mut self, now: Instant) {
        let Some(renderer) = &self.renderer else {
            return;
        };
        self.title.frames += 1;
        let since = now - *self.title.since.get_or_insert(now);
        if since >= Duration::from_secs(1) {
            let fps = self.title.frames as f64 / since.as_secs_f64();
            let (sections, quads, studs) = renderer.stats();
            let loading = if self.session.is_loaded() {
                ""
            } else {
                ", loading"
            };
            log::debug!("{fps:.0} fps, {sections} sections, {quads} quads, {studs} studs{loading}");
            if let Some(window) = &self.window {
                window.set_title(&format!(
                    "{} - {fps:.0} fps, {sections} sections, {:.2}M quads, {:.2}M studs{loading}",
                    brickstead_common::GAME_NAME,
                    quads as f64 / 1e6,
                    studs as f64 / 1e6,
                ));
            }
            self.title = TitleStats {
                frames: 0,
                since: Some(now),
                fps,
            };
        }
    }
}

/// Which way a seat faces that points `ahead`, about +Y, and how far whoever
/// sits in it turns with it if that was `last`. Straight up or down there's no
/// saying, and going over past that it faces the other way at once: neither
/// turns them round.
pub(super) fn turned_with(last: Option<f64>, ahead: DVec3) -> (f64, f64) {
    use std::f64::consts::{FRAC_PI_2, PI, TAU};
    const STEEP: f64 = 0.98;
    let yaw = (-ahead.x).atan2(-ahead.z);
    let Some(last) = last else {
        return (yaw, 0.0);
    };
    if ahead.y.abs() > STEEP {
        return (last, 0.0);
    }
    let turned = (yaw - last + PI).rem_euclid(TAU) - PI;
    (
        yaw,
        if turned.abs() > FRAC_PI_2 {
            0.0
        } else {
            turned
        },
    )
}

/// What a gamepad and fingers hold together: what a finger pushes goes
/// before the pad's stick.
fn both(pad: Input, touch: Input) -> Input {
    Input {
        keys: pad.keys | touch.keys,
        axes: std::array::from_fn(|k| match touch.axes[k] {
            0 => pad.axes[k],
            pushed => pushed,
        }),
    }
}

/// Have `renderer` draw what's changed about the terrain.
fn show_terrain(renderer: &mut Renderer, event: TerrainEvent) {
    match event {
        TerrainEvent::Upload(pos, mesh) => renderer.upload_section(pos, &mesh),
        TerrainEvent::Remove(pos, sight) => renderer.remove_section(pos, sight),
        TerrainEvent::Recolour(pos, mesh) => renderer.recolour_section(pos, &mesh),
        TerrainEvent::Relight(pos, lights) => renderer.relight_section(pos, &lights),
        TerrainEvent::Turners(pos, turners) => renderer.set_turners(pos, turners),
        TerrainEvent::UploadLod(key, lod) => renderer.upload_lod(key, &lod),
        TerrainEvent::RemoveLod(key) => renderer.remove_lod(key),
        TerrainEvent::Construct(id, place, meshes, turners, hull) => {
            renderer.add_construct(id, place, &meshes, &turners, hull)
        }
        TerrainEvent::ConstructMove(id, offset, rot) => renderer.move_construct(id, offset, rot),
        TerrainEvent::ConstructSettle(id, offset, rot) => {
            renderer.settle_construct(id, offset, rot, crate::terrain::SETTLE_GLIDE)
        }
        TerrainEvent::ConstructGone(id) => renderer.remove_construct(id),
        TerrainEvent::Moored(id, ropes) => renderer.moor_construct(id, ropes),
    }
}
