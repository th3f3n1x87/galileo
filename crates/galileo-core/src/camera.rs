//! Orbit camera around a target point on the globe, plus the derived per-frame view.
//!
//! Rendering uses a relative-to-eye scheme: the view matrix contains only rotation and all
//! world positions are expressed as `(position - eye)` computed in `f64` before casting to `f32`.

use glam::{DMat4, DQuat, DVec2, DVec3, DVec4, Mat4};
use serde::{Deserialize, Serialize};

use crate::LatLon;
use crate::ellipsoid::{self, WGS84_A, WGS84_B, enu_basis, lla_to_ecef};

pub const MIN_RANGE: f64 = 2.0;
pub const MAX_RANGE: f64 = 45_000_000.0;
pub const MAX_TILT: f64 = 88.0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct OrbitCamera {
    /// Point the camera looks at.
    pub target: LatLon,
    /// Ellipsoidal height of the target (usually terrain height).
    pub target_alt: f64,
    /// Distance from target to eye in meters.
    pub range: f64,
    /// Degrees clockwise from north.
    pub heading: f64,
    /// Degrees from straight down (0) towards the horizon (90).
    pub tilt: f64,
    /// Vertical field of view in degrees.
    pub fov_y: f64,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            target: LatLon::new(35.0, 12.0),
            target_alt: 0.0,
            range: 17_000_000.0,
            heading: 0.0,
            tilt: 0.0,
            fov_y: 45.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub origin: DVec3,
    pub dir: DVec3,
}

impl Ray {
    pub fn at(&self, t: f64) -> DVec3 {
        self.origin + self.dir * t
    }

    /// Intersection with the ellipsoid inflated by `h` meters.
    pub fn hit_ellipsoid(&self, h: f64) -> Option<DVec3> {
        ellipsoid::ray_ellipsoid(self.origin, self.dir, h).map(|t| self.at(t))
    }
}

impl OrbitCamera {
    pub fn target_ecef(&self) -> DVec3 {
        lla_to_ecef(self.target.lat, self.target.lon, self.target_alt)
    }

    /// Returns (eye, forward, up) in ECEF.
    pub fn frame(&self) -> (DVec3, DVec3, DVec3) {
        let (e, n, u) = enu_basis(self.target.lat, self.target.lon);
        let (sh, ch) = self.heading.to_radians().sin_cos();
        let (st, ct) = self.tilt.to_radians().sin_cos();
        let horiz = e * sh + n * ch;
        let offset = (u * ct - horiz * st) * self.range;
        let eye = self.target_ecef() + offset;
        let forward = -offset.normalize();
        let up = (horiz * ct + u * st).normalize();
        (eye, forward, up)
    }

    pub fn eye(&self) -> DVec3 {
        self.frame().0
    }

    pub fn eye_lla(&self) -> crate::Lla {
        ellipsoid::ecef_to_lla(self.eye())
    }

    pub fn clamp(&mut self) {
        self.range = self.range.clamp(MIN_RANGE, MAX_RANGE);
        self.tilt = self.tilt.clamp(0.0, MAX_TILT);
        self.heading = self.heading.rem_euclid(360.0);
        self.target.lat = self.target.lat.clamp(-89.999, 89.999);
        self.target.lon = (self.target.lon + 180.0).rem_euclid(360.0) - 180.0;
    }

    /// Rotate the camera rig rigidly around the earth center so that the world point
    /// `from` moves to where `to` currently is (used for "grab and drag" panning).
    pub fn rotate_globe(&mut self, from: DVec3, to: DVec3) {
        let a = from.normalize();
        let b = to.normalize();
        if a.dot(b) > 1.0 - 1e-15 {
            return;
        }
        let q = DQuat::from_rotation_arc(b, a);
        let (e, n, _) = enu_basis(self.target.lat, self.target.lon);
        let (sh, ch) = self.heading.to_radians().sin_cos();
        let horiz = q * (e * sh + n * ch);
        let t = q * lla_to_ecef(self.target.lat, self.target.lon, 0.0);
        let lla = ellipsoid::ecef_to_lla(t);
        self.target = LatLon::new(lla.lat, lla.lon);
        let (e2, n2, _) = enu_basis(lla.lat, lla.lon);
        let h = horiz.dot(e2).atan2(horiz.dot(n2)).to_degrees();
        if h.is_finite() {
            self.heading = h;
        }
        self.clamp();
    }

