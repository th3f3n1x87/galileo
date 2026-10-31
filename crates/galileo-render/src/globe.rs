//! CPU-side globe state: quadtree LOD selection, imagery/terrain residency, mesh building
//! and terrain height queries. Produces a [`GlobeFrame`] consumed by the GPU renderer.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use galileo_core::camera::ViewState;
use galileo_core::ellipsoid::lla_to_ecef;
use galileo_core::{DVec3, LatLon, TileId};
use galileo_tiles::{Heightmap, ImageTile, TileData, TileKey, TileLoader, TileSource};

use crate::mesh::{TerrainSample, TileMesh, build_tile_mesh};

const MAX_IMAGERY_ZOOM: u8 = 22;
const RETRY_AFTER: Duration = Duration::from_secs(6);
/// Terrain is sampled from tiles this many levels above the rendered tile.
const TERRAIN_LEVEL_OFFSET: u8 = 3;
const MIN_TERRAIN_TILE_ZOOM: u8 = 5;

#[derive(Clone, Debug)]
pub struct GlobeConfig {
    pub imagery: Option<Arc<TileSource>>,
    pub overlays: Vec<Arc<TileSource>>,
    pub terrain: Option<Arc<TileSource>>,
    pub exaggeration: f32,
    /// Texel-per-pixel threshold; lower = sharper and more tiles.
    pub lod_threshold: f64,
    pub max_draws: usize,
    pub max_resident_images: usize,
    pub max_meshes: usize,
    pub max_heightmaps: usize,
    pub uploads_per_frame: usize,
    pub mesh_builds_per_frame: usize,
}

impl Default for GlobeConfig {
    fn default() -> Self {
        Self {
            imagery: None,
            overlays: Vec::new(),
            terrain: None,
            exaggeration: 1.0,
            lod_threshold: 1.1,
            max_draws: 900,
            max_resident_images: 900,
            max_meshes: 2500,
            max_heightmaps: 320,
            uploads_per_frame: 40,
            mesh_builds_per_frame: 96,
        }
    }
}

enum ImgState {
    Queued,
    Ready(Arc<ImageTile>),
    Resident,
    Missing,
    Failed(Instant),
}

struct ImgEntry {
    state: ImgState,
    last_used: u64,
    /// When the texture became resident on the GPU (drives the fade-in).
    resident_since: Option<Instant>,
}

/// Fade-in time of newly loaded imagery over its coarser ancestor.
const FADE_SECS: f32 = 0.35;

enum TerrainState {
    Queued,
    Ready(Arc<Heightmap>),
    Missing,
    Failed(Instant),
}

struct TerrainEntry {
    state: TerrainState,
    last_used: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MeshKey {
    pub tile: TileId,
    pub terrain: Option<TileKey>,
    pub exaggeration: u32,
}

struct MeshEntry {
    key: MeshKey,
    center: DVec3,
    last_used: u64,
}

/// One textured layer applied to a tile: texture key + sub-rectangle (ancestor fallback).
#[derive(Clone, Copy, Debug)]
pub struct TileTexture {
    pub key: TileKey,
    pub rect: [f32; 3],
    /// Below 1 while fading in over `under`.
    pub alpha: f32,
    /// Coarser resident texture shown beneath a fading one (`None`: the fallback color).
    pub under: Option<(TileKey, [f32; 3])>,
}

#[derive(Clone, Debug)]
pub struct TileDraw {
    pub tile: TileId,
    pub center: DVec3,
    pub base: Option<TileTexture>,
    /// One entry per configured overlay source.
    pub overlays: Vec<Option<TileTexture>>,
}

#[derive(Default)]
pub struct GlobeFrame {
    pub image_uploads: Vec<(TileKey, Arc<ImageTile>)>,
    pub image_evictions: Vec<TileKey>,
    pub mesh_uploads: Vec<(TileId, Arc<TileMesh>)>,
    pub mesh_evictions: Vec<TileId>,
    pub draws: Vec<TileDraw>,
    /// Some imagery is still fading in: keep repainting.
    pub fading: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct GlobeStats {
    pub draws: usize,
    pub resident_images: usize,
    pub meshes: usize,
    pub heightmaps: usize,
    pub queued: usize,
    pub inflight: usize,
    pub max_zoom: u8,
}

pub struct Globe {
    loader: TileLoader,
    pub config: GlobeConfig,
    images: HashMap<TileKey, ImgEntry>,
    terrain: HashMap<TileKey, TerrainEntry>,
    meshes: HashMap<TileId, MeshEntry>,
    frame: u64,
    /// Incremented whenever new terrain arrives (lets overlays re-clamp to the ground).
    pub terrain_epoch: u64,
    pub stats: GlobeStats,
}

impl Globe {
    pub fn new(loader: TileLoader, config: GlobeConfig) -> Self {
        Self {
            loader,
            config,
            images: HashMap::new(),
            terrain: HashMap::new(),
            meshes: HashMap::new(),
            frame: 0,
            terrain_epoch: 0,
            stats: GlobeStats::default(),
        }
    }

