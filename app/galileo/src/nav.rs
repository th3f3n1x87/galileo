//! Mouse/keyboard navigation and fly-to animation for the orbit camera.

use eframe::egui::{self, Key, PointerButton, Pos2, Rect, Response};
use galileo_core::camera::{MAX_RANGE, ViewState};
use galileo_core::ellipsoid::{ecef_to_lla, lla_to_ecef};
use galileo_core::{DVec3, LatLon, OrbitCamera, Ray};

use crate::walk::Walk;

struct Flight {
    from: OrbitCamera,
    to: OrbitCamera,
    start: f64,
    duration: f64,
}

#[derive(Default)]
pub struct Navigator {
    pub camera: OrbitCamera,
    grab: Option<DVec3>,
    flight: Option<Flight>,
    /// Smoothed terrain height under the target.
    target_ground: Option<f64>,
    /// Wheel zoom still to apply (natural log of the range factor), eased over a few frames.
    zoom_pending: f64,
    /// World point kept under the cursor while the wheel zoom eases, with its screen position (px).
    zoom_anchor: Option<(DVec3, (f64, f64))>,
    /// Ground-level exploration; while set it drives `camera`.
    pub walk: Option<Walk>,
    last_tick: Option<f64>,
}

/// Time constant of the wheel zoom easing (seconds).
const ZOOM_EASE: f64 = 0.09;

/// Intersect a ray with the sphere of radius `r` centered at the earth center.
fn ray_sphere(ray: &Ray, r: f64) -> Option<DVec3> {
    let b = ray.origin.dot(ray.dir);
    let c = ray.origin.length_squared() - r * r;
    let disc = b * b - c;
    if disc < 0.0 {
        return None;
    }
    let s = disc.sqrt();
    let t = if -b - s >= 0.0 { -b - s } else { -b + s };
    (t >= 0.0).then(|| ray.at(t))
}

/// Ray / terrain intersection: ellipsoid inflated by the local terrain height, refined iteratively.
pub fn pick_ground(
    view: &ViewState,
    px: f64,
    py: f64,
    height: &dyn Fn(LatLon) -> f64,
) -> Option<(DVec3, LatLon, f64)> {
    let ray = view.ray(px, py);
    let mut h = 0.0;
    let mut hit = ray.hit_ellipsoid(0.0)?;
    for _ in 0..4 {
        let lla = ecef_to_lla(hit);
        let nh = height(LatLon::new(lla.lat, lla.lon));
        if (nh - h).abs() < 0.5 {
            break;
        }
        h = nh;
        hit = match ray.hit_ellipsoid(h) {
            Some(p) => p,
            None => break,
        };
    }
    let lla = ecef_to_lla(hit);
    Some((hit, LatLon::new(lla.lat, lla.lon), h))
}

impl Navigator {
    pub fn new(camera: OrbitCamera) -> Self {
        Self {
            camera,
            ..Default::default()
        }
    }

    pub fn is_flying(&self) -> bool {
        self.flight.is_some()
    }

    pub fn walking(&self) -> bool {
        self.walk.is_some()
    }

    /// Go down to the ground at `at` (pegman dropped on the globe).
    pub fn enter_walk(&mut self, at: LatLon, now: f64, ground: f64) {
        self.flight = None;
        self.stop_zoom();
        self.walk = Some(Walk::enter(&self.camera, at, now, ground));
    }

    /// Leave ground level, flying up to an orbit view of the current spot.
    pub fn exit_walk(&mut self, now: f64) {
        if let Some(w) = self.walk.take() {
            self.camera = w.to_orbit();
            let to = w.exit_camera();
            self.target_ground = Some(to.target_alt);
            self.fly_to(to, now, 1.5);
        }
    }

