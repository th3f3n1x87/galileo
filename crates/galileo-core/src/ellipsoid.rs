//! WGS84 ellipsoid and geodetic <-> ECEF conversions.
//!
//! ECEF axes: +X through (lat 0, lon 0), +Y through (lat 0, lon 90E), +Z through the north pole.

use glam::DVec3;
use serde::{Deserialize, Serialize};

pub const WGS84_A: f64 = 6_378_137.0;
pub const WGS84_F: f64 = 1.0 / 298.257_223_563;
pub const WGS84_B: f64 = WGS84_A * (1.0 - WGS84_F);
pub const WGS84_E2: f64 = WGS84_F * (2.0 - WGS84_F);
/// Mean radius, used for rough screen-space estimates.
pub const MEAN_RADIUS: f64 = 6_371_008.8;

/// Geodetic position on the ellipsoid surface, in degrees.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LatLon {
    pub lat: f64,
    pub lon: f64,
}

impl LatLon {
    pub const fn new(lat: f64, lon: f64) -> Self {
        Self { lat, lon }
    }

    pub fn with_alt(self, alt: f64) -> Lla {
        Lla {
            lat: self.lat,
            lon: self.lon,
            alt,
        }
    }

    pub fn to_ecef(self, alt: f64) -> DVec3 {
        lla_to_ecef(self.lat, self.lon, alt)
    }
}

/// Geodetic position with ellipsoidal height in meters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Lla {
    pub lat: f64,
    pub lon: f64,
    pub alt: f64,
}

impl Lla {
    pub const fn new(lat: f64, lon: f64, alt: f64) -> Self {
        Self { lat, lon, alt }
    }

    pub fn latlon(self) -> LatLon {
        LatLon::new(self.lat, self.lon)
    }

    pub fn to_ecef(self) -> DVec3 {
        lla_to_ecef(self.lat, self.lon, self.alt)
    }
}

pub fn lla_to_ecef(lat_deg: f64, lon_deg: f64, h: f64) -> DVec3 {
    let (slat, clat) = lat_deg.to_radians().sin_cos();
    let (slon, clon) = lon_deg.to_radians().sin_cos();
    let n = WGS84_A / (1.0 - WGS84_E2 * slat * slat).sqrt();
    DVec3::new(
        (n + h) * clat * clon,
        (n + h) * clat * slon,
        (n * (1.0 - WGS84_E2) + h) * slat,
    )
}

/// ECEF to geodetic using Bowring's method refined with Newton steps.
pub fn ecef_to_lla(p: DVec3) -> Lla {
    let lon = p.y.atan2(p.x);
    let r = (p.x * p.x + p.y * p.y).sqrt();
    if r < 1e-9 {
        let lat = if p.z >= 0.0 { 90.0 } else { -90.0 };
        return Lla::new(lat, lon.to_degrees(), p.z.abs() - WGS84_B);
    }
    let ep2 = (WGS84_A * WGS84_A - WGS84_B * WGS84_B) / (WGS84_B * WGS84_B);
    let theta = (p.z * WGS84_A).atan2(r * WGS84_B);
    let (st, ct) = theta.sin_cos();
    let mut lat = (p.z + ep2 * WGS84_B * st * st * st).atan2(r - WGS84_E2 * WGS84_A * ct * ct * ct);
    for _ in 0..2 {
        let s = lat.sin();
        let n = WGS84_A / (1.0 - WGS84_E2 * s * s).sqrt();
        let h = r / lat.cos() - n;
        lat = (p.z / r / (1.0 - WGS84_E2 * n / (n + h))).atan();
    }
    let s = lat.sin();
    let n = WGS84_A / (1.0 - WGS84_E2 * s * s).sqrt();
    let h = if lat.cos().abs() > 1e-10 {
        r / lat.cos() - n
    } else {
        p.z.abs() - WGS84_B
    };
    Lla::new(lat.to_degrees(), lon.to_degrees(), h)
}

/// Outward geodetic surface normal.
pub fn surface_normal(lat_deg: f64, lon_deg: f64) -> DVec3 {
    let (slat, clat) = lat_deg.to_radians().sin_cos();
    let (slon, clon) = lon_deg.to_radians().sin_cos();
    DVec3::new(clat * clon, clat * slon, slat)
}

/// Local East-North-Up basis at a geodetic position.
pub fn enu_basis(lat_deg: f64, lon_deg: f64) -> (DVec3, DVec3, DVec3) {
    let (slat, clat) = lat_deg.to_radians().sin_cos();
    let (slon, clon) = lon_deg.to_radians().sin_cos();
    let east = DVec3::new(-slon, clon, 0.0);
    let north = DVec3::new(-slat * clon, -slat * slon, clat);
    let up = DVec3::new(clat * clon, clat * slon, slat);
    (east, north, up)
}

/// Intersect a ray with the ellipsoid inflated by `h` meters.
/// Returns the smallest non-negative distance along `dir` (which must be normalized).
pub fn ray_ellipsoid(origin: DVec3, dir: DVec3, h: f64) -> Option<f64> {
    let a = WGS84_A + h;
    let b = WGS84_B + h;
    let scale = DVec3::new(1.0 / a, 1.0 / a, 1.0 / b);
    let o = origin * scale;
    let d = dir * scale;
    let qa = d.dot(d);
    let qb = 2.0 * o.dot(d);
    let qc = o.dot(o) - 1.0;
    let disc = qb * qb - 4.0 * qa * qc;
    if disc < 0.0 {
        return None;
    }
    let sq = disc.sqrt();
    let t0 = (-qb - sq) / (2.0 * qa);
    let t1 = (-qb + sq) / (2.0 * qa);
    if t0 >= 0.0 {
        Some(t0)
    } else if t1 >= 0.0 {
        Some(t1)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ecef_roundtrip() {
        for &(lat, lon, h) in &[
            (0.0, 0.0, 0.0),
            (45.0, 9.19, 120.0),
            (-33.86, 151.2, 5000.0),
            (89.9, -10.0, 10.0),
            (-89.99, 179.9, 0.0),
            (27.98, 86.92, 8848.0),
        ] {
            let p = lla_to_ecef(lat, lon, h);
            let r = ecef_to_lla(p);
            assert!((r.lat - lat).abs() < 1e-9, "lat {lat} -> {}", r.lat);
            assert!((r.lon - lon).abs() < 1e-9, "lon {lon} -> {}", r.lon);
            assert!((r.alt - h).abs() < 1e-4, "h {h} -> {}", r.alt);
        }
    }

    #[test]
    fn known_ecef() {
        let p = lla_to_ecef(0.0, 0.0, 0.0);
        assert!((p.x - WGS84_A).abs() < 1e-6);
        let p = lla_to_ecef(90.0, 0.0, 0.0);
        assert!((p.z - WGS84_B).abs() < 1e-6);
    }

    #[test]
    fn ray_hits_globe() {
        let origin = DVec3::new(WGS84_A * 3.0, 0.0, 0.0);
        let t = ray_ellipsoid(origin, DVec3::NEG_X, 0.0).unwrap();
        assert!((t - WGS84_A * 2.0).abs() < 1e-6);
        assert!(ray_ellipsoid(origin, DVec3::X, 0.0).is_none());
    }
}
