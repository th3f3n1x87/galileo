//! GPU side of the renderer, living in egui-wgpu's callback resources.
//!
//! The scene is rendered offscreen (4x MSAA, reversed-Z depth) during `prepare`, then blitted
//! into egui's render pass during `paint`.

use std::borrow::Cow;
use std::collections::HashMap;
use std::num::NonZeroU64;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use eframe::egui_wgpu::{self, CallbackResources, ScreenDescriptor};
use eframe::wgpu;
use eframe::wgpu::util::DeviceExt;
use galileo_core::camera::ViewState;
use galileo_core::{DVec3, TileId};
use galileo_tiles::{ImageTile, TileKey};
use parking_lot::Mutex;

use crate::globe::GlobeFrame;
use crate::mesh::{ColorVertex, GlobeVertex, LineVertex, OverlayMesh, tile_indices};

pub const MSAA: u32 = 4;

/// Depth-stencil format: 32-bit float depth (needed by reversed-Z at planetary scale) when the
/// device supports it with stencil, otherwise the always-available 24-bit variant.
fn depth_format(device: &wgpu::Device) -> wgpu::TextureFormat {
    if device
        .features()
        .contains(wgpu::Features::DEPTH32FLOAT_STENCIL8)
    {
        wgpu::TextureFormat::Depth32FloatStencil8
    } else {
        wgpu::TextureFormat::Depth24PlusStencil8
    }
}
const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const CAP_NORTH: u64 = u64::MAX - 1;
const CAP_SOUTH: u64 = u64::MAX - 2;

/// RGBA8 image without mips (ground overlays).
#[derive(Clone, Debug)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// A textured mesh draped on the globe (KML GroundOverlay).
#[derive(Clone, Debug)]
pub struct ImageOverlayMesh {
    pub origin: DVec3,
    pub vertices: Vec<GlobeVertex>,
    pub indices: Vec<u32>,
    pub image: Arc<RgbaImage>,
    pub tint: [f32; 4],
}

/// Everything the GPU needs for one frame. Built on the UI thread, consumed in `prepare`.
pub struct SceneInput {
    pub size_px: [u32; 2],
    pub pixels_per_point: f32,
    pub view: ViewState,
    pub globe: GlobeFrame,
    pub overlay_updates: Vec<(u64, Option<Arc<OverlayMesh>>)>,
    pub image_updates: Vec<(u64, Option<Arc<ImageOverlayMesh>>)>,
    /// Overlay batches to draw, in order.
    pub draw_overlays: Vec<u64>,
    pub draw_images: Vec<u64>,
    pub show_atmosphere: bool,
}

/// Resources the GPU found missing while drawing (e.g. a frame was skipped).
#[derive(Default)]
pub struct MissingReport {
    pub textures: Vec<TileKey>,
    pub meshes: Vec<TileId>,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct DrawUniform {
    mvp: [f32; 16],
    rect: [f32; 4],
    tint: [f32; 4],
    params: [f32; 4],
}

struct GpuTexture {
    bind_group: wgpu::BindGroup,
    _texture: wgpu::Texture,
}

struct GpuOverlay {
    origin: DVec3,
    tris: Option<(wgpu::Buffer, u32)>,
    lines: Option<(wgpu::Buffer, u32)>,
    volumes: Option<(wgpu::Buffer, Vec<[u32; 2]>)>,
}

struct GpuImageOverlay {
    origin: DVec3,
    vbuf: wgpu::Buffer,
    ibuf: wgpu::Buffer,
    count: u32,
    tex: GpuTexture,
    tint: [f32; 4],
}

struct Targets {
    size: [u32; 2],
    msaa: wgpu::TextureView,
    resolve: wgpu::TextureView,
    depth: wgpu::TextureView,
    blit_bind_group: wgpu::BindGroup,
}

pub struct GlobeRenderer {
    target_format: wgpu::TextureFormat,
    stride: u64,
    draw_bgl: wgpu::BindGroupLayout,
    tex_bgl: wgpu::BindGroupLayout,
    blit_bgl: wgpu::BindGroupLayout,
    globe_pipeline: wgpu::RenderPipeline,
    blend_pipeline: wgpu::RenderPipeline,
    poly_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    volume_stencil_pipeline: wgpu::RenderPipeline,
    volume_color_pipeline: wgpu::RenderPipeline,
    sky_pipeline: wgpu::RenderPipeline,
    depth_format: wgpu::TextureFormat,
    blit_pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    blit_sampler: wgpu::Sampler,
    uniform_buf: wgpu::Buffer,
    uniform_capacity: u64,
    draw_bind_group: wgpu::BindGroup,
    index_buf: wgpu::Buffer,
    index_count: u32,
    fallback: GpuTexture,
    textures: HashMap<TileKey, GpuTexture>,
    meshes: HashMap<TileId, (wgpu::Buffer, DVec3)>,
    overlays: HashMap<u64, GpuOverlay>,
    images: HashMap<u64, GpuImageOverlay>,
    targets: Option<Targets>,
    pending: Option<SceneInput>,
    pub missing: Arc<Mutex<MissingReport>>,
    pub gpu_textures: usize,
}

fn uniform_entry(binding: u32, dynamic: bool, size: u64) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: dynamic,
            min_binding_size: NonZeroU64::new(size),
        },
        count: None,
    }
}