    /// Smooth "fly-to" interpolation between two cameras, `t` in [0,1].
    pub fn interpolate(a: &OrbitCamera, b: &OrbitCamera, t: f64) -> OrbitCamera {
        let s = t * t * (3.0 - 2.0 * t);
        let pa = lla_to_ecef(a.target.lat, a.target.lon, 0.0).normalize();
        let pb = lla_to_ecef(b.target.lat, b.target.lon, 0.0).normalize();
        let angle = pa.dot(pb).clamp(-1.0, 1.0).acos();
        let p = if angle < 1e-9 {
            pa
        } else {
            let q = DQuat::from_rotation_arc(pa, pb);
            let (axis, ang) = q.to_axis_angle();
            DQuat::from_axis_angle(axis, ang * s) * pa
        };
        let lla = ellipsoid::ecef_to_lla(p * WGS84_A);
        let ground = angle * WGS84_A;
        let base = (a.range.ln() + (b.range.ln() - a.range.ln()) * s).exp();
        let peak = (ground * 0.6).min(MAX_RANGE * 0.4);
        let bump = (peak - a.range.max(b.range)).max(0.0) * (std::f64::consts::PI * t).sin();
        let mut dh = b.heading - a.heading;
        if dh > 180.0 {
            dh -= 360.0;
        } else if dh < -180.0 {
            dh += 360.0;
        }
        let mut c = OrbitCamera {
            target: LatLon::new(lla.lat, lla.lon),
            target_alt: a.target_alt + (b.target_alt - a.target_alt) * s,
            range: base + bump,
            heading: a.heading + dh * s,
            tilt: a.tilt + (b.tilt - a.tilt) * s,
            fov_y: b.fov_y,
        };
        c.clamp();
        c
    }

    pub fn view(&self, width: f64, height: f64, height_above_ground: f64) -> ViewState {
        let (eye, forward, up) = self.frame();
        let right = forward.cross(up).normalize();
        let up = right.cross(forward).normalize();
        let aspect = (width / height.max(1.0)).max(1e-3);
        let near = (height_above_ground.abs() * 0.25).clamp(0.2, 50_000.0);
        let fov = self.fov_y.to_radians();
        let view_rot = look_to_rh(forward, up);
        let proj = perspective_infinite_reverse(fov, aspect, near);
        let view_proj = proj * view_rot;
        ViewState {
            eye,
            forward,
            up,
            right,
            width,
            height,
            aspect,
            fov_y: fov,
            near,
            view_rot,
            proj,
            view_proj,
            frustum: Frustum::from_matrix(&view_proj),
        }
    }
}

/// Right-handed view rotation with the eye at the origin.
fn look_to_rh(f: DVec3, up: DVec3) -> DMat4 {
    let s = f.cross(up).normalize();
    let u = s.cross(f);
    DMat4::from_cols(
        DVec4::new(s.x, u.x, -f.x, 0.0),
        DVec4::new(s.y, u.y, -f.y, 0.0),
        DVec4::new(s.z, u.z, -f.z, 0.0),
        DVec4::W,
    )
}

/// Right-handed, reversed-Z (near = 1, infinity = 0) perspective with a [0,1] depth range.
fn perspective_infinite_reverse(fov_y: f64, aspect: f64, near: f64) -> DMat4 {
    let f = 1.0 / (fov_y * 0.5).tan();
    DMat4::from_cols(
        DVec4::new(f / aspect, 0.0, 0.0, 0.0),
        DVec4::new(0.0, f, 0.0, 0.0),
        DVec4::new(0.0, 0.0, 0.0, -1.0),
        DVec4::new(0.0, 0.0, near, 0.0),
    )
}

/// Frustum planes in eye-relative space (normals point inward).
#[derive(Clone, Copy, Debug)]
pub struct Frustum {
    pub planes: [DVec4; 5],
}

impl Frustum {
    fn from_matrix(m: &DMat4) -> Self {
        let r0 = m.row(0);
        let r1 = m.row(1);
        let r2 = m.row(2);
        let r3 = m.row(3);
        let norm = |p: DVec4| p / p.truncate().length();
        // Reversed infinite projection: near plane is z <= w (r3 - r2); no far plane.
        Self {
            planes: [
                norm(r3 + r0),
                norm(r3 - r0),
                norm(r3 + r1),
                norm(r3 - r1),
                norm(r3 - r2),
            ],
        }
    }

