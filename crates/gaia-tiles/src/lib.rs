//! Tile sources, prioritized asynchronous loading, disk caching and decoding.

pub mod cache;
pub mod decode;
pub mod loader;
pub mod source;

pub use cache::DiskCache;
pub use decode::{Heightmap, ImageTile};
pub use loader::{FetchError, Http, TileData, TileKey, TileLoader, TileResult};
pub use source::{LayerKind, TerrainEncoding, TileSource, builtin_sources};