    pub fn loader(&self) -> &TileLoader {
        &self.loader
    }

    /// Forget all terrain-dependent meshes (e.g. after changing exaggeration or source).
    pub fn invalidate_meshes(&mut self) {
        self.meshes.clear();
        self.terrain_epoch += 1;
    }

    /// The GPU reported textures/meshes it did not have: request them again.
    pub fn report_missing(&mut self, textures: &[TileKey], meshes: &[TileId]) {
        for k in textures {
            self.images.remove(k);
        }
        for t in meshes {
            self.meshes.remove(t);
        }
    }

    fn terrain_hash(&self) -> Option<u64> {
        self.config
            .terrain
            .as_ref()
            .filter(|t| t.usable())
            .map(|t| t.content_hash())
    }

    /// Best available heightmap covering `p` (finest level first).
    fn best_heightmap(&self, p: LatLon) -> Option<(TileId, &Arc<Heightmap>)> {
        let src = self.config.terrain.as_ref()?;
        let hash = src.content_hash();
        let max = src.max_zoom;
        let mut t = TileId::from_latlon(p, max);
        loop {
            if let Some(TerrainEntry {
                state: TerrainState::Ready(h),
                ..
            }) = self.terrain.get(&TileKey {
                source: hash,
                tile: t,
            }) {
                return Some((t, h));
            }
            t = t.parent()?;
        }
    }

    /// Terrain height (meters, exaggerated) at a position, from the finest loaded data.
    pub fn height_at(&self, p: LatLon) -> f64 {
        if p.lat.abs() > galileo_core::tile::MAX_MERCATOR_LAT {
            return 0.0;
        }
        match self.best_heightmap(p) {
            Some((t, h)) => {
                let (u, v) = t.latlon_to_local(p);
                h.sample(u, v) as f64 * self.config.exaggeration as f64
            }
            None => 0.0,
        }
    }

    fn poll(&mut self) {
        let terrain_hash = self.terrain_hash();
        let results: Vec<_> = self.loader.poll().collect();
        for r in results {
            if Some(r.key.source) == terrain_hash {
                let e = self.terrain.entry(r.key).or_insert(TerrainEntry {
                    state: TerrainState::Queued,
                    last_used: self.frame,
                });
                e.state = match r.data {
                    TileData::Heights(h) => {
                        self.terrain_epoch += 1;
                        TerrainState::Ready(h)
                    }
                    TileData::Failed => TerrainState::Failed(Instant::now()),
                    _ => TerrainState::Missing,
                };
            } else if let Some(e) = self.images.get_mut(&r.key) {
                e.state = match r.data {
                    TileData::Image(i) => ImgState::Ready(i),
                    TileData::Failed => ImgState::Failed(Instant::now()),
                    _ => ImgState::Missing,
                };
            }
        }
    }

    /// Ensure an imagery tile is requested; returns true if it is resident on the GPU.
    fn want_image(&mut self, src: &Arc<TileSource>, hash: u64, t: TileId, priority: f64) -> bool {
        let key = TileKey {
            source: hash,
            tile: t,
        };
        let frame = self.frame;
        let e = self.images.entry(key).or_insert(ImgEntry {
            state: ImgState::Queued,
            last_used: frame,
            resident_since: None,
        });
        e.last_used = frame;
        match &e.state {
            ImgState::Resident => true,
            ImgState::Queued => {
                self.loader.request_key(key, src, priority);
                false
            }
            ImgState::Failed(at) if at.elapsed() > RETRY_AFTER => {
                e.state = ImgState::Queued;
                self.loader.request_key(key, src, priority);
                false
            }
            _ => false,
        }
    }

    fn is_resident(&self, key: &TileKey) -> bool {
        matches!(
            self.images.get(key),
            Some(ImgEntry {
                state: ImgState::Resident,
                ..
            })
        )
    }