    pub fn fly_to(&mut self, to: OrbitCamera, now: f64, speed: f64) {
        if let Some(w) = self.walk.take() {
            self.camera = w.to_orbit();
        }
        let a = lla_to_ecef(self.camera.target.lat, self.camera.target.lon, 0.0).normalize();
        let b = lla_to_ecef(to.target.lat, to.target.lon, 0.0).normalize();
        let angle = a.dot(b).clamp(-1.0, 1.0).acos();
        let zoom = (to.range / self.camera.range).ln().abs();
        let duration = ((0.8 + angle * 2.0 + zoom * 0.15) / speed.max(0.1)).clamp(0.4, 5.0);
        self.flight = Some(Flight {
            from: self.camera,
            to,
            start: now,
            duration,
        });
    }

    pub fn stop(&mut self) {
        self.flight = None;
    }

    fn stop_zoom(&mut self) {
        self.zoom_pending = 0.0;
        self.zoom_anchor = None;
    }

    /// Change the range by `exp(step)` keeping the anchor (if any) under its screen position.
    fn zoom_by(&mut self, step: f64, view: &ViewState) {
        let before = self.camera.range;
        self.camera.range = (before * step.exp()).clamp(2.0, MAX_RANGE);
        if self.camera.range == before {
            self.stop_zoom();
            return;
        }
        if let Some((a, (x, y))) = self.zoom_anchor {
            let v2 = self.camera.view(view.width, view.height, self.camera.range);
            if let Some(c) = ray_sphere(&v2.ray(x, y), a.length()) {
                self.camera.rotate_globe(a, c);
            }
        }
    }

    /// Camera looking at a lat/lon bounding box (west, south, east, north).
    pub fn camera_for_bbox(&self, bbox: [f64; 4], min_range: f64) -> OrbitCamera {
        let c = LatLon::new((bbox[1] + bbox[3]) * 0.5, (bbox[0] + bbox[2]) * 0.5);
        let diag = galileo_core::geodesy::distance(
            LatLon::new(bbox[1], bbox[0]),
            LatLon::new(bbox[3], bbox[2]),
        );
        let fov = self.camera.fov_y.to_radians();
        let range = (diag * 0.6 / (fov * 0.5).tan()).clamp(min_range, MAX_RANGE * 0.5);
        OrbitCamera {
            target: c,
            target_alt: 0.0,
            range,
            heading: 0.0,
            tilt: 0.0,
            fov_y: self.camera.fov_y,
        }
    }

    /// Advance animation and keep the camera above the terrain. Returns true while animating.
    pub fn tick(&mut self, now: f64, height: &dyn Fn(LatLon) -> f64) -> bool {
        let dt = self.last_tick.map_or(0.016, |t| (now - t).clamp(0.0, 0.1));
        self.last_tick = Some(now);
        if let Some(w) = &mut self.walk {
            let moving = w.tick(now, dt, height);
            self.camera = w.to_orbit();
            return moving;
        }
        let mut animating = false;
        if let Some(f) = &self.flight {
            let t = ((now - f.start) / f.duration).clamp(0.0, 1.0);
            self.camera = OrbitCamera::interpolate(&f.from, &f.to, t);
            if t >= 1.0 {
                self.flight = None;
            }
            animating = true;
        }
        // Follow terrain under the target smoothly.
        let g = height(self.camera.target);
        let s = self.target_ground.get_or_insert(g);
        *s += (g - *s) * 0.25;
        if (g - *s).abs() > 0.5 {
            animating = true;
        }
        self.camera.target_alt = *s;
        // Never let the eye go below the terrain.
        for _ in 0..30 {
            let eye = self.camera.eye_lla();
            let ground = height(LatLon::new(eye.lat, eye.lon));
            if eye.alt >= ground + 3.0 {
                break;
            }
            if self.camera.tilt > 1.0 {
                self.camera.tilt -= 1.5;
            } else {
                self.camera.range += ground + 3.0 - eye.alt;
            }
        }
        self.camera.clamp();
        animating
    }

