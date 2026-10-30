//! Geodesic measurements on WGS84 (distance, bearing, area, interpolation).

use std::sync::OnceLock;

use geographiclib_rs::{DirectGeodesic, Geodesic, InverseGeodesic, PolygonArea, Winding};

use crate::LatLon;

fn wgs84() -> &'static Geodesic {
    static G: OnceLock<Geodesic> = OnceLock::new();
    G.get_or_init(Geodesic::wgs84)
}

/// Geodesic distance in meters.
pub fn distance(a: LatLon, b: LatLon) -> f64 {
    wgs84().inverse(a.lat, a.lon, b.lat, b.lon)
}

/// Returns (distance m, initial azimuth deg, final azimuth deg).
pub fn inverse(a: LatLon, b: LatLon) -> (f64, f64, f64) {
    let (s12, azi1, azi2, _a12): (f64, f64, f64, f64) = wgs84().inverse(a.lat, a.lon, b.lat, b.lon);
    (s12, azi1, azi2)
}

/// Point reached travelling `dist` meters from `a` along azimuth `azi` degrees.
pub fn direct(a: LatLon, azi: f64, dist: f64) -> LatLon {
    let (lat, lon): (f64, f64) = wgs84().direct(a.lat, a.lon, azi, dist);
    LatLon::new(lat, lon)
}

/// Total geodesic length of a polyline in meters.
pub fn path_length(points: &[LatLon]) -> f64 {
    points.windows(2).map(|w| distance(w[0], w[1])).sum()
}

/// Area (m², always positive) and perimeter (m) of a closed geodesic polygon.
/// The ring may or may not repeat the first vertex.
pub fn polygon_area(ring: &[LatLon]) -> (f64, f64) {
    let mut pts = ring;
    if pts.len() > 1 && pts.first() == pts.last() {
        pts = &pts[..pts.len() - 1];
    }
    if pts.len() < 3 {
        return (0.0, path_length(pts) * 2.0);
    }
    let mut pa = PolygonArea::new(wgs84(), Winding::CounterClockwise);
    for p in pts {
        pa.add_point(p.lat, p.lon);
    }
    let (perimeter, area, _) = pa.compute(true);
    (area.abs(), perimeter)
}

/// Densify a geodesic segment so that consecutive points are at most `max_step` meters apart.
/// The output includes `a` but not `b`.
pub fn densify_segment(a: LatLon, b: LatLon, max_step: f64, out: &mut Vec<LatLon>) {
    out.push(a);
    let (s12, azi1, _) = inverse(a, b);
    if !s12.is_finite() || s12 <= max_step {
        return;
    }
    let n = ((s12 / max_step).ceil() as usize).min(4096);
    let step = s12 / n as f64;
    for i in 1..n {
        out.push(direct(a, azi1, step * i as f64));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rome_milan() {
        let rome = LatLon::new(41.9028, 12.4964);
        let milan = LatLon::new(45.4642, 9.19);
        let d = distance(rome, milan) / 1000.0;
        assert!((d - 477.0).abs() < 3.0, "{d}");
    }

    #[test]
    fn equator_degree() {
        let d = distance(LatLon::new(0.0, 0.0), LatLon::new(0.0, 1.0));
        assert!((d - 111_319.49).abs() < 0.1, "{d}");
    }

    #[test]
    fn one_degree_square_area() {
        let ring = [
            LatLon::new(0.0, 0.0),
            LatLon::new(0.0, 1.0),
            LatLon::new(1.0, 1.0),
            LatLon::new(1.0, 0.0),
        ];
        let (area, perim) = polygon_area(&ring);
        // ~12,308 km² for a 1x1 degree cell at the equator
        assert!((area / 1e6 - 12_308.0).abs() < 10.0, "{}", area / 1e6);
        assert!(perim > 440_000.0 && perim < 445_000.0);
        let mut rev = ring.to_vec();
        rev.reverse();
        assert!((polygon_area(&rev).0 - area).abs() < 1.0);
    }

    #[test]
    fn densify() {
        let mut v = Vec::new();
        densify_segment(
            LatLon::new(0.0, 0.0),
            LatLon::new(0.0, 10.0),
            100_000.0,
            &mut v,
        );
        assert_eq!(v.len(), 12);
    }
}