    /// Finest resident texture for `t` from `src`, requesting `t` itself.
    fn texture_for(
        &mut self,
        src: &Arc<TileSource>,
        t: TileId,
        priority: f64,
        fade: bool,
    ) -> Option<TileTexture> {
        let hash = src.content_hash();
        let own = t.ancestor(src.max_zoom.min(MAX_IMAGERY_ZOOM));
        if own.z >= src.min_zoom {
            self.want_image(src, hash, own, priority);
        }
        let mut a = own;
        loop {
            let key = TileKey {
                source: hash,
                tile: a,
            };
            if self.is_resident(&key) {
                let mut alpha = 1.0;
                if let Some(e) = self.images.get_mut(&key) {
                    e.last_used = self.frame;
                    if fade && let Some(at) = e.resident_since {
                        alpha = (at.elapsed().as_secs_f32() / FADE_SECS).min(1.0);
                    }
                }
                let mut under = None;
                if alpha < 1.0 {
                    let mut p = a.parent();
                    while let Some(pa) = p {
                        let k = TileKey {
                            source: hash,
                            tile: pa,
                        };
                        if self.is_resident(&k) {
                            under = Some((k, t.rect_in_ancestor(pa)));
                            break;
                        }
                        p = pa.parent();
                    }
                }
                return Some(TileTexture {
                    key,
                    rect: t.rect_in_ancestor(a),
                    alpha,
                    under,
                });
            }
            a = a.parent()?;
        }
    }

    fn want_terrain(&mut self, src: &Arc<TileSource>, hash: u64, t: TileId, priority: f64) {
        let key = TileKey {
            source: hash,
            tile: t,
        };
        let frame = self.frame;
        let e = self.terrain.entry(key).or_insert(TerrainEntry {
            state: TerrainState::Queued,
            last_used: frame,
        });
        e.last_used = frame;
        match &e.state {
            TerrainState::Queued => self.loader.request_key(key, src, priority),
            TerrainState::Failed(at) if at.elapsed() > RETRY_AFTER => {
                e.state = TerrainState::Queued;
                self.loader.request_key(key, src, priority);
            }
            _ => {}
        }
    }

    /// Conservative height range of a tile for culling, from the finest heightmap covering it.
    /// (Mesh ranges are not used: coarse meshes may be stale/flat while their children are not.)
    fn height_range(&self, t: TileId) -> (f64, f64) {
        let Some(src) = self.config.terrain.as_ref().filter(|s| s.usable()) else {
            return (0.0, 0.0);
        };
        let hash = src.content_hash();
        let exag = self.config.exaggeration as f64;
        let mut a = Some(t.ancestor(src.max_zoom));
        while let Some(at) = a {
            if let Some(TerrainEntry {
                state: TerrainState::Ready(h),
                ..
            }) = self.terrain.get(&TileKey {
                source: hash,
                tile: at,
            }) {
                return (h.min as f64 * exag - 10.0, h.max as f64 * exag + 10.0);
            }
            a = at.parent();
        }
        (0.0, 9000.0 * exag)
    }

    fn bounding_sphere(&self, t: TileId) -> (DVec3, f64) {
        let (h0, h1) = self.height_range(t);
        let mut pts = [DVec3::ZERO; 18];
        let mut k = 0;
        for j in 0..3 {
            for i in 0..3 {
                let ll = t.local_to_latlon(i as f64 * 0.5, j as f64 * 0.5);
                pts[k] = lla_to_ecef(ll.lat, ll.lon, h0);
                pts[k + 1] = lla_to_ecef(ll.lat, ll.lon, h1);
                k += 2;
            }
        }
        let center = pts.iter().copied().sum::<DVec3>() / pts.len() as f64;
        let mut r = pts.iter().map(|p| p.distance(center)).fold(0.0, f64::max);
        if t.z <= 3 {
            r *= 1.25;
        }
        (center, r)
    }