    /// Handle pointer and keyboard input over the viewport. `rect` is in points, the view in pixels.
    #[allow(clippy::too_many_arguments)]
    pub fn handle_input(
        &mut self,
        ui: &egui::Ui,
        response: &Response,
        rect: Rect,
        view: &ViewState,
        ppp: f32,
        zoom_speed: f64,
        height: &dyn Fn(LatLon) -> f64,
    ) -> bool {
        let to_px = |p: Pos2| {
            (
                ((p.x - rect.min.x) * ppp) as f64,
                ((p.y - rect.min.y) * ppp) as f64,
            )
        };
        if let Some(w) = &mut self.walk {
            let (mut changed, exit) = w.input(ui, response);
            if response.double_clicked()
                && let Some(p) = response.interact_pointer_pos()
            {
                let (x, y) = to_px(p);
                if let Some((_, ll, _)) = pick_ground(view, x, y, height) {
                    w.glide_to(ll, ui.input(|i| i.time));
                    changed = true;
                }
            }
            if exit {
                self.exit_walk(ui.input(|i| i.time));
                changed = true;
            }
            return changed;
        }
        let mut changed = false;
        let (modifiers, dt) = ui.input(|i| (i.modifiers, i.stable_dt as f64));
        let pointer = response.hover_pos().or(response.interact_pointer_pos());

        // Left drag: grab the globe (shift = rotate/tilt instead).
        let rotate_mode = response.dragged_by(PointerButton::Middle)
            || (response.dragged_by(PointerButton::Primary) && (modifiers.shift || modifiers.ctrl));
        if response.drag_started_by(PointerButton::Primary) && !modifiers.shift && !modifiers.ctrl {
            self.stop();
            self.stop_zoom();
            self.grab = response
                .interact_pointer_pos()
                .and_then(|p| {
                    let (x, y) = to_px(p);
                    pick_ground(view, x, y, height)
                })
                .map(|(w, _, _)| w);
        }
        if response.drag_stopped() {
            self.grab = None;
        }
        if rotate_mode {
            self.stop();
            let d = response.drag_delta();
            self.camera.heading -= d.x as f64 * 0.3;
            self.camera.tilt += d.y as f64 * 0.3;
            changed = true;
        } else if response.dragged_by(PointerButton::Primary)
            && let (Some(g), Some(p)) = (self.grab, response.interact_pointer_pos())
        {
            let (x, y) = to_px(p);
            if let Some(c) = ray_sphere(&view.ray(x, y), g.length()) {
                self.camera.rotate_globe(g, c);
                changed = true;
            }
        }
        // Right drag: zoom (Google Earth style).
        if response.dragged_by(PointerButton::Secondary) {
            self.stop();
            self.stop_zoom();
            let dy = response.drag_delta().y as f64;
            self.camera.range *= (dy * 0.01 * zoom_speed).exp();
            changed = true;
        }

        // Wheel: zoom towards the cursor. Each notch adds to a target that is reached with an
        // exponential ease, so the motion is continuous instead of one jump per notch.
        if response.hovered() {
            let scroll = ui.input(|i| {
                // Raw wheel events: egui's smoothed delta would be eased twice.
                let wheel: f32 = i
                    .events
                    .iter()
                    .map(|e| match e {
                        egui::Event::MouseWheel { unit, delta, .. } => {
                            delta.y
                                * match unit {
                                    egui::MouseWheelUnit::Point => 1.0,
                                    egui::MouseWheelUnit::Line => 50.0,
                                    egui::MouseWheelUnit::Page => 500.0,
                                }
                        }
                        _ => 0.0,
                    })
                    .sum();
                wheel + i.zoom_delta().ln() * 300.0
            }) as f64;
            if scroll.abs() > 0.01
                && let Some(p) = pointer
            {
                self.stop();
                let (x, y) = to_px(p);
                let moved = self
                    .zoom_anchor
                    .is_none_or(|(_, (ax, ay))| (ax - x).abs() + (ay - y).abs() > 2.0);
                if moved {
                    self.zoom_anchor = pick_ground(view, x, y, height).map(|(w, _, _)| (w, (x, y)));
                }
                let step = -scroll * 0.0025 * zoom_speed;
                // Reversing direction cancels the remaining motion instead of fighting it.
                if step * self.zoom_pending < 0.0 {
                    self.zoom_pending = 0.0;
                }
                self.zoom_pending += step;
            }
        }
        if self.zoom_pending != 0.0 {
            let k = 1.0 - (-dt.max(1e-3) / ZOOM_EASE).exp();
            let step = if self.zoom_pending.abs() < 1e-3 {
                self.zoom_pending
            } else {
                self.zoom_pending * k
            };
            self.zoom_pending -= step;
            self.zoom_by(step, view);
            if self.zoom_pending == 0.0 {
                self.zoom_anchor = None;
            }
            changed = true;
        }

        // Double click: zoom in (left) / out (right) around the clicked point.
        if response.double_clicked()
            && let Some(p) = pointer
        {
            let (x, y) = to_px(p);
            if let Some((_, ll, _)) = pick_ground(view, x, y, height) {
                let mut to = self.camera;
                to.target = ll;
                to.range = (self.camera.range * 0.33).max(30.0);
                self.fly_to(to, ui.input(|i| i.time), 1.5);
            }
        }
        if response.double_clicked_by(PointerButton::Secondary) {
            let mut to = self.camera;
            to.range = (self.camera.range * 3.0).min(MAX_RANGE);
            self.fly_to(to, ui.input(|i| i.time), 1.5);
        }

        // Keyboard (only when no text field has focus).
        if !ui.ctx().egui_wants_keyboard_input() {
            let k = |key: Key| ui.input(|i| i.key_down(key));
            let pan = self.camera.range * 0.8 * dt;
            let mut pan_dir: Option<(f64, f64)> = None;
            if modifiers.shift {
                let rot = 60.0 * dt;
                if k(Key::ArrowLeft) {
                    self.camera.heading += rot;
                    changed = true;
                }
                if k(Key::ArrowRight) {
                    self.camera.heading -= rot;
                    changed = true;
                }
                if k(Key::ArrowUp) {
                    self.camera.tilt += rot * 0.6;
                    changed = true;
                }
                if k(Key::ArrowDown) {
                    self.camera.tilt -= rot * 0.6;
                    changed = true;
                }
            } else {
                let mut dx = 0.0;
                let mut dy = 0.0;
                if k(Key::ArrowLeft) {
                    dx -= 1.0;
                }
                if k(Key::ArrowRight) {
                    dx += 1.0;
                }
                if k(Key::ArrowUp) {
                    dy += 1.0;
                }
                if k(Key::ArrowDown) {
                    dy -= 1.0;
                }
                if dx != 0.0 || dy != 0.0 {
                    pan_dir = Some((dx, dy));
                }
            }
            if let Some((dx, dy)) = pan_dir {
                self.stop();
                let az = self.camera.heading + dx.atan2(dy).to_degrees();
                let dist = pan * (dx * dx + dy * dy).sqrt().min(1.0);
                let from = self.camera.target;
                let to = galileo_core::geodesy::direct(from, az, dist);
                self.camera.target = to;
                changed = true;
            }
            if k(Key::PageUp) || k(Key::Plus) || k(Key::Equals) {
                self.camera.range *= (-1.5 * dt).exp();
                changed = true;
            }
            if k(Key::PageDown) || k(Key::Minus) {
                self.camera.range *= (1.5 * dt).exp();
                changed = true;
            }
            let now = ui.input(|i| i.time);
            if ui.input(|i| i.key_pressed(Key::N)) {
                let mut to = self.camera;
                to.heading = 0.0;
                self.fly_to(to, now, 2.0);
            }
            if ui.input(|i| i.key_pressed(Key::U)) {
                let mut to = self.camera;
                to.tilt = 0.0;
                self.fly_to(to, now, 2.0);
            }
            if ui.input(|i| i.key_pressed(Key::R) && !i.modifiers.command) {
                let mut to = self.camera;
                to.tilt = 0.0;
                to.heading = 0.0;
                to.range = to.range.max(15_000_000.0);
                self.fly_to(to, now, 1.0);
            }
        }
        if changed {
            self.camera.clamp();
        }
        changed
    }
}
