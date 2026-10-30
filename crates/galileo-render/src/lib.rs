//! wgpu renderer for the Galileo globe.
//!
//! - [`globe::Globe`] (CPU): LOD selection, tile residency, terrain meshes, height queries.
//! - [`gpu::GlobeRenderer`] (GPU): pipelines and resources, stored in egui-wgpu callback resources.
//! - [`mesh`]: tile meshes and vector overlay geometry builders.

pub mod globe;
pub mod gpu;
pub mod mesh;

pub use eframe::{egui_wgpu, wgpu};
pub use globe::{Globe, GlobeConfig, GlobeStats};
pub use gpu::{
    GlobeRenderer, ImageOverlayMesh, MissingReport, RgbaImage, SceneCallback, SceneInput,
};
pub use mesh::{GlobeVertex, OverlayBuilder, OverlayMesh, triangulate_polygon};