    /// Quadtree LOD: refine the visible tile with the largest screen-space error first, so when
    /// the draw budget runs out (e.g. at ground level looking at the horizon) the tiles near the
    /// eye are the sharp ones.
    fn select(&self, view: &ViewState, max_z: u8) -> Vec<(TileId, f64)> {
        struct Cand {
            err: f64,
            tile: TileId,
            dist: f64,
        }
        impl PartialEq for Cand {
            fn eq(&self, o: &Self) -> bool {
                self.err == o.err
            }
        }
        impl Eq for Cand {}
        impl PartialOrd for Cand {
            fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
                Some(self.cmp(o))
            }
        }
        impl Ord for Cand {
            fn cmp(&self, o: &Self) -> std::cmp::Ordering {
                self.err.total_cmp(&o.err)
            }
        }
        let threshold = self.config.lod_threshold.max(0.25);
        let eval = |t: TileId| -> Option<Cand> {
            let (center, radius) = self.bounding_sphere(t);
            if !view.sphere_visible(center, radius) {
                return None;
            }
            let dist = (center.distance(view.eye) - radius).max(view.near);
            let texel = t.width_meters() / 256.0;
            let mut err = texel / view.meters_per_pixel(dist);
            if t.z < 2 {
                err = f64::MAX;
            }
            Some(Cand { err, tile: t, dist })
        };
        let mut heap: std::collections::BinaryHeap<Cand> = TileId::ROOT
            .children()
            .into_iter()
            .filter_map(eval)
            .collect();
        let mut out = Vec::new();
        while let Some(c) = heap.pop() {
            let refine = c.tile.z < max_z
                && c.err > threshold
                && out.len() + heap.len() + 4 <= self.config.max_draws;
            if refine {
                heap.extend(c.tile.children().into_iter().filter_map(eval));
            } else {
                out.push((c.tile, c.dist));
                if c.err <= threshold || c.tile.z >= max_z {
                    continue;
                }
                // Budget exhausted: everything left stays at its current level.
                out.extend(heap.drain().map(|c| (c.tile, c.dist)));
                break;
            }
        }
        out
    }

    fn ensure_mesh(
        &mut self,
        t: TileId,
        priority: f64,
        builds: &mut usize,
        uploads: &mut Vec<(TileId, Arc<TileMesh>)>,
    ) -> Option<DVec3> {
        let exag = self.config.exaggeration.to_bits();
        let mut wanted_terrain: Option<(TileKey, Arc<Heightmap>)> = None;
        if let (Some(src), Some(hash)) = (self.config.terrain.clone(), self.terrain_hash())
            && t.z >= MIN_TERRAIN_TILE_ZOOM
        {
            let tz = (t.z - TERRAIN_LEVEL_OFFSET).min(src.max_zoom);
            let tt = t.ancestor(tz);
            self.want_terrain(&src, hash, tt, priority - 0.5);
            let mut a = Some(tt);
            while let Some(at) = a {
                let key = TileKey {
                    source: hash,
                    tile: at,
                };
                if let Some(TerrainEntry {
                    state: TerrainState::Ready(h),
                    ..
                }) = self.terrain.get(&key)
                {
                    wanted_terrain = Some((key, h.clone()));
                    break;
                }
                a = at.parent();
            }
        }
        let key = MeshKey {
            tile: t,
            terrain: wanted_terrain.as_ref().map(|w| w.0),
            exaggeration: exag,
        };
        let frame = self.frame;
        if let Some(m) = self.meshes.get_mut(&t) {
            // Keep an outdated mesh when the rebuild budget for this frame is exhausted.
            if m.key == key || *builds == 0 {
                m.last_used = frame;
                return Some(m.center);
            }
        }
        // A tile without any mesh is always built: it is needed to draw at all.
        *builds = builds.saturating_sub(1);
        let sample = wanted_terrain.as_ref().map(|(k, h)| TerrainSample {
            tile: k.tile,
            heights: h.as_ref(),
        });
        let mesh = build_tile_mesh(t, sample, self.config.exaggeration);
        let center = mesh.center;
        self.meshes.insert(
            t,
            MeshEntry {
                key,
                center,
                last_used: frame,
            },
        );
        uploads.push((t, Arc::new(mesh)));
        Some(center)
    }

