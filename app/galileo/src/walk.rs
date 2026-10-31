//! Ground-level exploration ("pegman"): a first-person camera that walks on the terrain.

use eframe::egui::{self, Color32, Key, PointerButton, Pos2, Stroke, Vec2};
use galileo_core::ellipsoid::{ecef_to_lla, enu_basis, lla_to_ecef};
use galileo_core::{LatLon, OrbitCamera, geodesy};

/// Default eye height above the ground (m).
pub const EYE_HEIGHT: f64 = 1.7;
const MIN_HEIGHT: f64 = 0.5;
const MAX_HEIGHT: f64 = 3000.0;
const INTRO_SECS: f64 = 1.8;

struct Intro {
    start: f64,
    from: LatLon,
    from_height: f64,
    from_pitch: f64,
}

struct Glide {
    start: f64,
    from: LatLon,
    to: LatLon,
    duration: f64,
}

pub struct Walk {
    pub pos: LatLon,
    /// Eye height above the terrain (m).
    pub height: f64,
    /// Degrees clockwise from north.
    pub heading: f64,
    /// Degrees above (+) or below (-) the horizon.
    pub pitch: f64,
    pub fov_y: f64,
    /// Smoothed terrain height under the eye (finer terrain may arrive while walking).
    ground: Option<f64>,
    intro: Option<Intro>,
    intro_progress: f64,
    glide: Option<Glide>,
}

fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Point at fraction `t` of the geodesic from `a` to `b`.
fn along(a: LatLon, b: LatLon, t: f64) -> LatLon {
    let (d, az, _) = geodesy::inverse(a, b);
    if !d.is_finite() || d < 1e-6 {
        return b;
    }
    geodesy::direct(a, az, d * t)
}

impl Walk {
    /// Start walking at `at`, descending from the current orbit camera.
    pub fn enter(from: &OrbitCamera, at: LatLon, now: f64, ground: f64) -> Self {
        let eye = from.eye_lla();
        Self {
            pos: at,
            height: EYE_HEIGHT,
            heading: from.heading,
            pitch: 0.0,
            fov_y: 60.0,
            ground: Some(ground),
            // Start exactly from the current eye so the descent has no jump.
            intro: Some(Intro {
                start: now,
                from: LatLon::new(eye.lat, eye.lon),
                from_height: (eye.alt - ground).max(EYE_HEIGHT),
                from_pitch: from.tilt - 90.0,
            }),
            intro_progress: 0.0,
            glide: None,
        }
    }

    /// Start walking at once (diagnostics).
    pub fn at(pos: LatLon, heading: f64) -> Self {
        Self {
            pos,
            height: EYE_HEIGHT,
            heading,
            pitch: 0.0,
            fov_y: 60.0,
            ground: None,
            intro: None,
            intro_progress: 1.0,
            glide: None,
        }
    }

    /// Equivalent orbit camera: target one meter in front of the eye, tilt beyond 90° when looking up.
    pub fn to_orbit(&self) -> OrbitCamera {
        let (pos, height, pitch) = self.animated_pose();
        let ground = self.ground.unwrap_or(0.0);
        let eye = lla_to_ecef(pos.lat, pos.lon, ground + height);
        let (e, n, u) = enu_basis(pos.lat, pos.lon);
        let (sh, ch) = self.heading.to_radians().sin_cos();
        let (sp, cp) = pitch.to_radians().sin_cos();
        let dir = (e * sh + n * ch) * cp + u * sp;
        let t = ecef_to_lla(eye + dir);
        OrbitCamera {
            target: LatLon::new(t.lat, t.lon),
            target_alt: t.alt,
            range: 1.0,
            heading: self.heading,
            tilt: 90.0 + pitch,
            fov_y: self.fov_y,
        }
    }

    fn intro_t(&self, now: f64) -> Option<f64> {
        self.intro
            .as_ref()
            .map(|i| ((now - i.start) / INTRO_SECS).clamp(0.0, 1.0))
    }

    /// Position, height and pitch including the descent animation.
    fn animated_pose(&self) -> (LatLon, f64, f64) {
        match (&self.intro, self.intro_progress) {
            (Some(i), t) => {
                let s = smoothstep(t);
                let h = (i.from_height.ln() + (self.height.ln() - i.from_height.ln()) * s).exp();
                (
                    along(i.from, self.pos, s),
                    h,
                    i.from_pitch + (self.pitch - i.from_pitch) * s,
                )
            }
            (None, _) => (self.pos, self.height, self.pitch),
        }
    }

    /// Advance animations and follow the terrain. Returns true while something moves.
    pub fn tick(&mut self, now: f64, dt: f64, height: &dyn Fn(LatLon) -> f64) -> bool {
        let mut moving = false;
        if let Some(t) = self.intro_t(now) {
            self.intro_progress = t;
            if t >= 1.0 {
                self.intro = None;
            }
            moving = true;
        }
        if let Some(g) = &self.glide {
            let t = ((now - g.start) / g.duration).clamp(0.0, 1.0);
            self.pos = along(g.from, g.to, smoothstep(t));
            if t >= 1.0 {
                self.glide = None;
            }
            moving = true;
        }
        let (pos, _, _) = self.animated_pose();
        let g = height(pos);
        let s = self.ground.get_or_insert(g);
        let k = (dt * 8.0).min(1.0);
        *s += (g - *s) * k;
        if (g - *s).abs() > 0.05 {
            moving = true;
        }
        moving
    }