    /// `center` is eye-relative.
    pub fn intersects_sphere(&self, center: DVec3, radius: f64) -> bool {
        self.planes
            .iter()
            .all(|p| p.truncate().dot(center) + p.w >= -radius)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ViewState {
    pub eye: DVec3,
    pub forward: DVec3,
    pub up: DVec3,
    pub right: DVec3,
    pub width: f64,
    pub height: f64,
    pub aspect: f64,
    pub fov_y: f64,
    pub near: f64,
    pub view_rot: DMat4,
    pub proj: DMat4,
    /// `proj * view_rot`, applied to eye-relative positions.
    pub view_proj: DMat4,
    pub frustum: Frustum,
}

impl ViewState {
    /// Ray through a pixel (origin top-left).
    pub fn ray(&self, px: f64, py: f64) -> Ray {
        let x = 2.0 * px / self.width - 1.0;
        let y = 1.0 - 2.0 * py / self.height;
        let th = (self.fov_y * 0.5).tan();
        let dir =
            (self.forward + self.right * (x * th * self.aspect) + self.up * (y * th)).normalize();
        Ray {
            origin: self.eye,
            dir,
        }
    }

    /// World position to pixel coordinates; `None` when behind the camera.
    pub fn project(&self, world: DVec3) -> Option<DVec2> {
        let rel = world - self.eye;
        let clip = self.view_proj * rel.extend(1.0);
        if clip.w <= 1e-9 {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        Some(DVec2::new(
            (ndc.x + 1.0) * 0.5 * self.width,
            (1.0 - ndc.y) * 0.5 * self.height,
        ))
    }

    /// `f32` matrix mapping positions relative to `origin` to clip space.
    pub fn mvp_relative(&self, origin: DVec3) -> Mat4 {
        let m = self.view_proj * DMat4::from_translation(origin - self.eye);
        m.as_mat4()
    }

    /// Meters per pixel at a given distance from the eye.
    pub fn meters_per_pixel(&self, distance: f64) -> f64 {
        2.0 * distance * (self.fov_y * 0.5).tan() / self.height
    }

    /// Conservative horizon culling for a bounding sphere (world space).
    pub fn below_horizon(&self, center: DVec3, radius: f64) -> bool {
        let r = WGS84_B - 500.0;
        let e2 = self.eye.length_squared();
        if e2 <= r * r {
            return false;
        }
        let horizon = (e2 - r * r).sqrt();
        let top = center.length() + radius;
        let beyond = if top > r {
            (top * top - r * r).sqrt()
        } else {
            0.0
        };
        let d = (center - self.eye).length() - radius;
        d > horizon + beyond
    }

    pub fn sphere_visible(&self, center: DVec3, radius: f64) -> bool {
        self.frustum.intersects_sphere(center - self.eye, radius)
            && !self.below_horizon(center, radius)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn straight_down_view() {
        let cam = OrbitCamera {
            target: LatLon::new(0.0, 0.0),
            range: 1000.0,
            ..Default::default()
        };
        let (eye, fwd, _) = cam.frame();
        assert!((eye.x - (WGS84_A + 1000.0)).abs() < 1e-6);
        assert!((fwd + DVec3::X).length() < 1e-9);
        let v = cam.view(800.0, 600.0, 1000.0);
        let center = v.ray(400.0, 300.0).hit_ellipsoid(0.0).unwrap();
        assert!((center - DVec3::new(WGS84_A, 0.0, 0.0)).length() < 1e-3);
        let px = v.project(center).unwrap();
        assert!((px - DVec2::new(400.0, 300.0)).length() < 1e-6);
    }

    #[test]
    fn grab_rotation_moves_target() {
        let mut cam = OrbitCamera {
            target: LatLon::new(10.0, 10.0),
            range: 100_000.0,
            ..Default::default()
        };
        let from = lla_to_ecef(10.0, 10.0, 0.0);
        let to = lla_to_ecef(10.0, 11.0, 0.0);
        cam.rotate_globe(from, to);
        // Point `from` should now be where `to` was in view => target moved west by ~1 degree
        assert!((cam.target.lon - 9.0).abs() < 0.01, "{}", cam.target.lon);
        assert!((cam.target.lat - 10.0).abs() < 0.01, "{}", cam.target.lat);
    }

    #[test]
    fn frustum_culls_behind() {
        let cam = OrbitCamera::default();
        let v = cam.view(800.0, 600.0, cam.range);
        assert!(v.frustum.intersects_sphere(v.forward * 100_000.0, 1.0));
        assert!(!v.frustum.intersects_sphere(-v.forward * 100_000.0, 1.0));
    }
}