fn texture_entries() -> [wgpu::BindGroupLayoutEntry; 2] {
    [
        wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 1,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        },
    ]
}

struct PipelineSpec<'a> {
    label: &'a str,
    module: &'a wgpu::ShaderModule,
    vs: &'a str,
    fs: &'a str,
    layout: &'a wgpu::PipelineLayout,
    buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
    depth_write: bool,
    depth_test: bool,
    blend: bool,
    format: wgpu::TextureFormat,
    samples: u32,
    depth: bool,
    depth_format: wgpu::TextureFormat,
}

fn pipeline(device: &wgpu::Device, s: PipelineSpec) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(s.label),
        layout: Some(s.layout),
        vertex: wgpu::VertexState {
            module: s.module,
            entry_point: Some(s.vs),
            compilation_options: Default::default(),
            buffers: s.buffers,
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: s.depth.then(|| wgpu::DepthStencilState {
            format: s.depth_format,
            depth_write_enabled: Some(s.depth_write),
            depth_compare: Some(if s.depth_test {
                wgpu::CompareFunction::GreaterEqual
            } else {
                wgpu::CompareFunction::Always
            }),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: s.samples,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        fragment: Some(wgpu::FragmentState {
            module: s.module,
            entry_point: Some(s.fs),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: s.format,
                blend: s.blend.then_some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Ground-clamped polygon volumes (z-fail stencil shadow volumes).
///
/// The stencil pass counts, per pixel, the volume faces behind the terrain (back +1, front -1):
/// a non-zero count means the visible terrain lies inside the volume. The color pass then draws
/// the back faces (always visible, even with the eye inside the volume) where the count is
/// non-zero and clears it, so every pixel is blended exactly once.
fn volume_pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    buffers: &[Option<wgpu::VertexBufferLayout>],
    format: wgpu::TextureFormat,
    depth_format: wgpu::TextureFormat,
    color: bool,
) -> wgpu::RenderPipeline {
    let face = |depth_fail_op| wgpu::StencilFaceState {
        compare: if color {
            wgpu::CompareFunction::NotEqual
        } else {
            wgpu::CompareFunction::Always
        },
        fail_op: wgpu::StencilOperation::Keep,
        depth_fail_op,
        pass_op: if color {
            wgpu::StencilOperation::Zero
        } else {
            wgpu::StencilOperation::Keep
        },
    };
    let (front, back) = if color {
        (
            face(wgpu::StencilOperation::Zero),
            face(wgpu::StencilOperation::Zero),
        )
    } else {
        (
            face(wgpu::StencilOperation::DecrementWrap),
            face(wgpu::StencilOperation::IncrementWrap),
        )
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(if color {
            "volume-color"
        } else {
            "volume-stencil"
        }),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_poly"),
            compilation_options: Default::default(),
            buffers,
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: color.then_some(wgpu::Face::Front),
            // Prisms may reach behind the eye: never clip them against the depth range.
            unclipped_depth: device
                .features()
                .contains(wgpu::Features::DEPTH_CLIP_CONTROL),
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: depth_format,
            depth_write_enabled: Some(false),
            depth_compare: Some(if color {
                wgpu::CompareFunction::Always
            } else {
                wgpu::CompareFunction::GreaterEqual
            }),
            stencil: wgpu::StencilState {
                front,
                back,
                read_mask: 0xff,
                write_mask: 0xff,
            },
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: MSAA,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: color.then_some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: if color {
                    wgpu::ColorWrites::ALL
                } else {
                    wgpu::ColorWrites::empty()
                },
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

impl GlobeRenderer {
    /// Create the renderer and store it in egui-wgpu's callback resources.
    pub fn install(rs: &egui_wgpu::RenderState) -> Arc<Mutex<MissingReport>> {
        let r = Self::new(&rs.device, &rs.queue, rs.target_format);
        let missing = r.missing.clone();
        rs.renderer.write().callback_resources.insert(r);
        missing
    }

    fn new(device: &wgpu::Device, queue: &wgpu::Queue, target_format: wgpu::TextureFormat) -> Self {
        let align = device.limits().min_uniform_buffer_offset_alignment as u64;
        let size = std::mem::size_of::<DrawUniform>() as u64;
        let stride = size.div_ceil(align) * align;
        let shader = |label: &str, src: &'static str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(src)),
            })
        };
        let globe_sh = shader("globe", include_str!("shaders/globe.wgsl"));
        let overlay_sh = shader("overlay", include_str!("shaders/overlay.wgsl"));
        let sky_sh = shader("sky", include_str!("shaders/sky.wgsl"));
        let blit_sh = shader("blit", include_str!("shaders/blit.wgsl"));

        let draw_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("draw"),
            entries: &[uniform_entry(0, true, size)],
        });
        let tex_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("texture"),
            entries: &texture_entries(),
        });
        let blit_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blit"),
            entries: &texture_entries(),
        });
        let layout = |bgls: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: bgls,
                immediate_size: 0,
            })
        };
        let textured_layout = layout(&[Some(&draw_bgl), Some(&tex_bgl)]);
        let plain_layout = layout(&[Some(&draw_bgl)]);
        let blit_layout = layout(&[Some(&blit_bgl)]);

        let globe_vb = [Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GlobeVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2],
        })];
        let color_vb = [Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<ColorVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Unorm8x4],
        })];
        let line_vb = [Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<LineVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Unorm8x4],
        })];
        let depth_format = depth_format(device);
        let spec = |label, module, vs, fs, layout, buffers, depth_write, blend| PipelineSpec {
            label,
            module,
            vs,
            fs,
            layout,
            buffers,
            depth_write,
            depth_test: true,
            blend,
            format: COLOR_FORMAT,
            samples: MSAA,
            depth: true,
            depth_format,
        };
        let globe_pipeline = pipeline(
            device,
            spec(
                "globe",
                &globe_sh,
                "vs",
                "fs",
                &textured_layout,
                &globe_vb,
                true,
                false,
            ),
        );
        let blend_pipeline = pipeline(
            device,
            spec(
                "globe-blend",
                &globe_sh,
                "vs",
                "fs",
                &textured_layout,
                &globe_vb,
                false,
                true,
            ),
        );
        let poly_pipeline = pipeline(
            device,
            spec(
                "poly",
                &overlay_sh,
                "vs_poly",
                "fs",
                &plain_layout,
                &color_vb,
                false,
                true,
            ),
        );
        let line_pipeline = pipeline(
            device,
            spec(
                "line",
                &overlay_sh,
                "vs_line",
                "fs",
                &plain_layout,
                &line_vb,
                false,
                true,
            ),
        );
        let volume_stencil_pipeline = volume_pipeline(
            device,
            &overlay_sh,
            &plain_layout,
            &color_vb,
            COLOR_FORMAT,
            depth_format,
            false,
        );
        let volume_color_pipeline = volume_pipeline(
            device,
            &overlay_sh,
            &plain_layout,
            &color_vb,
            COLOR_FORMAT,
            depth_format,
            true,
        );
        let sky_pipeline = pipeline(
            device,
            PipelineSpec {
                depth_test: false,
                ..spec("sky", &sky_sh, "vs", "fs", &plain_layout, &[], false, false)
            },
        );
        let blit_fs = if target_format.is_srgb() {
            "fs_srgb"
        } else {
            "fs"
        };
        let blit_pipeline = pipeline(
            device,
            PipelineSpec {
                label: "blit",
                module: &blit_sh,
                vs: "vs",
                fs: blit_fs,
                layout: &blit_layout,
                buffers: &[],
                depth_write: false,
                depth_test: false,
                blend: false,
                format: target_format,
                samples: 1,
                depth: false,
                depth_format,
            },
        );

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("tile"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 16,
            ..Default::default()
        });
        let blit_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("blit"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let uniform_capacity = 1024;
        let uniform_buf = Self::make_uniform_buf(device, stride, uniform_capacity);
        let draw_bind_group = Self::make_draw_bg(device, &draw_bgl, &uniform_buf, size);
        let indices = tile_indices();
        let index_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("tile-indices"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let fallback = Self::make_texture(
            device,
            queue,
            &tex_bgl,
            &sampler,
            1,
            1,
            &[vec![22, 40, 70, 255]],
        );
        let mut r = Self {
            target_format,
            stride,
            draw_bgl,
            tex_bgl,
            blit_bgl,
            globe_pipeline,
            blend_pipeline,
            poly_pipeline,
            line_pipeline,
            volume_stencil_pipeline,
            volume_color_pipeline,
            sky_pipeline,
            depth_format,
            blit_pipeline,
            sampler,
            blit_sampler,
            uniform_buf,
            uniform_capacity,
            draw_bind_group,
            index_buf,
            index_count: indices.len() as u32,
            fallback,
            textures: HashMap::new(),
            meshes: HashMap::new(),
            overlays: HashMap::new(),
            images: HashMap::new(),
            targets: None,
            pending: None,
            missing: Arc::new(Mutex::new(MissingReport::default())),
            gpu_textures: 0,
        };
        r.upload_overlay(device, CAP_NORTH, Some(&polar_cap(true)));
        r.upload_overlay(device, CAP_SOUTH, Some(&polar_cap(false)));
        r
    }

    fn make_uniform_buf(device: &wgpu::Device, stride: u64, capacity: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("draw-uniforms"),
            size: stride * capacity,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn make_draw_bg(
        device: &wgpu::Device,
        bgl: &wgpu::BindGroupLayout,
        buf: &wgpu::Buffer,
        size: u64,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("draw"),
            layout: bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: buf,
                    offset: 0,
                    size: NonZeroU64::new(size),
                }),
            }],
        })
    }

    fn make_texture(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bgl: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        width: u32,
        height: u32,
        mips: &[Vec<u8>],
    ) -> GpuTexture {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("tile"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: mips.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: COLOR_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (level, data) in mips.iter().enumerate() {
            let w = (width >> level).max(1);
            let h = (height >> level).max(1);
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: level as u32,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * w),
                    rows_per_image: Some(h),
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tile"),
            layout: bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        });
        GpuTexture {
            bind_group,
            _texture: texture,
        }
    }

    fn upload_image(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: TileKey,
        img: &ImageTile,
    ) {
        let t = Self::make_texture(
            device,
            queue,
            &self.tex_bgl,
            &self.sampler,
            img.size,
            img.size,
            &img.mips,
        );
        self.textures.insert(key, t);
    }

    fn upload_overlay(&mut self, device: &wgpu::Device, id: u64, mesh: Option<&OverlayMesh>) {
        let Some(m) = mesh else {
            self.overlays.remove(&id);
            return;
        };
        let buf = |label, bytes: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: bytes,
                usage: wgpu::BufferUsages::VERTEX,
            })
        };
        let tris = (!m.tris.is_empty()).then(|| {
            (
                buf("overlay-tris", bytemuck::cast_slice(&m.tris)),
                m.tris.len() as u32,
            )
        });
        let lines = (!m.lines.is_empty()).then(|| {
            (
                buf("overlay-lines", bytemuck::cast_slice(&m.lines)),
                m.lines.len() as u32,
            )
        });
        let volumes = (!m.volumes.is_empty()).then(|| {
            (
                buf("overlay-volumes", bytemuck::cast_slice(&m.volumes)),
                m.volume_ranges.clone(),
            )
        });
        self.overlays.insert(
            id,
            GpuOverlay {
                origin: m.origin,
                tris,
                lines,
                volumes,
            },
        );
    }

    fn upload_image_overlay(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        id: u64,
        mesh: Option<&ImageOverlayMesh>,
    ) {
        let Some(m) = mesh else {
            self.images.remove(&id);
            return;
        };
        if m.indices.is_empty() || m.image.width == 0 || m.image.height == 0 {
            self.images.remove(&id);
            return;
        }
        let vbuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ground-overlay-v"),
            contents: bytemuck::cast_slice(&m.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let ibuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ground-overlay-i"),
            contents: bytemuck::cast_slice(&m.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let tex = Self::make_texture(
            device,
            queue,
            &self.tex_bgl,
            &self.sampler,
            m.image.width,
            m.image.height,
            std::slice::from_ref(&m.image.data),
        );
        self.images.insert(
            id,
            GpuImageOverlay {
                origin: m.origin,
                vbuf,
                ibuf,
                count: m.indices.len() as u32,
                tex,
                tint: m.tint,
            },
        );
    }

    fn ensure_targets(&mut self, device: &wgpu::Device, size: [u32; 2]) {
        if self.targets.as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        let tex = |label, format, samples, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let msaa = tex(
            "scene-msaa",
            COLOR_FORMAT,
            MSAA,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let resolve = tex(
            "scene-resolve",
            COLOR_FORMAT,
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let depth = tex(
            "scene-depth",
            self.depth_format,
            MSAA,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let blit_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("blit"),
            layout: &self.blit_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&resolve),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.blit_sampler),
                },
            ],
        });
        self.targets = Some(Targets {
            size,
            msaa,
            resolve,
            depth,
            blit_bind_group,
        });
    }

    fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        input: SceneInput,
    ) {
        let size = [input.size_px[0].max(1), input.size_px[1].max(1)];
        self.ensure_targets(device, size);

        // Uploads and evictions.
        for k in &input.globe.image_evictions {
            self.textures.remove(k);
        }
        for (k, img) in &input.globe.image_uploads {
            self.upload_image(device, queue, *k, img);
        }
        for t in &input.globe.mesh_evictions {
            self.meshes.remove(t);
        }
        for (t, mesh) in &input.globe.mesh_uploads {
            let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("tile-mesh"),
                contents: bytemuck::cast_slice(&mesh.vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
            self.meshes.insert(*t, (buf, mesh.center));
        }
        for (id, m) in &input.overlay_updates {
            self.upload_overlay(device, *id, m.as_deref());
        }
        for (id, m) in &input.image_updates {
            self.upload_image_overlay(device, queue, *id, m.as_deref());
        }
        self.gpu_textures = self.textures.len();

        // Build per-draw uniforms.
        let view = &input.view;
        let vp = [size[0] as f32, size[1] as f32];
        let ppp = input.pixels_per_point;
        let mut uniforms: Vec<DrawUniform> = Vec::new();
        let mk = |origin: DVec3, rect: [f32; 3], tint: [f32; 4], bias: f32| DrawUniform {
            mvp: view.mvp_relative(origin).to_cols_array(),
            rect: [rect[0], rect[1], rect[2], 0.0],
            tint,
            params: [bias, ppp, vp[0], vp[1]],
        };
        // 0: sky
        let th = (view.fov_y * 0.5).tan();
        let f = view.forward.as_vec3();
        let r = (view.right * th * view.aspect).as_vec3();
        let u = (view.up * th).as_vec3();
        let c = (-view.eye).as_vec3();
        // Local ellipsoid radius under the eye (the mean radius would misplace the horizon).
        let ground_r = {
            let lla = galileo_core::ellipsoid::ecef_to_lla(view.eye);
            galileo_core::ellipsoid::lla_to_ecef(lla.lat, lla.lon, 0.0).length() as f32
        };
        uniforms.push(DrawUniform {
            mvp: [
                f.x, f.y, f.z, 0.0, r.x, r.y, r.z, 0.0, u.x, u.y, u.z, 0.0, c.x, c.y, c.z, ground_r,
            ],
            rect: [55_000.0, 0.0, 0.0, 0.0],
            tint: [1.0; 4],
            params: [0.0, ppp, vp[0], vp[1]],
        });

        enum Op<'a> {
            Tile {
                mesh: &'a wgpu::Buffer,
                tex: &'a wgpu::BindGroup,
                blend: bool,
            },
            Image(&'a GpuImageOverlay),
            Tris(&'a wgpu::Buffer, u32),
            Lines(&'a wgpu::Buffer, u32),
            Volume(&'a wgpu::Buffer, [u32; 2]),
        }
        let mut missing_tex = Vec::new();
        let mut missing_mesh = Vec::new();
        let mut ops: Vec<(Op, u32)> = Vec::new();
        let n_layers = input
            .globe
            .draws
            .first()
            .map(|d| d.overlays.len())
            .unwrap_or(0);
        for layer in 0..=n_layers {
            for d in &input.globe.draws {
                let Some((mesh, center)) = self.meshes.get(&d.tile) else {
                    if layer == 0 {
                        missing_mesh.push(d.tile);
                    }
                    continue;
                };
                let tex = if layer == 0 {
                    d.base
                } else {
                    d.overlays[layer - 1]
                };
                let (bg, rect) = match tex {
                    Some(t) => match self.textures.get(&t.key) {
                        Some(g) => (&g.bind_group, t.rect),
                        None => {
                            missing_tex.push(t.key);
                            if layer == 0 {
                                (&self.fallback.bind_group, [0.0, 0.0, 1.0])
                            } else {
                                continue;
                            }
                        }
                    },
                    None if layer == 0 => (&self.fallback.bind_group, [0.0, 0.0, 1.0]),
                    None => continue,
                };
                let bias = if layer == 0 { 0.0 } else { 2e-5 };
                // Fading-in base imagery: the coarser texture first, then the new one blended over it.
                if layer == 0
                    && let Some(t) = tex
                    && t.alpha < 1.0
                {
                    let (under_bg, under_rect) = t
                        .under
                        .and_then(|(k, r)| self.textures.get(&k).map(|g| (&g.bind_group, r)))
                        .unwrap_or((&self.fallback.bind_group, [0.0, 0.0, 1.0]));
                    ops.push((
                        Op::Tile {
                            mesh,
                            tex: under_bg,
                            blend: false,
                        },
                        uniforms.len() as u32,
                    ));
                    uniforms.push(mk(*center, under_rect, [1.0; 4], 0.0));
                    ops.push((
                        Op::Tile {
                            mesh,
                            tex: bg,
                            blend: true,
                        },
                        uniforms.len() as u32,
                    ));
                    uniforms.push(mk(*center, rect, [1.0, 1.0, 1.0, t.alpha], 0.0));
                    continue;
                }
                ops.push((
                    Op::Tile {
                        mesh,
                        tex: bg,
                        blend: layer > 0,
                    },
                    uniforms.len() as u32,
                ));
                uniforms.push(mk(*center, rect, [1.0; 4], bias));
            }
        }
        for id in [CAP_NORTH, CAP_SOUTH] {
            if let Some(o) = self.overlays.get(&id)
                && let Some((b, n)) = &o.tris
            {
                ops.push((Op::Tris(b, *n), uniforms.len() as u32));
                uniforms.push(mk(o.origin, [0.0, 0.0, 1.0], [1.0; 4], 0.0));
            }
        }
        for id in &input.draw_images {
            if let Some(g) = self.images.get(id) {
                ops.push((Op::Image(g), uniforms.len() as u32));
                uniforms.push(mk(g.origin, [0.0, 0.0, 1.0], g.tint, 2e-4));
            }
        }
        for id in &input.draw_overlays {
            if let Some(o) = self.overlays.get(id)
                && let Some((b, n)) = &o.tris
            {
                ops.push((Op::Tris(b, *n), uniforms.len() as u32));
                uniforms.push(mk(o.origin, [0.0, 0.0, 1.0], [1.0; 4], 5e-4));
            }
        }
        // Ground-clamped polygons, one stencil/color pair per group so overlapping fills blend.
        for id in &input.draw_overlays {
            if let Some(o) = self.overlays.get(id)
                && let Some((b, ranges)) = &o.volumes
            {
                let ui = uniforms.len() as u32;
                uniforms.push(mk(o.origin, [0.0, 0.0, 1.0], [1.0; 4], 0.0));
                for r in ranges {
                    ops.push((Op::Volume(b, *r), ui));
                }
            }
        }
        for id in &input.draw_overlays {
            if let Some(o) = self.overlays.get(id)
                && let Some((b, n)) = &o.lines
            {
                ops.push((Op::Lines(b, *n), uniforms.len() as u32));
                uniforms.push(mk(o.origin, [0.0, 0.0, 1.0], [1.0; 4], 1e-3));
            }
        }
        if !missing_tex.is_empty() || !missing_mesh.is_empty() {
            let mut m = self.missing.lock();
            m.textures.extend(missing_tex);
            m.meshes.extend(missing_mesh);
        }

        // Upload uniforms (grow the buffer when needed).
        let needed = uniforms.len() as u64;
        if needed > self.uniform_capacity {
            self.uniform_capacity = needed.next_power_of_two();
            self.uniform_buf = Self::make_uniform_buf(device, self.stride, self.uniform_capacity);
            self.draw_bind_group = Self::make_draw_bg(
                device,
                &self.draw_bgl,
                &self.uniform_buf,
                std::mem::size_of::<DrawUniform>() as u64,
            );
        }
        let stride = self.stride as usize;
        let mut bytes = vec![0u8; uniforms.len() * stride];
        for (i, u) in uniforms.iter().enumerate() {
            bytes[i * stride..i * stride + std::mem::size_of::<DrawUniform>()]
                .copy_from_slice(bytemuck::bytes_of(u));
        }
        queue.write_buffer(&self.uniform_buf, 0, &bytes);

        let targets = self.targets.as_ref().unwrap();
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &targets.msaa,
                depth_slice: None,
                resolve_target: Some(&targets.resolve),
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.0,
                        g: 0.0,
                        b: 0.012,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Discard,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &targets.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0),
                    store: wgpu::StoreOp::Discard,
                }),
            }),
            ..Default::default()
        });
        let off = |i: u32| (i as u64 * self.stride) as u32;
        if input.show_atmosphere {
            pass.set_pipeline(&self.sky_pipeline);
            pass.set_bind_group(0, &self.draw_bind_group, &[off(0)]);
            pass.draw(0..3, 0..1);
        }
        pass.set_index_buffer(self.index_buf.slice(..), wgpu::IndexFormat::Uint16);
        let mut current: Option<u8> = None;
        let mut set = |pass: &mut wgpu::RenderPass, id: u8, p: &wgpu::RenderPipeline| {
            if current != Some(id) {
                pass.set_pipeline(p);
                current = Some(id);
            }
        };
        for (op, ui) in &ops {
            match op {
                Op::Tile { mesh, tex, blend } => {
                    if *blend {
                        set(&mut pass, 1, &self.blend_pipeline);
                    } else {
                        set(&mut pass, 0, &self.globe_pipeline);
                    }
                    pass.set_bind_group(0, &self.draw_bind_group, &[off(*ui)]);
                    pass.set_bind_group(1, *tex, &[]);
                    pass.set_vertex_buffer(0, mesh.slice(..));
                    pass.draw_indexed(0..self.index_count, 0, 0..1);
                }
                Op::Image(g) => {
                    set(&mut pass, 1, &self.blend_pipeline);
                    pass.set_bind_group(0, &self.draw_bind_group, &[off(*ui)]);
                    pass.set_bind_group(1, &g.tex.bind_group, &[]);
                    pass.set_vertex_buffer(0, g.vbuf.slice(..));
                    pass.set_index_buffer(g.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..g.count, 0, 0..1);
                    pass.set_index_buffer(self.index_buf.slice(..), wgpu::IndexFormat::Uint16);
                }
                Op::Tris(b, n) => {
                    set(&mut pass, 2, &self.poly_pipeline);
                    pass.set_bind_group(0, &self.draw_bind_group, &[off(*ui)]);
                    pass.set_vertex_buffer(0, b.slice(..));
                    pass.draw(0..*n, 0..1);
                }
                Op::Lines(b, n) => {
                    set(&mut pass, 3, &self.line_pipeline);
                    pass.set_bind_group(0, &self.draw_bind_group, &[off(*ui)]);
                    pass.set_vertex_buffer(0, b.slice(..));
                    pass.draw(0..*n, 0..1);
                }
                Op::Volume(b, r) => {
                    pass.set_bind_group(0, &self.draw_bind_group, &[off(*ui)]);
                    pass.set_vertex_buffer(0, b.slice(..));
                    set(&mut pass, 4, &self.volume_stencil_pipeline);
                    pass.draw(r[0]..r[1], 0..1);
                    set(&mut pass, 5, &self.volume_color_pipeline);
                    pass.draw(r[0]..r[1], 0..1);
                }
            }
        }
    }
}