    pub fn update(&mut self, view: &ViewState) -> GlobeFrame {
        self.frame += 1;
        self.poll();
        let mut frame = GlobeFrame::default();

        // 1. Promote decoded images to GPU uploads (within budget).
        let mut ready: Vec<(TileKey, u64)> = self
            .images
            .iter()
            .filter(|(_, e)| matches!(e.state, ImgState::Ready(_)))
            .map(|(k, e)| (*k, e.last_used))
            .collect();
        ready.sort_by_key(|(k, used)| (std::cmp::Reverse(*used), k.tile.z));
        for (k, _) in ready.into_iter().take(self.config.uploads_per_frame) {
            let e = self.images.get_mut(&k).unwrap();
            if let ImgState::Ready(img) = std::mem::replace(&mut e.state, ImgState::Resident) {
                frame.image_uploads.push((k, img));
                // Coarse fallback levels appear at once; finer ones fade in.
                e.resident_since = (k.tile.z > 2).then(Instant::now);
            }
        }

        // 2. Keep the coarse levels always available as fallback.
        let base_sources: Vec<Arc<TileSource>> = self
            .config
            .imagery
            .iter()
            .filter(|&s| s.usable())
            .cloned()
            .collect();
        for src in &base_sources {
            let hash = src.content_hash();
            for z in 0..=2u8 {
                let n = TileId::count(z);
                for y in 0..n {
                    for x in 0..n {
                        self.want_image(src, hash, TileId::new(z, x, y), 1000.0 - z as f64);
                    }
                }
            }
        }

        // 3. LOD selection.
        let max_z = self
            .config
            .imagery
            .as_ref()
            .map(|s| s.max_zoom)
            .unwrap_or(19)
            .clamp(4, MAX_IMAGERY_ZOOM);
        let selected = self.select(view, max_z);
        let eye_h = galileo_core::ellipsoid::ecef_to_lla(view.eye).alt.max(1.0);
        let mut builds = self.config.mesh_builds_per_frame;
        let imagery = self.config.imagery.clone().filter(|s| s.usable());
        let overlays: Vec<Arc<TileSource>> = self
            .config
            .overlays
            .iter()
            .filter(|s| s.usable())
            .cloned()
            .collect();
        let mut max_zoom_drawn = 0;
        for (t, d) in selected {
            let priority = 100.0 - t.z as f64 * 2.0 - (d / eye_h).min(60.0);
            let Some(center) = self.ensure_mesh(t, priority, &mut builds, &mut frame.mesh_uploads)
            else {
                continue;
            };
            let base = imagery
                .as_ref()
                .and_then(|s| self.texture_for(s, t, priority, true));
            frame.fading |= base.is_some_and(|b| b.alpha < 1.0);
            let ov = overlays
                .iter()
                .map(|s| self.texture_for(s, t, priority - 1.0, false))
                .collect();
            max_zoom_drawn = max_zoom_drawn.max(t.z);
            frame.draws.push(TileDraw {
                tile: t,
                center,
                base,
                overlays: ov,
            });
        }

        // 4. Eviction (least recently used first, never what was used this frame).
        let now = self.frame;
        let resident: Vec<(TileKey, u64)> = self
            .images
            .iter()
            .filter(|(_, e)| matches!(e.state, ImgState::Resident))
            .map(|(k, e)| (*k, e.last_used))
            .collect();
        if resident.len() > self.config.max_resident_images {
            let mut r = resident;
            r.sort_by_key(|(_, used)| *used);
            let excess = r.len() - self.config.max_resident_images;
            for (k, used) in r.into_iter().take(excess) {
                if used + 2 < now && k.tile.z > 2 {
                    self.images.remove(&k);
                    frame.image_evictions.push(k);
                }
            }
        }
        // Forget stale non-resident entries so the map does not grow without bound.
        self.images.retain(|_, e| {
            matches!(e.state, ImgState::Resident | ImgState::Ready(_)) || e.last_used + 600 > now
        });
        if self.meshes.len() > self.config.max_meshes {
            let mut m: Vec<(TileId, u64)> =
                self.meshes.iter().map(|(k, e)| (*k, e.last_used)).collect();
            m.sort_by_key(|(_, used)| *used);
            let excess = m.len() - self.config.max_meshes;
            for (t, used) in m.into_iter().take(excess) {
                if used + 2 < now {
                    self.meshes.remove(&t);
                    frame.mesh_evictions.push(t);
                }
            }
        }
        let ready_terrain = self
            .terrain
            .values()
            .filter(|e| matches!(e.state, TerrainState::Ready(_)))
            .count();
        if ready_terrain > self.config.max_heightmaps {
            let mut v: Vec<(TileKey, u64)> = self
                .terrain
                .iter()
                .filter(|(_, e)| matches!(e.state, TerrainState::Ready(_)))
                .map(|(k, e)| (*k, e.last_used))
                .collect();
            v.sort_by_key(|(_, used)| *used);
            let excess = v.len() - self.config.max_heightmaps;
            for (k, used) in v.into_iter().take(excess) {
                if used + 2 < now && k.tile.z > 4 {
                    self.terrain.remove(&k);
                }
            }
        }
        self.terrain.retain(|_, e| {
            matches!(e.state, TerrainState::Ready(_) | TerrainState::Missing)
                || e.last_used + 600 > now
        });

        self.loader.end_frame();
        let (queued, inflight) = self.loader.pending();
        self.stats = GlobeStats {
            draws: frame.draws.len(),
            resident_images: self
                .images
                .values()
                .filter(|e| matches!(e.state, ImgState::Resident))
                .count(),
            meshes: self.meshes.len(),
            heightmaps: ready_terrain,
            queued,
            inflight,
            max_zoom: max_zoom_drawn,
        };
        frame
    }
}
