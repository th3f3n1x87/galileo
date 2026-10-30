//! Core math for Geora Earth: WGS84 ellipsoid, geodesics, Web Mercator tiles,
//! the orbit camera and coordinate formatting. Everything here is `f64` and GPU-free.

pub mod camera;
pub mod coords;
pub mod ellipsoid;
pub mod geodesy;
pub mod tile;

pub use camera::{OrbitCamera, Ray};
pub use ellipsoid::{LatLon, Lla};
pub use tile::TileId;

pub use glam::{DMat3, DMat4, DQuat, DVec2, DVec3, DVec4};