/// Fill the mercator gap around a pole (|lat| > 85.05°).
fn polar_cap(north: bool) -> OverlayMesh {
    use crate::mesh::OverlayBuilder;
    use galileo_core::ellipsoid::lla_to_ecef;
    let sign = if north { 1.0 } else { -1.0 };
    let color = if north {
        [74, 104, 138, 255]
    } else {
        [232, 238, 244, 255]
    };
    let lats = [
        galileo_core::tile::MAX_MERCATOR_LAT - 0.02,
        87.0,
        88.5,
        89.5,
        90.0,
    ];
    let mut pts = Vec::new();
    let steps = 120;
    for &lat in &lats {
        for i in 0..=steps {
            let lon = -180.0 + 360.0 * i as f64 / steps as f64;
            pts.push(lla_to_ecef(sign * lat, lon, -1.0));
        }
    }
    let mut idx = Vec::new();
    let row = steps + 1;
    for r in 0..lats.len() - 1 {
        for i in 0..steps {
            let a = (r * row + i) as u32;
            let b = a + 1;
            let c = a + row as u32;
            let d = c + 1;
            idx.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    let mut b = OverlayBuilder::new();
    b.add_triangles(&pts, &idx, color);
    b.finish().unwrap_or_default()
}

/// egui paint callback carrying one frame of scene input.
pub struct SceneCallback {
    input: Mutex<Option<SceneInput>>,
}

impl SceneCallback {
    pub fn new(input: SceneInput) -> Self {
        Self {
            input: Mutex::new(Some(input)),
        }
    }
}

impl egui_wgpu::CallbackTrait for SceneCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let (Some(r), Some(input)) = (
            resources.get_mut::<GlobeRenderer>(),
            self.input.lock().take(),
        ) {
            r.pending = None;
            r.render(device, queue, encoder, input);
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: eframe::egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        let Some(r) = resources.get::<GlobeRenderer>() else {
            return;
        };
        let Some(t) = &r.targets else { return };
        pass.set_pipeline(&r.blit_pipeline);
        pass.set_bind_group(0, &t.blit_bind_group, &[]);
        pass.draw(0..3, 0..1);
        let _ = r.target_format;
    }
}