    /// Walking speed (m/s) for the current height.
    fn speed(&self, mods: egui::Modifiers) -> f64 {
        let base = 6.0 + self.height * 0.8;
        if mods.shift {
            base * 6.0
        } else if mods.ctrl {
            base * 0.25
        } else {
            base
        }
    }

    /// Keyboard and mouse. Returns (changed, exit requested).
    pub fn input(&mut self, ui: &egui::Ui, response: &egui::Response) -> (bool, bool) {
        let mut changed = false;
        let mut exit = false;
        let (mods, dt) = ui.input(|i| (i.modifiers, i.stable_dt as f64));
        // Look around: drag grabs the scene, like Street View.
        if response.dragged_by(PointerButton::Primary)
            || response.dragged_by(PointerButton::Secondary)
        {
            let d = response.drag_delta();
            let k = 0.18 * self.fov_y / 60.0;
            self.heading = (self.heading - d.x as f64 * k).rem_euclid(360.0);
            self.pitch = (self.pitch + d.y as f64 * k).clamp(-85.0, 85.0);
            changed = true;
        }
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y + i.zoom_delta().ln() * 300.0) as f64;
            if scroll.abs() > 0.01 {
                self.fov_y = (self.fov_y * (-scroll * 0.0015).exp()).clamp(15.0, 100.0);
                changed = true;
            }
        }
        if !ui.ctx().egui_wants_keyboard_input() && self.intro.is_none() {
            let k = |a: Key, b: Key| ui.input(|i| i.key_down(a) || i.key_down(b));
            let mut fwd = 0.0;
            let mut side = 0.0;
            if k(Key::W, Key::ArrowUp) {
                fwd += 1.0;
            }
            if k(Key::S, Key::ArrowDown) {
                fwd -= 1.0;
            }
            if k(Key::D, Key::ArrowRight) {
                side += 1.0;
            }
            if k(Key::A, Key::ArrowLeft) {
                side -= 1.0;
            }
            if fwd != 0.0 || side != 0.0 {
                self.glide = None;
                let az = self.heading + f64::atan2(side, fwd).to_degrees();
                let dist = self.speed(mods) * dt * (fwd * fwd + side * side).sqrt().min(1.0);
                self.pos = geodesy::direct(self.pos, az, dist);
                changed = true;
            }
            if k(Key::E, Key::PageUp) {
                self.height = (self.height * (1.6 * dt).exp() + 2.0 * dt).min(MAX_HEIGHT);
                changed = true;
            }
            if k(Key::Q, Key::PageDown) {
                self.height = (self.height * (-1.6 * dt).exp()).max(MIN_HEIGHT);
                changed = true;
            }
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                exit = true;
            }
        }
        (changed, exit)
    }

    /// Glide to a picked ground point.
    pub fn glide_to(&mut self, to: LatLon, now: f64) {
        let d = geodesy::distance(self.pos, to);
        let (_, az, _) = geodesy::inverse(self.pos, to);
        if d.is_finite() && d > 0.5 {
            self.heading = az;
            self.glide = Some(Glide {
                start: now,
                from: self.pos,
                to,
                duration: (d / 40.0).sqrt().clamp(0.6, 4.0),
            });
        }
    }

    /// Orbit camera to return to when leaving: looking at the current spot from above.
    pub fn exit_camera(&self) -> OrbitCamera {
        OrbitCamera {
            target: self.pos,
            target_alt: self.ground.unwrap_or(0.0),
            range: (self.height * 60.0).clamp(300.0, 50_000.0),
            heading: self.heading,
            tilt: 60.0,
            fov_y: 45.0,
        }
    }
}

/// The pegman icon: a little figure standing on `feet`.
pub fn draw_pegman(painter: &egui::Painter, feet: Pos2, size: f32, color: Color32) {
    let s = size / 24.0;
    let outline = Stroke::new(1.2, Color32::from_black_alpha(200));
    let head = feet + Vec2::new(0.0, -20.0 * s);
    let body_top = feet + Vec2::new(0.0, -16.0 * s);
    let hip = feet + Vec2::new(0.0, -8.0 * s);
    let limb = Stroke::new(3.2 * s, color);
    let shadow = Stroke::new(4.6 * s, Color32::from_black_alpha(160));
    let lines = [
        [body_top, hip],
        [hip, feet + Vec2::new(-3.5 * s, 0.0)],
        [hip, feet + Vec2::new(3.5 * s, 0.0)],
        [
            body_top + Vec2::new(0.0, 1.5 * s),
            body_top + Vec2::new(-5.0 * s, 6.0 * s),
        ],
        [
            body_top + Vec2::new(0.0, 1.5 * s),
            body_top + Vec2::new(5.0 * s, 6.0 * s),
        ],
    ];
    for l in lines {
        painter.line_segment(l, shadow);
    }
    for l in lines {
        painter.line_segment(l, limb);
    }
    painter.circle(head, 3.6 * s, color, outline);
}
