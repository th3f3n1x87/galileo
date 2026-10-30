//! Web Mercator (EPSG:3857) XYZ tile quadtree, as used by OSM, Esri and terrain RGB sources.
//!
//! Normalized mercator coordinates: `x` in [0,1) west to east, `y` in [0,1) north to south.

use crate::LatLon;

/// Latitude where the square mercator world ends.
pub const MAX_MERCATOR_LAT: f64 = 85.051_128_779_806_59;

pub fn lon_to_mx(lon: f64) -> f64 {
    (lon + 180.0) / 360.0
}

pub fn mx_to_lon(x: f64) -> f64 {
    x * 360.0 - 180.0
}

pub fn lat_to_my(lat: f64) -> f64 {
    let lat = lat.clamp(-MAX_MERCATOR_LAT, MAX_MERCATOR_LAT).to_radians();
    (1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / std::f64::consts::PI) / 2.0
}

pub fn my_to_lat(y: f64) -> f64 {
    let n = std::f64::consts::PI * (1.0 - 2.0 * y);
    n.sinh().atan().to_degrees()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TileId {
    pub z: u8,
    pub x: u32,
    pub y: u32,
}

/// Geographic bounds in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GeoBounds {
    pub west: f64,
    pub south: f64,
    pub east: f64,
    pub north: f64,
}

impl GeoBounds {
    pub fn center(&self) -> LatLon {
        LatLon::new(
            (self.south + self.north) * 0.5,
            (self.west + self.east) * 0.5,
        )
    }

    pub fn contains(&self, p: LatLon) -> bool {
        p.lat >= self.south && p.lat <= self.north && p.lon >= self.west && p.lon <= self.east
    }
}

impl TileId {
    pub const ROOT: TileId = TileId { z: 0, x: 0, y: 0 };

    pub const fn new(z: u8, x: u32, y: u32) -> Self {
        Self { z, x, y }
    }

    pub fn count(z: u8) -> u32 {
        1u32 << z
    }

    pub fn from_latlon(p: LatLon, z: u8) -> Self {
        let n = Self::count(z) as f64;
        let x = (lon_to_mx(p.lon) * n).floor().clamp(0.0, n - 1.0) as u32;
        let y = (lat_to_my(p.lat) * n).floor().clamp(0.0, n - 1.0) as u32;
        Self { z, x, y }
    }

    pub fn children(&self) -> [TileId; 4] {
        let (z, x, y) = (self.z + 1, self.x * 2, self.y * 2);
        [
            TileId::new(z, x, y),
            TileId::new(z, x + 1, y),
            TileId::new(z, x, y + 1),
            TileId::new(z, x + 1, y + 1),
        ]
    }

    pub fn parent(&self) -> Option<TileId> {
        (self.z > 0).then(|| TileId::new(self.z - 1, self.x / 2, self.y / 2))
    }

    /// Ancestor at level `z` (or self if `z >= self.z`).
    pub fn ancestor(&self, z: u8) -> TileId {
        if z >= self.z {
            return *self;
        }
        let d = self.z - z;
        TileId::new(z, self.x >> d, self.y >> d)
    }

    /// Mercator rectangle (x0, y0, size).
    pub fn mercator_rect(&self) -> (f64, f64, f64) {
        let s = 1.0 / Self::count(self.z) as f64;
        (self.x as f64 * s, self.y as f64 * s, s)
    }

    /// Lat/lon of a point given in tile-local normalized coordinates (u east, v south).
    pub fn local_to_latlon(&self, u: f64, v: f64) -> LatLon {
        let (x0, y0, s) = self.mercator_rect();
        LatLon::new(my_to_lat(y0 + v * s), mx_to_lon(x0 + u * s))
    }

    /// Tile-local normalized coordinates of a lat/lon.
    pub fn latlon_to_local(&self, p: LatLon) -> (f64, f64) {
        let (x0, y0, s) = self.mercator_rect();
        ((lon_to_mx(p.lon) - x0) / s, (lat_to_my(p.lat) - y0) / s)
    }

    pub fn bounds(&self) -> GeoBounds {
        let n = Self::count(self.z) as f64;
        GeoBounds {
            west: mx_to_lon(self.x as f64 / n),
            east: mx_to_lon((self.x + 1) as f64 / n),
            north: my_to_lat(self.y as f64 / n),
            south: my_to_lat((self.y + 1) as f64 / n),
        }
    }

    /// Sub-rectangle of this tile inside `ancestor`, as (offset_u, offset_v, scale)
    /// in the ancestor's normalized texture space.
    pub fn rect_in_ancestor(&self, ancestor: TileId) -> [f32; 3] {
        debug_assert!(ancestor.z <= self.z);
        let d = self.z - ancestor.z;
        let scale = 1.0 / (1u32 << d) as f64;
        let ox = (self.x - (ancestor.x << d)) as f64 * scale;
        let oy = (self.y - (ancestor.y << d)) as f64 * scale;
        [ox as f32, oy as f32, scale as f32]
    }

    pub fn is_ancestor_of(&self, other: &TileId) -> bool {
        self.z <= other.z && other.ancestor(self.z) == *self
    }

    /// Approximate width of the tile at its center latitude, in meters.
    pub fn width_meters(&self) -> f64 {
        let c = self.bounds().center();
        2.0 * std::f64::consts::PI * crate::ellipsoid::WGS84_A * c.lat.to_radians().cos()
            / Self::count(self.z) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mercator_roundtrip() {
        for lat in [-85.0, -45.0, 0.0, 12.3, 60.0, 85.0] {
            assert!((my_to_lat(lat_to_my(lat)) - lat).abs() < 1e-9);
        }
        assert!((lat_to_my(0.0) - 0.5).abs() < 1e-12);
    }

    #[test]
    fn tile_hierarchy() {
        let t = TileId::from_latlon(LatLon::new(41.9, 12.5), 10);
        assert_eq!((t.x, t.y), (547, 380));
        assert_eq!(t.children()[3].parent(), Some(t));
        assert!(t.bounds().contains(LatLon::new(41.9, 12.5)));
        assert!(TileId::ROOT.is_ancestor_of(&t));
        let a = t.ancestor(8);
        let r = t.rect_in_ancestor(a);
        assert_eq!(r[2], 0.25);
    }
}
