//! Application state and the per-frame loop.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crossbeam_channel::{Receiver, Sender};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use galileo_core::camera::ViewState;
use galileo_core::coords::{format_altitude, format_latlon};
use galileo_core::ellipsoid::lla_to_ecef;
use galileo_core::{DVec3, LatLon, OrbitCamera};
use galileo_kml::{
    AltitudeMode, Common, Coord, Feature, Geometry, KmlFile, LineString, Placemark, Point, Polygon,
    View, ViewKind,
};
use galileo_render::{
    Globe, GlobeConfig, ImageOverlayMesh, MissingReport, OverlayBuilder, OverlayMesh,
    SceneCallback, SceneInput,
};
use galileo_services::{Geocoder, Place};
use galileo_tiles::{DiskCache, Http, LayerKind, TileLoader};
use parking_lot::Mutex;

use crate::icons;
use crate::nav::{Navigator, pick_ground};
use crate::overlays::{self, LayerGeometry, PickShape, PointMark};
use crate::places::{FeatureRef, MY_PLACES, Places};
use crate::profile::{Profile, ProfileView};
use crate::resources::{ResourceLoader, resolve_href};
use crate::settings::{Paths, Settings};
use crate::tools::Tool;

const HIGHLIGHT_ID: u64 = 1;
const TOOL_PREVIEW_ID: u64 = 2;
const GRID_ID: u64 = 3;
const FIRST_DYNAMIC_ID: u64 = 100;

#[derive(Default)]
pub struct LayerRender {
    pub batch_ids: Vec<u64>,
    pub ground_ids: Vec<(u64, FeatureRef)>,
    pub geom: LayerGeometry,
    pub built_epoch: u64,
    /// Resource generation used when ground overlays were built.
    pub ground_gen: u64,
}

pub struct PropsDialog {
    pub target: FeatureRef,
    pub original: Feature,
    pub is_new: bool,
    /// Drag vertices (or the placemark itself) on the globe.
    pub edit_vertices: bool,
    pub icon_picker: bool,
    /// Text of the "icon URL" field of the picker.
    pub icon_url: String,
}

pub struct Message {
    pub text: String,
    pub error: bool,
    pub until: f64,
}

pub struct GalileoApp {
    pub paths: Paths,
    pub settings: Settings,
    pub globe: Globe,
    pub missing: Arc<Mutex<MissingReport>>,
    pub nav: Navigator,
    pub places: Places,
    pub renders: HashMap<u64, LayerRender>,
    overlay_updates: Vec<(u64, Option<Arc<OverlayMesh>>)>,
    image_updates: Vec<(u64, Option<Arc<ImageOverlayMesh>>)>,
    next_gpu_id: u64,
    pub selection: Option<FeatureRef>,
    highlight_key: Option<(FeatureRef, u64)>,
    pub resources: ResourceLoader,
    icon_textures: HashMap<String, egui::TextureHandle>,
    pub geocoder: Arc<Geocoder>,
    pub search_text: String,
    pub search_results: Vec<Place>,
    pub search_rx: Option<Receiver<Result<Vec<Place>, String>>>,
    /// Elevation profile shown in the bottom panel.
    pub profile: Option<ProfileView>,
    pub profile_rx: Option<Receiver<Result<Profile, String>>>,
    pub tool: Tool,
    tool_preview_key: Option<(usize, Option<(i64, i64)>)>,
    pub props: Option<PropsDialog>,
    pub show_settings: bool,
    pub show_about: bool,
    pub show_shortcuts: bool,
    pub balloon: Option<FeatureRef>,
    pub confirm_delete: Option<FeatureRef>,
    pub message: Option<Message>,
    pub cursor: Option<(LatLon, f64)>,
    pub view: Option<ViewState>,
    screenshot_tx: Sender<Arc<egui::ColorImage>>,
    screenshot_rx: Receiver<Arc<egui::ColorImage>>,
    viewport_rect_px: Option<Rect>,
    pub fps: f32,
    last_frame_time: f64,
    my_places_save_at: Option<f64>,
    last_terrain_rebuild: f64,
    grid_key: Option<(u32, i64, i64)>,
    drag_vertex: Option<usize>,
    /// Offset from the pointer to the anchor of the dragged handle.
    drag_offset: Vec2,
    pub new_source: galileo_tiles::TileSource,
    pub cache_size_mb: Arc<Mutex<Option<u64>>>,
    pub pending_move: Option<(FeatureRef, FeatureRef)>,
    pending_open: Vec<PathBuf>,
    /// Diagnostics: (output path, seconds) from GALILEO_AUTOSHOT="path;seconds".
    autoshot: Option<(PathBuf, f64, bool)>,
    pub missing_total: (usize, usize),
}

fn globe_config(s: &Settings) -> GlobeConfig {
    let pick = |id: &str| s.source(id).cloned().map(Arc::new);
    GlobeConfig {
        imagery: pick(&s.imagery_id),
        overlays: s.overlay_ids.iter().filter_map(|id| pick(id)).collect(),
        terrain: s.terrain_id.as_deref().and_then(pick),
        exaggeration: s.terrain_exaggeration.clamp(0.1, 10.0),
        lod_threshold: s.lod_threshold,
        ..Default::default()
    }
}

impl GalileoApp {
    pub fn new(cc: &eframe::CreationContext<'_>, open: Vec<PathBuf>) -> Self {
        let paths = Paths::detect();
        let settings = Settings::load(&paths);
        let rs = cc
            .wgpu_render_state
            .as_ref()
            .expect("Galileo requires the wgpu renderer");
        let missing = galileo_render::GlobeRenderer::install(rs);

        let cache = DiskCache::new(Some(paths.tile_cache_dir()));
        {
            let c = cache.clone();
            let max = settings.cache_max_mb * 1024 * 1024;
            std::thread::spawn(move || c.prune(max));
        }
        let http = Arc::new(Http::new(cache));
        let threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(4, 12);
        let loader = TileLoader::new(http.clone(), threads);
        let globe = Globe::new(loader, globe_config(&settings));

        let my_places =
            KmlFile::open(&paths.my_places_file()).unwrap_or_else(|_| Places::empty_my_places());
        let mut places = Places::new(my_places);
        places.layers[0].path = Some(paths.my_places_file());

        let (screenshot_tx, screenshot_rx) = crossbeam_channel::unbounded();
        let geocoder = Arc::new(Geocoder::new(&settings.geocoder_url, &settings.language));
        let mut camera = settings.last_camera.unwrap_or_default();
        // Diagnostics: GALILEO_VIEW="lat,lon,range[,tilt,heading]"
        if let Ok(v) = std::env::var("GALILEO_VIEW") {
            let n: Vec<f64> = v.split(',').filter_map(|t| t.trim().parse().ok()).collect();
            if n.len() >= 3 {
                camera.target = LatLon::new(n[0], n[1]);
                camera.range = n[2];
                camera.tilt = n.get(3).copied().unwrap_or(0.0);
                camera.heading = n.get(4).copied().unwrap_or(0.0);
            }
        }
        let mut nav = Navigator::new(camera);
        // Diagnostics: GALILEO_WALK="lat,lon[,heading,pitch]" starts at ground level.
        if let Ok(v) = std::env::var("GALILEO_WALK") {
            let n: Vec<f64> = v.split(',').filter_map(|t| t.trim().parse().ok()).collect();
            if n.len() >= 2 {
                let mut w = crate::walk::Walk::at(
                    LatLon::new(n[0], n[1]),
                    n.get(2).copied().unwrap_or(0.0),
                );
                w.pitch = n.get(3).copied().unwrap_or(0.0);
                nav.walk = Some(w);
            }
        }
        let autoshot = std::env::var("GALILEO_AUTOSHOT").ok().and_then(|v| {
            let (p, t) = v.split_once(';')?;
            Some((PathBuf::from(p), t.parse().ok()?, false))
        });
        Self {
            resources: ResourceLoader::new(http, cc.egui_ctx.clone()),
            paths,
            globe,
            missing,
            nav,
            places,
            renders: HashMap::new(),
            overlay_updates: Vec::new(),
            image_updates: Vec::new(),
            next_gpu_id: FIRST_DYNAMIC_ID,
            selection: None,
            highlight_key: None,
            icon_textures: HashMap::new(),
            geocoder,
            search_text: String::new(),
            search_results: Vec::new(),
            search_rx: None,
            profile: None,
            profile_rx: None,
            tool: Tool::None,
            tool_preview_key: None,
            props: None,
            show_settings: false,
            show_about: false,
            show_shortcuts: false,
            balloon: None,
            confirm_delete: None,
            message: None,
            cursor: None,
            view: None,
            screenshot_tx,
            screenshot_rx,
            viewport_rect_px: None,
            fps: 0.0,
            last_frame_time: 0.0,
            my_places_save_at: None,
            last_terrain_rebuild: 0.0,
            grid_key: None,
            drag_vertex: None,
            drag_offset: Vec2::ZERO,
            new_source: galileo_tiles::TileSource {
                name: "La mia sorgente".into(),
                ..Default::default()
            },
            cache_size_mb: Arc::new(Mutex::new(None)),
            pending_move: None,
            pending_open: open,
            autoshot,
            missing_total: (0, 0),
            settings,
        }
    }

    pub fn now(ctx: &egui::Context) -> f64 {
        ctx.input(|i| i.time)
    }

    pub fn notify(&mut self, ctx: &egui::Context, text: impl Into<String>, error: bool) {
        let text = text.into();
        if error {
            tracing::warn!("{text}");
        }
        self.message = Some(Message {
            text,
            error,
            until: Self::now(ctx) + if error { 8.0 } else { 4.0 },
        });
    }

    pub fn apply_settings(&mut self) {
        let cfg = globe_config(&self.settings);
        let terrain_changed = cfg.terrain.as_ref().map(|t| t.content_hash())
            != self.globe.config.terrain.as_ref().map(|t| t.content_hash())
            || cfg.exaggeration != self.globe.config.exaggeration;
        self.globe.config = cfg;
        if terrain_changed {
            self.globe.invalidate_meshes();
        }
        self.settings.save(&self.paths);
    }

    fn alloc_id(&mut self) -> u64 {
        self.next_gpu_id += 1;
        self.next_gpu_id
    }

    // ---------------------------------------------------------------- files

    pub fn open_dialog(&mut self, ctx: &egui::Context) {
        if let Some(files) = rfd::FileDialog::new()
            .set_title("Apri KML / KMZ")
            .add_filter("Google Earth (*.kml, *.kmz)", &["kml", "kmz"])
            .add_filter("Tutti i file", &["*"])
            .pick_files()
        {
            for f in files {
                self.open_file(ctx, &f);
            }
        }
    }

    pub fn open_file(&mut self, ctx: &egui::Context, path: &Path) {
        match KmlFile::open(path) {
            Ok(file) => {
                let bbox = file.kml.root.bbox();
                let view = first_view(&file.kml.root);
                let name = file.kml.root.name().to_string();
                let id = self.places.add_layer(file, Some(path.to_path_buf()));
                if self.places.layer(id).is_some_and(|l| l.name().is_empty())
                    && let Some(l) = self.places.layer_mut(id)
                {
                    l.file.kml.root.common_mut().name = path
                        .file_name()
                        .map(|f| f.to_string_lossy().to_string())
                        .unwrap_or_default();
                }
                self.settings.add_recent(path.to_path_buf());
                self.settings.save(&self.paths);
                let now = Self::now(ctx);
                let diagnostics_view = std::env::var_os("GALILEO_VIEW").is_some();
                if diagnostics_view {
                } else if let Some(v) = view {
                    let cam = self.camera_from_view(&v);
                    self.nav.fly_to(cam, now, self.settings.fly_speed);
                } else if let Some(b) = bbox {
                    let cam = self.nav.camera_for_bbox(b, 800.0);
                    self.nav.fly_to(cam, now, self.settings.fly_speed);
                }
                // Diagnostics: GALILEO_PROFILE=1 opens the profile of the file's first line.
                if std::env::var_os("GALILEO_PROFILE").is_some() {
                    let mut first = None;
                    if let Some(l) = self.places.layer(id) {
                        l.file.kml.root.walk(&mut |p, f| {
                            if first.is_none()
                                && let Feature::Placemark(pm) = f
                                && matches!(
                                    pm.geometry,
                                    Some(Geometry::LineString(_) | Geometry::Track { .. })
                                )
                            {
                                first = Some(FeatureRef {
                                    layer: id,
                                    path: p.to_vec(),
                                });
                            }
                        });
                    }
                    if let Some(r) = first {
                        self.profile_of_feature(&r);
                    }
                }
                self.notify(
                    ctx,
                    format!(
                        "Aperto «{}»",
                        if name.is_empty() {
                            path.display().to_string()
                        } else {
                            name
                        }
                    ),
                    false,
                );
            }
            Err(e) => self.notify(
                ctx,
                format!("Impossibile aprire {}: {e}", path.display()),
                true,
            ),
        }
    }

    pub fn save_feature_as(&mut self, ctx: &egui::Context, r: &FeatureRef) {
        let Some(mut file) = self.places.export_file(r) else {
            return;
        };
        let name = self
            .places
            .get(r)
            .map(|f| f.name().to_string())
            .unwrap_or_default();
        let safe: String = name
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == ' ' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let Some(path) = rfd::FileDialog::new()
            .set_title("Salva luogo come")
            .set_file_name(format!(
                "{}.kmz",
                if safe.trim().is_empty() {
                    "luogo"
                } else {
                    safe.trim()
                }
            ))
            .add_filter("KMZ (*.kmz)", &["kmz"])
            .add_filter("KML (*.kml)", &["kml"])
            .save_file()
        else {
            return;
        };
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("kmz"))
        {
            icons::pack_local_icons(&mut file);
        }
        match file.save(&path) {
            Ok(()) => {
                if r.path.is_empty()
                    && let Some(l) = self.places.layer_mut(r.layer)
                    && l.temporary
                {
                    l.path = Some(path.clone());
                    l.modified = false;
                }
                self.notify(ctx, format!("Salvato in {}", path.display()), false);
            }
            Err(e) => self.notify(ctx, format!("Errore di salvataggio: {e}"), true),
        }
    }

    pub fn save_my_places(&mut self) {
        let l = self.places.my_places();
        let path = self.paths.my_places_file();
        let _ = std::fs::create_dir_all(&self.paths.data_dir);
        match l.file.save(&path) {
            Ok(()) => {
                if let Some(l) = self.places.layer_mut(MY_PLACES) {
                    l.modified = false;
                }
            }
            Err(e) => tracing::warn!("cannot save My Places: {e}"),
        }
    }

    pub fn close_layer(&mut self, id: u64) {
        if id == MY_PLACES {
            return;
        }
        self.places.layers.retain(|l| l.id != id);
        if let Some(r) = self.renders.remove(&id) {
            for b in r.batch_ids {
                self.overlay_updates.push((b, None));
            }
            for (g, _) in r.ground_ids {
                self.image_updates.push((g, None));
            }
        }
        self.resources.forget_layer(id);
        if self.selection.as_ref().is_some_and(|s| s.layer == id) {
            self.selection = None;
        }
        self.balloon = self.balloon.take().filter(|b| b.layer != id);
    }

    pub fn delete_feature(&mut self, r: &FeatureRef) {
        if r.path.is_empty() {
            self.close_layer(r.layer);
            return;
        }
        self.places.remove(r);
        self.selection = None;
        self.balloon = None;
        self.props = None;
    }

    // ---------------------------------------------------------------- camera helpers

    pub fn camera_from_view(&self, v: &View) -> OrbitCamera {
        let mut c = self.nav.camera;
        match v.kind {
            ViewKind::LookAt => {
                c.target = LatLon::new(v.lat, v.lon);
                c.range = v.range.max(10.0);
                c.heading = v.heading;
                c.tilt = v.tilt;
            }
            ViewKind::Camera => {
                // Convert a camera pose into the point it looks at on the ground.
                let eye = LatLon::new(v.lat, v.lon);
                let alt = v.alt.max(10.0);
                let tilt = v.tilt.clamp(0.0, 80.0);
                let ground_dist = alt * tilt.to_radians().tan();
                c.target = galileo_core::geodesy::direct(eye, v.heading, ground_dist);
                c.range = alt / tilt.to_radians().cos();
                c.heading = v.heading;
                c.tilt = tilt;
            }
        }
        c.clamp();
        c
    }

    pub fn fly_to_feature(&mut self, ctx: &egui::Context, r: &FeatureRef) {
        let Some(f) = self.places.get(r) else { return };
        let now = Self::now(ctx);
        let cam = if let Some(v) = &f.common().view {
            Some(self.camera_from_view(v))
        } else {
            f.bbox().map(|b| {
                let point = b[0] == b[2] && b[1] == b[3];
                let mut c = self
                    .nav
                    .camera_for_bbox(b, if point { 1200.0 } else { 300.0 });
                if point {
                    c.range = 1200.0;
                }
                c.heading = self.nav.camera.heading;
                c
            })
        };
        if let Some(c) = cam {
            self.nav.fly_to(c, now, self.settings.fly_speed);
        }
    }

    pub fn current_lookat(&self) -> View {
        let c = &self.nav.camera;
        View {
            kind: ViewKind::LookAt,
            lon: c.target.lon,
            lat: c.target.lat,
            alt: 0.0,
            heading: c.heading,
            tilt: c.tilt,
            range: c.range,
            roll: 0.0,
            altitude_mode: AltitudeMode::RelativeToGround,
        }
    }

    // ---------------------------------------------------------------- creation

    pub fn start_tool(&mut self, tool: Tool) {
        self.tool = tool;
        self.props = None;
    }

    pub fn create_feature(&mut self, ctx: &egui::Context, geometry: Geometry, name: &str) {
        let target = self
            .selection
            .clone()
            .filter(|s| {
                s.layer == MY_PLACES && matches!(self.places.get(s), Some(Feature::Container(_)))
            })
            .unwrap_or(FeatureRef::root(MY_PLACES));
        let mut common = Common::named(name);
        common.view = Some(self.current_lookat());
        let f = Feature::Placemark(Placemark {
            common,
            geometry: Some(geometry),
        });
        if let Some(r) = self.places.insert(&target, f.clone(), None) {
            self.selection = Some(r.clone());
            self.props = Some(PropsDialog {
                target: r,
                original: f,
                is_new: true,
                edit_vertices: false,
                icon_picker: false,
                icon_url: String::new(),
            });
            self.schedule_save(ctx);
        }
    }

    pub fn finish_tool(&mut self, ctx: &egui::Context) {
        let tool = std::mem::replace(&mut self.tool, Tool::None);
        let to_coords = |p: &[LatLon]| {
            p.iter()
                .map(|q| Coord::new(q.lon, q.lat, 0.0))
                .collect::<Vec<_>>()
        };
        match tool {
            Tool::Path(p) if p.len() >= 2 => {
                let g = Geometry::LineString(LineString {
                    coords: to_coords(&p),
                    tessellate: true,
                    ..Default::default()
                });
                self.create_feature(ctx, g, "Percorso senza nome");
            }
            Tool::Polygon(p) if p.len() >= 3 => {
                let mut ring = to_coords(&p);
                ring.push(ring[0]);
                let g = Geometry::Polygon(Polygon {
                    outer: ring,
                    ..Default::default()
                });
                self.create_feature(ctx, g, "Poligono senza nome");
            }
            Tool::Ruler { .. } => {}
            Tool::Path(_) | Tool::Polygon(_) => self.notify(ctx, "Servono più punti", true),
            _ => {}
        }
    }

    pub fn schedule_save(&mut self, ctx: &egui::Context) {
        self.my_places_save_at = Some(Self::now(ctx) + 2.0);
    }

    // ---------------------------------------------------------------- rendering of KML

    fn rebuild_layers(&mut self, now: f64) {
        let epoch = self.globe.terrain_epoch;
        // Re-clamping to newly loaded terrain is throttled to about once per second.
        let terrain_ok = now - self.last_terrain_rebuild > 1.0;
        let ids: Vec<u64> = self.places.layers.iter().map(|l| l.id).collect();
        let mut rebuilt_for_terrain = false;
        for id in ids {
            let dirty = self
                .places
                .layer(id)
                .map(|l| l.render_dirty)
                .unwrap_or(false);
            let stale = self
                .renders
                .get(&id)
                .map(|r| r.built_epoch != epoch)
                .unwrap_or(true);
            if !dirty && !(stale && terrain_ok) {
                continue;
            }
            rebuilt_for_terrain |= !dirty;
            let geom = {
                let layer = self.places.layer(id).unwrap();
                let h = |p: LatLon| self.globe.height_at(p);
                overlays::build_layer(layer, &h)
            };
            let old = self.renders.remove(&id).unwrap_or_default();
            for b in old.batch_ids {
                self.overlay_updates.push((b, None));
            }
            for (g, _) in old.ground_ids {
                self.image_updates.push((g, None));
            }
            let mut r = LayerRender {
                built_epoch: epoch,
                ground_gen: u64::MAX,
                ..Default::default()
            };
            for m in &geom.batches {
                let bid = self.alloc_id();
                self.overlay_updates.push((bid, Some(m.clone())));
                r.batch_ids.push(bid);
            }
            r.geom = geom;
            self.renders.insert(id, r);
            if let Some(l) = self.places.layer_mut(id) {
                l.render_dirty = false;
            }
            self.highlight_key = None;
        }
        if rebuilt_for_terrain {
            self.last_terrain_rebuild = now;
        }
        self.rebuild_ground_overlays();
    }

    fn rebuild_ground_overlays(&mut self) {
        let generation = self.resources.generation;
        let ids: Vec<u64> = self.renders.keys().copied().collect();
        for id in ids {
            let needs = self
                .renders
                .get(&id)
                .is_some_and(|r| r.ground_gen != generation && !r.geom.ground.is_empty());
            if !needs {
                continue;
            }
            let Some(layer) = self.places.layer(id) else {
                continue;
            };
            let mut new_ids = Vec::new();
            let mut meshes = Vec::new();
            for spec in &self.renders[&id].geom.ground {
                let href = spec.overlay.href.clone().unwrap_or_default();
                let key = format!("{id}:{href}");
                let base = layer.path.clone();
                let img = self
                    .resources
                    .get(&key, || resolve_href(&href, &layer.file, base.as_deref()));
                let Some(img) = img else { continue };
                let h = |p: LatLon| self.globe.height_at(p);
                if let Some((origin, vertices, indices)) =
                    overlays::ground_overlay_mesh(&spec.overlay, &h)
                {
                    let tint = spec.overlay.color.map(|c| {
                        [
                            c.r as f32 / 255.0,
                            c.g as f32 / 255.0,
                            c.b as f32 / 255.0,
                            c.a as f32 / 255.0,
                        ]
                    });
                    meshes.push((
                        spec.fref.clone(),
                        Arc::new(ImageOverlayMesh {
                            origin,
                            vertices,
                            indices,
                            image: img,
                            tint: tint.unwrap_or([1.0; 4]),
                        }),
                    ));
                }
            }
            for (fref, m) in meshes {
                let gid = self.alloc_id();
                self.image_updates.push((gid, Some(m)));
                new_ids.push((gid, fref));
            }
            let r = self.renders.get_mut(&id).unwrap();
            for (g, _) in std::mem::replace(&mut r.ground_ids, new_ids) {
                self.image_updates.push((g, None));
            }
            r.ground_gen = generation;
        }
    }

    fn update_highlight(&mut self) {
        let key = self
            .selection
            .clone()
            .map(|s| (s, self.globe.terrain_epoch));
        if key == self.highlight_key {
            return;
        }
        self.highlight_key = key;
        let mesh = self.selection.as_ref().and_then(|s| {
            let layer = self.places.layer(s.layer)?;
            let h = |p: LatLon| self.globe.height_at(p);
            overlays::build_highlight(layer, s, &h)
        });
        self.overlay_updates
            .push((HIGHLIGHT_ID, mesh.map(Arc::new)));
    }

    fn update_tool_preview(&mut self) {
        let cursor = self
            .cursor
            .map(|(c, _)| ((c.lat * 1e7) as i64, (c.lon * 1e7) as i64));
        let key = (self.tool.points().len(), cursor);
        if !self.tool.is_active() || self.tool.points().is_empty() {
            if self.tool_preview_key.is_some() {
                self.overlay_updates.push((TOOL_PREVIEW_ID, None));
                self.tool_preview_key = None;
            }
            return;
        }
        if self.tool_preview_key == Some(key) {
            return;
        }
        self.tool_preview_key = Some(key);
        let cursor = self.cursor.map(|(c, _)| c);
        let pts = self.tool.outline(cursor);
        let h = |p: LatLon| self.globe.height_at(p);
        let line_of = |pts: &[LatLon]| {
            let coords: Vec<Coord> = pts.iter().map(|p| Coord::new(p.lon, p.lat, 0.0)).collect();
            overlays::line_points(&coords, AltitudeMode::ClampToGround, &h)
        };
        let mut b = OverlayBuilder::new();
        let color = if matches!(self.tool, Tool::Ruler { .. }) {
            [255, 200, 0, 255]
        } else {
            [0, 200, 255, 255]
        };
        b.add_line(&line_of(&pts), color, 2.5);
        let filled = self.tool.closed() || self.tool.is_circle();
        if self.tool.is_circle()
            && let (Some(&c), Some(e)) = (
                self.tool.points().first(),
                self.tool.points().get(1).copied().or(cursor),
            )
        {
            b.add_line(&line_of(&[c, e]), color, 1.5);
        }
        if filled && pts.len() >= 4 {
            let (verts, idx) = galileo_render::triangulate_polygon(&pts, &[], 0.5);
            let (lo, hi) = verts.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
                (lo.min(h(*p)), hi.max(h(*p)))
            });
            b.add_ground_volume(
                &verts,
                &idx,
                lo - 3000.0,
                hi + 3000.0,
                [color[0], color[1], color[2], 60],
            );
        }
        self.overlay_updates
            .push((TOOL_PREVIEW_ID, b.finish().map(Arc::new)));
    }

    fn update_grid(&mut self) {
        if !self.settings.show_grid {
            if self.grid_key.take().is_some() {
                self.overlay_updates.push((GRID_ID, None));
            }
            return;
        }
        let r = self.nav.camera.range;
        let step: f64 = if r > 6e6 {
            15.0
        } else if r > 1.5e6 {
            5.0
        } else if r > 3e5 {
            1.0
        } else if r > 6e4 {
            0.25
        } else {
            0.05
        };
        let local = step < 1.0;
        let t = self.nav.camera.target;
        let cell = |v: f64| {
            if local {
                (v / (step * 10.0)).floor() as i64
            } else {
                0
            }
        };
        let key = ((step * 1000.0) as u32, cell(t.lat), cell(t.lon));
        if self.grid_key == Some(key) {
            return;
        }
        self.grid_key = Some(key);
        let (lat0, lat1, lon0, lon1) = if local {
            let s = step * 20.0;
            (
                (t.lat - s).max(-89.9),
                (t.lat + s).min(89.9),
                t.lon - s,
                t.lon + s,
            )
        } else {
            (-80.0, 80.0, -180.0, 180.0)
        };
        let mut b = OverlayBuilder::new();
        let color = [255, 255, 255, 110];
        let snap = |v: f64| (v / step).floor() * step;
        let mut lon = snap(lon0);
        while lon <= lon1 + 1e-9 {
            let pts: Vec<DVec3> = (0..=100)
                .map(|i| lla_to_ecef(lat0 + (lat1 - lat0) * i as f64 / 100.0, lon, 0.0))
                .collect();
            b.add_line(
                &pts,
                if lon.abs() < 1e-9 {
                    [255, 210, 0, 200]
                } else {
                    color
                },
                1.0,
            );
            lon += step;
        }
        let mut lat = snap(lat0);
        while lat <= lat1 + 1e-9 {
            let pts: Vec<DVec3> = (0..=180)
                .map(|i| lla_to_ecef(lat, lon0 + (lon1 - lon0) * i as f64 / 180.0, 0.0))
                .collect();
            b.add_line(
                &pts,
                if lat.abs() < 1e-9 {
                    [255, 210, 0, 200]
                } else {
                    color
                },
                1.0,
            );
            lat += step;
        }
        self.overlay_updates
            .push((GRID_ID, b.finish().map(Arc::new)));
    }

    // ---------------------------------------------------------------- viewport

    pub fn viewport(&mut self, ui: &mut egui::Ui) {
        let rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let w = (rect.width() * ppp).round().max(1.0) as f64;
        let h = (rect.height() * ppp).round().max(1.0) as f64;
        self.viewport_rect_px = Some(Rect::from_min_size(
            (rect.min.to_vec2() * ppp).to_pos2(),
            Vec2::new(w as f32, h as f32),
        ));
        let now = Self::now(&ctx);

        let make_view = |cam: &OrbitCamera, globe: &Globe| {
            let eye = cam.eye_lla();
            let ground = globe.height_at(LatLon::new(eye.lat, eye.lon));
            cam.view(w, h, (eye.alt - ground).max(1.0))
        };
        let view0 = make_view(&self.nav.camera, &self.globe);
        let tool_active = self.tool.is_active();

        // Navigation (vertex dragging takes precedence).
        let dragging_vertex = self.handle_vertex_drag(&response, rect, &view0, ppp);
        let mut animating = false;
        if !dragging_vertex {
            let h = |p: LatLon| self.globe.height_at(p);
            if tool_active && response.double_clicked() {
                // Double click finishes a drawing instead of zooming.
            } else {
                animating |= self.nav.handle_input(
                    ui,
                    &response,
                    rect,
                    &view0,
                    ppp,
                    self.settings.mouse_zoom_speed,
                    &h,
                );
            }
        }
        {
            let h = |p: LatLon| self.globe.height_at(p);
            animating |= self.nav.tick(now, &h);
        }
        let view = make_view(&self.nav.camera, &self.globe);

        // Cursor position on the ground.
        self.cursor = response.hover_pos().and_then(|p| {
            let x = ((p.x - rect.min.x) * ppp) as f64;
            let y = ((p.y - rect.min.y) * ppp) as f64;
            let h = |q: LatLon| self.globe.height_at(q);
            pick_ground(&view, x, y, &h).map(|(_, ll, hh)| (ll, hh))
        });

        // Clicks: tools, picking.
        if response.clicked() && !dragging_vertex {
            self.handle_click(&ctx, &response, rect, &view, ppp);
        }
        if tool_active && response.double_clicked() && !matches!(self.tool, Tool::Ruler { .. }) {
            self.finish_tool(&ctx);
        }
        self.context_menu(&response, &ctx);

        // Update geometry and the globe.
        self.rebuild_layers(now);
        self.update_highlight();
        self.update_tool_preview();
        self.update_grid();
        {
            let m = std::mem::take(&mut *self.missing.lock());
            if !m.textures.is_empty() || !m.meshes.is_empty() {
                self.missing_total.0 += m.textures.len();
                self.missing_total.1 += m.meshes.len();
                self.globe.report_missing(&m.textures, &m.meshes);
            }
        }
        let frame = self.globe.update(&view);
        animating |= frame.fading;

        let mut draw_overlays: Vec<u64> = vec![GRID_ID];
        let mut draw_images = Vec::new();
        for l in &self.places.layers {
            if !l.root().common().visibility {
                continue;
            }
            if let Some(r) = self.renders.get(&l.id) {
                draw_overlays.extend(&r.batch_ids);
                draw_images.extend(r.ground_ids.iter().map(|(g, _)| *g));
            }
        }
        draw_overlays.push(HIGHLIGHT_ID);
        draw_overlays.push(TOOL_PREVIEW_ID);

        let input = SceneInput {
            size_px: [w as u32, h as u32],
            pixels_per_point: ppp,
            view,
            globe: frame,
            overlay_updates: std::mem::take(&mut self.overlay_updates),
            image_updates: std::mem::take(&mut self.image_updates),
            draw_overlays,
            draw_images,
            show_atmosphere: self.settings.show_atmosphere,
        };
        ui.painter()
            .add(galileo_render::egui_wgpu::Callback::new_paint_callback(
                rect,
                SceneCallback::new(input),
            ));

        // 2D overlays: icons, labels, vertex handles, compass.
        let painter = ui.painter_at(rect);
        self.paint_points(&ctx, &painter, rect, &view, ppp);
        self.paint_tool(&painter, rect, &view, ppp);
        self.paint_vertex_handles(&painter, rect, &view, ppp);
        self.paint_profile_marker(&painter, rect, &view, ppp);
        self.compass(ui, rect);
        self.pegman(ui, rect, &view, ppp);
        self.walk_hud(ui, rect);
        if self.settings.show_debug {
            self.debug_overlay(&painter, rect);
        }
        self.view = Some(view);

        let (queued, inflight) = self.globe.loader().pending();
        if animating || queued + inflight > 0 || self.nav.is_flying() {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    fn to_screen(view: &ViewState, rect: Rect, ppp: f32, world: DVec3) -> Option<Pos2> {
        let p = view.project(world)?;
        Some(Pos2::new(
            rect.min.x + p.x as f32 / ppp,
            rect.min.y + p.y as f32 / ppp,
        ))
    }

    /// True when `world` is hidden behind the globe.
    fn occluded(view: &ViewState, world: DVec3) -> bool {
        let d = world - view.eye;
        let dist = d.length();
        let dir = d / dist;
        match galileo_core::ellipsoid::ray_ellipsoid(view.eye, dir, -50.0) {
            Some(t) => t < dist - 50.0,
            None => false,
        }
    }

    fn handle_click(
        &mut self,
        ctx: &egui::Context,
        response: &egui::Response,
        rect: Rect,
        view: &ViewState,
        ppp: f32,
    ) {
        let Some(pos) = response.interact_pointer_pos() else {
            return;
        };
        let ground = self.cursor.map(|c| c.0).or_else(|| {
            let h = |q: LatLon| self.globe.height_at(q);
            pick_ground(
                view,
                ((pos.x - rect.min.x) * ppp) as f64,
                ((pos.y - rect.min.y) * ppp) as f64,
                &h,
            )
            .map(|r| r.1)
        });
        match &mut self.tool {
            Tool::Placemark => {
                if let Some(p) = ground {
                    self.tool = Tool::None;
                    let g = Geometry::Point(Point {
                        coord: Coord::new(p.lon, p.lat, 0.0),
                        ..Default::default()
                    });
                    self.create_feature(ctx, g, "Segnaposto senza nome");
                }
                return;
            }
            Tool::None => {}
            t => {
                if let Some(p) = ground {
                    t.click(p);
                }
                return;
            }
        }
        // Picking: icons first, then lines, then polygons.
        let mut best: Option<(f32, FeatureRef)> = None;
        for r in self.renders.values() {
            for pm in &r.geom.points {
                if Self::occluded(view, pm.world) {
                    continue;
                }
                if let Some(s) = Self::to_screen(view, rect, ppp, pm.world) {
                    let r = icons::icon_rect(pm.style.icon_href.as_deref(), pm.style.icon_scale, s)
                        .expand(3.0);
                    let d = r.center().distance(pos);
                    if r.contains(pos) && best.as_ref().is_none_or(|b| d < b.0) {
                        best = Some((d, pm.fref.clone()));
                    }
                }
            }
        }
        if best.is_none() {
            for r in self.renders.values() {
                for pk in &r.geom.picks {
                    if let PickShape::Line(pts) = &pk.shape {
                        let scr: Vec<Option<Pos2>> = pts
                            .iter()
                            .map(|p| Self::to_screen(view, rect, ppp, *p))
                            .collect();
                        for w in scr.windows(2) {
                            if let (Some(a), Some(b)) = (w[0], w[1]) {
                                let d = dist_to_segment(pos, a, b);
                                if d < 6.0 && best.as_ref().is_none_or(|x| d < x.0) {
                                    best = Some((d, pk.fref.clone()));
                                }
                            }
                        }
                    }
                }
            }
        }
        if best.is_none()
            && let Some(g) = ground
        {
            for r in self.renders.values() {
                for pk in &r.geom.picks {
                    if let PickShape::Polygon { outer, holes } = &pk.shape
                        && overlays::point_in_polygon(g, outer, holes)
                    {
                        best = Some((0.0, pk.fref.clone()));
                    }
                }
            }
        }
        match best {
            Some((_, f)) => {
                self.selection = Some(f.clone());
                self.balloon = Some(f);
            }
            None => {
                self.balloon = None;
            }
        }
    }

    fn context_menu(&mut self, response: &egui::Response, ctx: &egui::Context) {
        let cursor = self.cursor;
        response.context_menu(|ui| {
            let Some((ll, h)) = cursor.or_else(|| {
                ui.ctx()
                    .data(|d| d.get_temp::<(f64, f64, f64)>(egui::Id::unique("ctx_ll")))
                    .map(|v| (LatLon::new(v.0, v.1), v.2))
            }) else {
                ui.label("Nessun punto sul globo");
                return;
            };
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::unique("ctx_ll"), (ll.lat, ll.lon, h)));
            ui.label(format_latlon(ll, self.settings.coord_format));
            ui.separator();
            if ui.button("📋 Copia coordinate").clicked() {
                let text = format!("{:.6}, {:.6}", ll.lat, ll.lon);
                ctx.copy_text(text);
                ui.close();
            }
            if ui.button("📌 Aggiungi segnaposto qui").clicked() {
                let g = Geometry::Point(Point {
                    coord: Coord::new(ll.lon, ll.lat, 0.0),
                    ..Default::default()
                });
                self.create_feature(ctx, g, "Segnaposto senza nome");
                ui.close();
            }
            if ui.button("🎯 Centra qui").clicked() {
                let mut c = self.nav.camera;
                c.target = ll;
                self.nav.fly_to(c, Self::now(ctx), self.settings.fly_speed);
                ui.close();
            }
            if ui.button("📏 Misura da qui").clicked() {
                self.tool = Tool::Ruler {
                    mode: crate::tools::RulerMode::Line,
                    points: vec![ll],
                };
                ui.close();
            }
        });
    }

    pub fn icon_texture(
        &mut self,
        ctx: &egui::Context,
        layer: u64,
        href: &str,
    ) -> Option<egui::TextureId> {
        let key = format!("{layer}:{href}");
        if let Some(t) = self.icon_textures.get(&key) {
            return Some(t.id());
        }
        let l = self.places.layer(layer)?;
        let base = l.path.clone();
        let img = self
            .resources
            .get(&key, || resolve_href(href, &l.file, base.as_deref()))?;
        let ci = egui::ColorImage::from_rgba_unmultiplied(
            [img.width as usize, img.height as usize],
            &img.data,
        );
        let t = ctx.load_texture(key.clone(), ci, egui::TextureOptions::LINEAR);
        let id = t.id();
        self.icon_textures.insert(key, t);
        Some(id)
    }

    fn paint_points(
        &mut self,
        ctx: &egui::Context,
        painter: &egui::Painter,
        rect: Rect,
        view: &ViewState,
        ppp: f32,
    ) {
        struct Item {
            pos: Pos2,
            layer: u64,
            href: Option<String>,
            color: Color32,
            scale: f32,
            label: Option<(String, Color32, f32)>,
            selected: bool,
            dist: f64,
        }
        let mut items = Vec::new();
        for l in &self.places.layers {
            if !l.root().common().visibility {
                continue;
            }
            let Some(r) = self.renders.get(&l.id) else {
                continue;
            };
            for pm in &r.geom.points {
                if Self::occluded(view, pm.world) {
                    continue;
                }
                let Some(s) = Self::to_screen(view, rect, ppp, pm.world) else {
                    continue;
                };
                if !rect.expand(40.0).contains(s) {
                    continue;
                }
                let st = &pm.style;
                let c = |k: galileo_kml::Color| Color32::from_rgba_unmultiplied(k.r, k.g, k.b, k.a);
                let label =
                    (self.settings.show_labels && st.label_scale > 0.0 && !pm.name.is_empty())
                        .then(|| (pm.name.clone(), c(st.label_color), st.label_scale));
                items.push(Item {
                    pos: s,
                    layer: l.id,
                    href: st.icon_href.clone(),
                    color: c(st.icon_color),
                    scale: st.icon_scale,
                    label,
                    selected: self.selection.as_ref() == Some(&pm.fref),
                    dist: pm.world.distance(view.eye),
                });
            }
        }
        // Far first, so near icons are drawn on top.
        items.sort_by(|a, b| b.dist.total_cmp(&a.dist));
        let mut label_rects: Vec<Rect> = Vec::new();
        let font = egui::FontId::proportional(13.0);
        for it in items.iter().rev() {
            if let Some((text, color, scale)) = &it.label {
                if label_rects.len() > 400 {
                    continue;
                }
                let f = egui::FontId::proportional(font.size * scale.clamp(0.5, 3.0));
                let galley = painter.layout_no_wrap(text.clone(), f, *color);
                let r = Rect::from_min_size(
                    it.pos
                        + Vec2::new(
                            12.0 * it.scale.max(0.5),
                            -galley.size().y * 0.5 - 14.0 * it.scale.max(0.5),
                        ),
                    galley.size(),
                );
                if label_rects.iter().any(|o| o.intersects(r)) && !it.selected {
                    continue;
                }
                label_rects.push(r);
                let shadow = painter.layout_no_wrap(
                    text.clone(),
                    egui::FontId::proportional(font.size * scale.clamp(0.5, 3.0)),
                    Color32::from_black_alpha(220),
                );
                for d in [
                    Vec2::new(1.0, 1.0),
                    Vec2::new(-1.0, 1.0),
                    Vec2::new(1.0, -1.0),
                    Vec2::new(-1.0, -1.0),
                ] {
                    painter.galley(r.min + d, shadow.clone(), Color32::BLACK);
                }
                painter.galley(r.min, galley, *color);
            }
        }
        for it in &items {
            let size = icons::icon_size(it.scale);
            let tex = it
                .href
                .as_ref()
                .and_then(|h| self.icon_texture(ctx, it.layer, h));
            if it.selected {
                painter.circle_stroke(
                    it.pos,
                    size * 0.6,
                    Stroke::new(2.5, Color32::from_rgb(255, 220, 0)),
                );
            }
            match tex {
                Some(t) => {
                    painter.image(
                        t,
                        icons::icon_rect(it.href.as_deref(), it.scale, it.pos),
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        it.color,
                    );
                }
                None => draw_pin(painter, it.pos, size * 0.8, it.color),
            }
        }
    }

    fn paint_tool(&self, painter: &egui::Painter, rect: Rect, view: &ViewState, ppp: f32) {
        for p in self.tool.points() {
            let w = lla_to_ecef(p.lat, p.lon, self.globe.height_at(*p));
            if let Some(s) = Self::to_screen(view, rect, ppp, w) {
                painter.circle(s, 4.0, Color32::WHITE, Stroke::new(1.5, Color32::BLACK));
            }
        }
    }

    /// Coordinates of the feature being edited, flattened.
    fn editable_coords(f: &mut Feature) -> Vec<&mut Coord> {
        fn rec<'a>(g: &'a mut Geometry, out: &mut Vec<&'a mut Coord>) {
            match g {
                Geometry::Point(p) => out.push(&mut p.coord),
                Geometry::LineString(l) | Geometry::LinearRing(l) => {
                    out.extend(l.coords.iter_mut())
                }
                Geometry::Polygon(p) => {
                    // Skip the closing duplicate of each ring.
                    let n = p.outer.len();
                    out.extend(p.outer.iter_mut().take(n.saturating_sub(1).max(1)));
                    for r in p.inner.iter_mut() {
                        let n = r.len();
                        out.extend(r.iter_mut().take(n.saturating_sub(1).max(1)));
                    }
                }
                Geometry::MultiGeometry(gs) => gs.iter_mut().for_each(|g| rec(g, out)),
                _ => {}
            }
        }
        let mut out = Vec::new();
        if let Feature::Placemark(p) = f
            && let Some(g) = &mut p.geometry
        {
            rec(g, &mut out);
        }
        out
    }

    fn editing_target(&self) -> Option<FeatureRef> {
        self.props
            .as_ref()
            .filter(|p| p.edit_vertices)
            .map(|p| p.target.clone())
    }

    /// Rendered marker of a placemark, if it is a visible point.
    fn point_mark(&self, r: &FeatureRef) -> Option<&PointMark> {
        self.renders
            .get(&r.layer)?
            .geom
            .points
            .iter()
            .find(|p| p.fref == *r)
    }

    /// Screen positions of the edit handles; a point also gets its icon as grab area.
    fn edit_handles(
        &self,
        target: &FeatureRef,
        rect: Rect,
        view: &ViewState,
        ppp: f32,
    ) -> Vec<(Pos2, Option<Rect>)> {
        let Some(mut f) = self.places.get(target).cloned() else {
            return Vec::new();
        };
        if let Feature::Placemark(Placemark {
            geometry: Some(Geometry::Point(_)),
            ..
        }) = &f
            && let Some(pm) = self.point_mark(target)
        {
            if Self::occluded(view, pm.world) {
                return Vec::new();
            }
            return Self::to_screen(view, rect, ppp, pm.world)
                .map(|s| {
                    let icon =
                        icons::icon_rect(pm.style.icon_href.as_deref(), pm.style.icon_scale, s);
                    (s, Some(icon.expand(4.0)))
                })
                .into_iter()
                .collect();
        }
        Self::editable_coords(&mut f)
            .into_iter()
            .filter_map(|c| {
                let w = lla_to_ecef(
                    c.lat,
                    c.lon,
                    self.globe.height_at(LatLon::new(c.lat, c.lon)),
                );
                Self::to_screen(view, rect, ppp, w).map(|s| (s, None))
            })
            .collect()
    }

    /// Index of the handle under `pos` and the offset from `pos` to the handle anchor.
    fn handle_at(handles: &[(Pos2, Option<Rect>)], pos: Pos2) -> Option<(usize, Vec2)> {
        let mut best: Option<(f32, usize)> = None;
        for (i, (s, area)) in handles.iter().enumerate() {
            let d = s.distance(pos);
            let hit = d < 10.0 || area.is_some_and(|a| a.contains(pos));
            if hit && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, i));
            }
        }
        best.map(|(_, i)| (i, handles[i].0 - pos))
    }

    fn paint_vertex_handles(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        view: &ViewState,
        ppp: f32,
    ) {
        let Some(t) = self.editing_target() else {
            return;
        };
        let blue = Color32::from_rgb(0, 120, 255);
        for (i, (s, area)) in self
            .edit_handles(&t, rect, view, ppp)
            .into_iter()
            .enumerate()
        {
            let active = self.drag_vertex == Some(i);
            if let Some(a) = area {
                painter.rect_stroke(
                    a,
                    4.0,
                    Stroke::new(if active { 2.5 } else { 1.5 }, blue),
                    egui::StrokeKind::Outside,
                );
            }
            painter.rect_filled(
                Rect::from_center_size(s, Vec2::splat(if active { 11.0 } else { 9.0 })),
                2.0,
                Color32::WHITE,
            );
            painter.rect_stroke(
                Rect::from_center_size(s, Vec2::splat(9.0)),
                2.0,
                Stroke::new(1.5, blue),
                egui::StrokeKind::Middle,
            );
        }
    }

    fn handle_vertex_drag(
        &mut self,
        response: &egui::Response,
        rect: Rect,
        view: &ViewState,
        ppp: f32,
    ) -> bool {
        let Some(target) = self.editing_target() else {
            self.drag_vertex = None;
            return false;
        };
        let handles = self.edit_handles(&target, rect, view, ppp);
        if self.drag_vertex.is_none()
            && let Some(p) = response.hover_pos()
            && Self::handle_at(&handles, p).is_some()
        {
            response.ctx.set_cursor_icon(egui::CursorIcon::Grab);
        }
        if response.drag_started_by(egui::PointerButton::Primary)
            && let Some(origin) = response.ctx.input(|i| i.pointer.press_origin())
        {
            match Self::handle_at(&handles, origin) {
                Some((i, offset)) => {
                    self.drag_vertex = Some(i);
                    self.drag_offset = offset;
                }
                None => self.drag_vertex = None,
            }
        }
        if response.drag_stopped() {
            self.drag_vertex = None;
            return false;
        }
        let Some(idx) = self.drag_vertex else {
            return false;
        };
        response.ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        if let Some(pos) = response.interact_pointer_pos() {
            let pos = pos + self.drag_offset;
            let h = |q: LatLon| self.globe.height_at(q);
            let hit = pick_ground(
                view,
                ((pos.x - rect.min.x) * ppp) as f64,
                ((pos.y - rect.min.y) * ppp) as f64,
                &h,
            );
            if let Some((_, ll, _)) = hit
                && let Some(f) = self.places.get_mut(&target)
            {
                let is_poly = matches!(
                    f,
                    Feature::Placemark(Placemark {
                        geometry: Some(Geometry::Polygon(_)),
                        ..
                    })
                );
                if let Some(c) = Self::editable_coords(f).into_iter().nth(idx) {
                    c.lat = ll.lat;
                    c.lon = ll.lon;
                }
                if is_poly
                    && let Feature::Placemark(Placemark {
                        geometry: Some(Geometry::Polygon(p)),
                        ..
                    }) = f
                {
                    // Keep rings closed.
                    if let (Some(first), true) = (p.outer.first().copied(), p.outer.len() > 1) {
                        *p.outer.last_mut().unwrap() = first;
                    }
                    for r in p.inner.iter_mut() {
                        if let (Some(first), true) = (r.first().copied(), r.len() > 1) {
                            *r.last_mut().unwrap() = first;
                        }
                    }
                }
            }
        }
        true
    }

    fn profile_panel(&mut self, ui: &mut egui::Ui) {
        if self.profile.is_none() && self.profile_rx.is_none() {
            return;
        }
        let units = self.settings.units;
        let mut close = false;
        egui::Panel::bottom("profile")
            .resizable(true)
            .default_size(230.0)
            .size_range(190.0..=600.0)
            .show(ui, |ui| match &mut self.profile {
                Some(v) if self.profile_rx.is_none() => close = crate::profile::show(ui, v, units),
                _ => {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new());
                        ui.label("Calcolo del profilo altimetrico…");
                    });
                }
            });
        if close {
            self.profile = None;
        }
    }

    /// Marker on the globe at the point under the mouse in the profile chart.
    fn paint_profile_marker(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        view: &ViewState,
        ppp: f32,
    ) {
        let Some(p) = self.profile.as_ref().and_then(|v| v.hover_point()) else {
            return;
        };
        let w = lla_to_ecef(p.lat, p.lon, self.globe.height_at(p));
        if let Some(s) = Self::to_screen(view, rect, ppp, w) {
            painter.circle(
                s,
                6.0,
                Color32::from_rgb(255, 200, 0),
                Stroke::new(2.0, Color32::BLACK),
            );
        }
    }

    fn compass(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let c = Pos2::new(rect.max.x - 46.0, rect.min.y + 46.0);
        let r = 26.0;
        let painter = ui.painter();
        painter.circle(
            c,
            r,
            Color32::from_black_alpha(120),
            Stroke::new(1.5, Color32::from_white_alpha(160)),
        );
        let a = (-self.nav.camera.heading).to_radians() as f32;
        let dir = Vec2::new(a.sin(), -a.cos());
        let n = c + dir * (r - 9.0);
        painter.text(
            n,
            egui::Align2::CENTER_CENTER,
            "N",
            egui::FontId::proportional(14.0),
            Color32::from_rgb(255, 80, 60),
        );
        painter.line_segment(
            [c - dir * (r - 6.0), c + dir * (r - 16.0)],
            Stroke::new(2.0, Color32::from_white_alpha(200)),
        );
        let resp = ui.interact(
            Rect::from_center_size(c, Vec2::splat(r * 2.0)),
            egui::Id::unique("compass"),
            Sense::click(),
        );
        if resp.on_hover_text("Clic: nord in alto (N)").clicked() {
            let mut to = self.nav.camera;
            to.heading = 0.0;
            self.nav.fly_to(to, Self::now(ui.ctx()), 2.0);
        }
        let btn = |ui: &mut egui::Ui, y: f32, text: &str, tip: &str| {
            let rr = Rect::from_center_size(Pos2::new(c.x, rect.min.y + y), Vec2::splat(26.0));
            ui.put(rr, egui::Button::new(text))
                .on_hover_text(tip)
                .clicked()
        };
        let now = Self::now(ui.ctx());
        if self.nav.walking() {
            return;
        }
        if btn(ui, 96.0, "+", "Zoom avanti") {
            let mut to = self.nav.camera;
            to.range *= 0.5;
            self.nav.fly_to(to, now, 3.0);
        }
        if btn(ui, 126.0, "−", "Zoom indietro") {
            let mut to = self.nav.camera;
            to.range *= 2.0;
            self.nav.fly_to(to, now, 3.0);
        }
        if btn(ui, 156.0, "⟂", "Vista dall'alto (U)") {
            let mut to = self.nav.camera;
            to.tilt = 0.0;
            self.nav.fly_to(to, now, 2.0);
        }
        if btn(ui, 186.0, "◢", "Inclina (45°)") {
            let mut to = self.nav.camera;
            to.tilt = if to.tilt > 30.0 { 0.0 } else { 60.0 };
            self.nav.fly_to(to, now, 2.0);
        }
    }

    /// Pegman under the navigation buttons: drag it onto the globe (or click it) to explore at
    /// ground level.
    fn pegman(&mut self, ui: &mut egui::Ui, rect: Rect, view: &ViewState, ppp: f32) {
        let center = Pos2::new(rect.max.x - 46.0, rect.min.y + 232.0);
        let area = Rect::from_center_size(center, Vec2::new(30.0, 36.0));
        let resp = ui.interact(area, egui::Id::unique("pegman"), Sense::click_and_drag());
        let painter = ui.painter();
        let walking = self.nav.walking();
        let hot = resp.hovered() || resp.dragged();
        painter.rect(
            area,
            6.0,
            if walking {
                Color32::from_rgb(40, 110, 200)
            } else if hot {
                Color32::from_black_alpha(170)
            } else {
                Color32::from_black_alpha(120)
            },
            Stroke::new(1.5, Color32::from_white_alpha(160)),
            egui::StrokeKind::Inside,
        );
        let gold = Color32::from_rgb(255, 196, 30);
        let now = Self::now(ui.ctx());
        if walking {
            crate::walk::draw_pegman(
                painter,
                area.center_bottom() - Vec2::new(0.0, 5.0),
                26.0,
                gold,
            );
            if resp
                .on_hover_text("Torna alla vista dall'alto (Esc)")
                .clicked()
            {
                self.nav.exit_walk(now);
            }
            return;
        }
        let pick = |p: Pos2| {
            let h = |q: LatLon| self.globe.height_at(q);
            pick_ground(
                view,
                ((p.x - rect.min.x) * ppp) as f64,
                ((p.y - rect.min.y) * ppp) as f64,
                &h,
            )
            .map(|r| r.1)
        };
        if resp.dragged()
            && let Some(p) = resp.interact_pointer_pos()
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            let fg = ui.ctx().layer_painter(egui::LayerId::new(
                egui::Order::Tooltip,
                egui::Id::unique("pegman-drag"),
            ));
            if rect.contains(p) && pick(p).is_some() {
                fg.add(egui::Shape::ellipse_stroke(
                    p,
                    Vec2::new(14.0, 6.0),
                    Stroke::new(2.0, Color32::from_rgb(0, 160, 255)),
                ));
            }
            crate::walk::draw_pegman(&fg, p, 34.0, gold);
        } else {
            crate::walk::draw_pegman(
                painter,
                area.center_bottom() - Vec2::new(0.0, 5.0),
                26.0,
                if hot {
                    gold
                } else {
                    Color32::from_rgb(230, 175, 40)
                },
            );
        }
        let drop = if resp.drag_stopped() {
            ui.ctx()
                .input(|i| i.pointer.latest_pos())
                .filter(|p| rect.contains(*p) && !area.contains(*p))
        } else if resp.clicked() {
            Some(rect.center())
        } else {
            None
        };
        resp.on_hover_text(
            "Trascina l'omino sul globo per esplorare il terreno a livello del suolo",
        );
        if let Some(p) = drop
            && let Some(ll) = pick(p)
        {
            let g = self.globe.height_at(ll);
            self.nav.enter_walk(ll, now, g);
            self.balloon = None;
        }
    }

    /// Help bar shown while exploring at ground level.
    fn walk_hud(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let Some(w) = &self.nav.walk else { return };
        let height = w.height;
        let units = self.settings.units;
        let mut exit = false;
        egui::Area::new(egui::Id::unique("walk-hud"))
            .fixed_pos(Pos2::new(rect.center().x, rect.min.y + 10.0))
            .pivot(egui::Align2::CENTER_TOP)
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong("🚶 Esplorazione a terra");
                        ui.separator();
                        let h = if units == galileo_core::coords::Units::Metric && height < 100.0 {
                            format!("{height:.1} m")
                        } else {
                            galileo_core::coords::format_altitude(height, units)
                        };
                        ui.label(format!("occhi a {h} dal suolo"));
                        ui.separator();
                        if ui.button("⬆ Esci (Esc)").clicked() {
                            exit = true;
                        }
                    });
                    ui.label(
                        egui::RichText::new(
                            "W A S D / frecce: muoviti · trascina: guardati intorno · Shift: corri · Ctrl: piano · \
                             Q/E: abbassati/alzati · doppio clic: vai lì · rotella: zoom",
                        )
                        .small()
                        .weak(),
                    );
                });
            });
        if exit {
            self.nav.exit_walk(Self::now(ui.ctx()));
        }
    }

    fn debug_overlay(&self, painter: &egui::Painter, rect: Rect) {
        let s = self.globe.stats;
        let cam = &self.nav.camera;
        let text = format!(
            "FPS {:.0}\ntile disegnati {}  zoom max {}\ntexture {}  mesh {}  heightmap {}\ncoda {}  in volo {}\nrange {:.0} m  tilt {:.1}°  heading {:.1}°\nscaricati {:.1} MB",
            self.fps,
            s.draws,
            s.max_zoom,
            s.resident_images,
            s.meshes,
            s.heightmaps,
            s.queued,
            s.inflight,
            cam.range,
            cam.tilt,
            cam.heading,
            self.globe
                .loader()
                .http()
                .bytes_downloaded
                .load(std::sync::atomic::Ordering::Relaxed) as f64
                / 1e6
        );
        let pos = rect.min + Vec2::new(10.0, 10.0);
        let g = painter.layout_no_wrap(
            text,
            egui::FontId::monospace(12.0),
            Color32::from_rgb(180, 255, 180),
        );
        painter.rect_filled(
            Rect::from_min_size(pos, g.size()).expand(6.0),
            4.0,
            Color32::from_black_alpha(170),
        );
        painter.galley(pos, g, Color32::WHITE);
    }

    // ---------------------------------------------------------------- frame

    pub fn status_text(&self) -> String {
        let mut s = String::new();
        if let Some((ll, h)) = self.cursor {
            s += &format!(
                "{}   elev. {}",
                format_latlon(ll, self.settings.coord_format),
                format_altitude(
                    h / self.globe.config.exaggeration.max(0.01) as f64,
                    self.settings.units
                )
            );
        }
        let eye = self.nav.camera.eye_lla();
        s += &format!(
            "   alt. vista {}",
            format_altitude(eye.alt, self.settings.units)
        );
        s
    }

    pub fn attribution(&self) -> String {
        let mut parts = Vec::new();
        for src in [&self.globe.config.imagery, &self.globe.config.terrain]
            .into_iter()
            .flatten()
        {
            parts.push(src.attribution.clone());
        }
        for o in &self.globe.config.overlays {
            parts.push(o.attribution.clone());
        }
        parts.retain(|p| !p.is_empty());
        parts.dedup();
        parts.join(" · ")
    }

    pub fn request_screenshot(&self, ctx: &egui::Context) {
        let tx = self.screenshot_tx.clone();
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
            egui::ScreenshotCallback::new(move |img| {
                let _ = tx.send(img);
            }),
        ));
    }

    fn handle_screenshots(&mut self, ctx: &egui::Context) {
        let shots: Vec<_> = self.screenshot_rx.try_iter().collect();
        if let Some((path, _, true)) = &self.autoshot
            && let Some(img) = shots.first()
        {
            let [w, h] = img.size;
            let mut out = image::RgbaImage::new(w as u32, h as u32);
            for (i, c) in img.pixels.iter().enumerate() {
                out.put_pixel(
                    (i % w) as u32,
                    (i / w) as u32,
                    image::Rgba(c.to_srgba_unmultiplied()),
                );
            }
            if let Err(e) = out.save(path) {
                tracing::error!("autoshot: {e}");
            }
            let s = self.globe.stats;
            println!("missing tex/mesh={:?}", self.missing_total);
            println!(
                "autoshot saved: draws={} textures={} meshes={} heightmaps={} queued={} inflight={} fps={:.0} max_zoom={}",
                s.draws,
                s.resident_images,
                s.meshes,
                s.heightmaps,
                s.queued,
                s.inflight,
                self.fps,
                s.max_zoom
            );
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        for img in shots {
            let Some(r) = self.viewport_rect_px else {
                continue;
            };
            let [iw, ih] = img.size;
            let x0 = (r.min.x.max(0.0) as usize).min(iw);
            let y0 = (r.min.y.max(0.0) as usize).min(ih);
            let x1 = (r.max.x as usize).min(iw);
            let y1 = (r.max.y as usize).min(ih);
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            let mut out = image::RgbaImage::new((x1 - x0) as u32, (y1 - y0) as u32);
            for y in y0..y1 {
                for x in x0..x1 {
                    let c = img.pixels[y * iw + x];
                    out.put_pixel(
                        (x - x0) as u32,
                        (y - y0) as u32,
                        image::Rgba(c.to_srgba_unmultiplied()),
                    );
                }
            }
            if let Some(path) = rfd::FileDialog::new()
                .set_title("Salva immagine")
                .set_file_name("galileo.png")
                .add_filter("PNG", &["png"])
                .add_filter("JPEG", &["jpg", "jpeg"])
                .save_file()
            {
                let res = if path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("png"))
                {
                    out.save(&path)
                } else {
                    image::DynamicImage::ImageRgba8(out).to_rgb8().save(&path)
                };
                match res {
                    Ok(()) => self.notify(
                        ctx,
                        format!("Immagine salvata in {}", path.display()),
                        false,
                    ),
                    Err(e) => self.notify(ctx, format!("Errore salvataggio immagine: {e}"), true),
                }
            }
        }
    }

    /// Compute the elevation profile of a path in the background and show it when ready.
    pub fn show_profile(&mut self, name: String, coords: Vec<Coord>, mode: AltitudeMode) {
        let src = self
            .globe
            .config
            .terrain
            .clone()
            .filter(|s| s.usable())
            .or_else(|| {
                galileo_tiles::builtin_sources()
                    .into_iter()
                    .find(|s| s.id == "aws-terrarium")
                    .map(Arc::new)
            });
        let Some(src) = src else { return };
        let http = self.globe.loader().http().clone();
        let (tx, rx) = crossbeam_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send(crate::profile::compute(&http, &src, name, &coords, mode));
        });
        self.profile_rx = Some(rx);
    }

    /// Profile of the first line of a placemark (LineString, LinearRing, gx:Track).
    pub fn profile_of_feature(&mut self, r: &FeatureRef) {
        fn first_line(g: &Geometry) -> Option<(Vec<Coord>, AltitudeMode)> {
            match g {
                Geometry::LineString(l) | Geometry::LinearRing(l) => {
                    Some((l.coords.clone(), l.altitude_mode))
                }
                Geometry::Track {
                    coords,
                    altitude_mode,
                    ..
                } => Some((coords.clone(), *altitude_mode)),
                Geometry::MultiGeometry(gs) => gs.iter().find_map(first_line),
                _ => None,
            }
        }
        if let Some(Feature::Placemark(p)) = self.places.get(r)
            && let Some((coords, mode)) = p.geometry.as_ref().and_then(first_line)
        {
            let name = p.common.name.clone();
            self.show_profile(name, coords, mode);
        }
    }

    fn poll_background(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.profile_rx
            && let Ok(res) = rx.try_recv()
        {
            self.profile_rx = None;
            match res {
                Ok(p) => self.profile = Some(ProfileView::new(p)),
                Err(e) => self.notify(ctx, format!("Profilo non disponibile: {e}"), true),
            }
        }
        if let Some(rx) = &self.search_rx
            && let Ok(res) = rx.try_recv()
        {
            self.search_rx = None;
            match res {
                Ok(r) => {
                    if r.is_empty() {
                        self.notify(ctx, "Nessun risultato", true);
                    }
                    if let Some(first) = r.first() {
                        self.fly_to_place(ctx, &first.clone());
                    }
                    self.search_results = r;
                }
                Err(e) => self.notify(ctx, format!("Ricerca non riuscita: {e}"), true),
            }
        }
        if self.resources.poll() {
            for l in self.renders.values_mut() {
                l.ground_gen = u64::MAX;
            }
        }
        if let Some((_, at, requested)) = &mut self.autoshot
            && !*requested
            && Self::now(ctx) >= *at
        {
            *requested = true;
            self.request_screenshot(ctx);
        }
        if self.autoshot.is_some() {
            ctx.request_repaint();
        }
        self.handle_screenshots(ctx);
        // Files dropped on the window or passed on the command line.
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        self.pending_open.extend(dropped);
        for p in std::mem::take(&mut self.pending_open) {
            self.open_file(ctx, &p);
        }
        if let Some((from, to)) = self.pending_move.take()
            && let Some(n) = self.places.move_to(&from, &to)
        {
            self.selection = Some(n);
            if from.layer == MY_PLACES || to.layer == MY_PLACES {
                self.schedule_save(ctx);
            }
        }
        let now = Self::now(ctx);
        if self.places.my_places().modified && self.my_places_save_at.is_none() {
            self.my_places_save_at = Some(now + 2.0);
        }
        if let Some(t) = self.my_places_save_at
            && now >= t
        {
            self.my_places_save_at = None;
            self.save_my_places();
        }
    }

    pub fn search(&mut self, ctx: &egui::Context) {
        let q = self.search_text.trim().to_string();
        if q.is_empty() {
            return;
        }
        if let Some(p) = galileo_core::coords::parse_latlon(&q) {
            let mut c = self.nav.camera;
            c.target = p;
            c.range = c.range.min(5000.0);
            self.nav.fly_to(c, Self::now(ctx), self.settings.fly_speed);
            self.search_results.clear();
            return;
        }
        let (tx, rx) = crossbeam_channel::bounded(1);
        let g = self.geocoder.clone();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(g.search(&q, 10).map_err(|e| e.to_string()));
            ctx2.request_repaint();
        });
        self.search_rx = Some(rx);
    }

    pub fn fly_to_place(&mut self, ctx: &egui::Context, p: &Place) {
        let cam = match p.bbox {
            Some(b) => self.nav.camera_for_bbox(b, 600.0),
            None => {
                let mut c = self.nav.camera;
                c.target = LatLon::new(p.lat, p.lon);
                c.range = 3000.0;
                c
            }
        };
        self.nav
            .fly_to(cam, Self::now(ctx), self.settings.fly_speed);
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, KeyboardShortcut, Modifiers};
        let cs = |m: Modifiers, k: Key| {
            ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k)))
        };
        let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        if cs(Modifiers::COMMAND, Key::O) {
            self.open_dialog(ctx);
        }
        if cs(Modifiers::COMMAND, Key::S) {
            self.save_my_places();
            self.notify(ctx, "I miei luoghi salvati", false);
        }
        if cs(cmd_shift, Key::P) {
            self.start_tool(Tool::Placemark);
        }
        if cs(cmd_shift, Key::T) {
            self.start_tool(Tool::Path(Vec::new()));
        }
        if cs(cmd_shift, Key::G) {
            self.start_tool(Tool::Polygon(Vec::new()));
        }
        if cs(cmd_shift, Key::R) {
            self.start_tool(Tool::Ruler {
                mode: crate::tools::RulerMode::Line,
                points: Vec::new(),
            });
        }
        if cs(Modifiers::COMMAND | Modifiers::ALT, Key::S) {
            self.request_screenshot(ctx);
        }
        if cs(Modifiers::NONE, Key::F3) {
            self.settings.show_debug = !self.settings.show_debug;
        }
        if !ctx.egui_wants_keyboard_input() {
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                if self.tool.is_active() {
                    self.tool = Tool::None;
                } else {
                    self.balloon = None;
                    self.selection = None;
                }
            }
            if ctx.input(|i| i.key_pressed(Key::Enter)) && self.tool.is_active() {
                self.finish_tool(ctx);
            }
            if ctx.input(|i| i.key_pressed(Key::Backspace))
                && let Some(p) = self.tool.points_mut()
            {
                p.pop();
            }
            if ctx.input(|i| i.key_pressed(Key::Delete))
                && !self.tool.is_active()
                && let Some(s) = self.selection.clone()
            {
                self.confirm_delete = Some(s);
            }
        }
    }
}

fn dist_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
    (a + ab * t).distance(p)
}

/// Procedural map pin (used when a placemark has no icon or it is still loading).
pub fn draw_pin(painter: &egui::Painter, tip: Pos2, size: f32, color: Color32) {
    let fill = if color == Color32::WHITE {
        Color32::from_rgb(255, 214, 0)
    } else {
        color
    };
    let head = tip - Vec2::new(0.0, size * 0.75);
    let r = size * 0.32;
    painter.add(egui::Shape::convex_polygon(
        vec![
            tip,
            head + Vec2::new(r * 0.75, r * 0.5),
            head + Vec2::new(-r * 0.75, r * 0.5),
        ],
        fill,
        Stroke::NONE,
    ));
    painter.circle(
        head,
        r,
        fill,
        Stroke::new(1.2, Color32::from_black_alpha(200)),
    );
    painter.circle_filled(head, r * 0.35, Color32::from_black_alpha(160));
}

/// First LookAt/Camera found in a document (depth first).
fn first_view(f: &Feature) -> Option<View> {
    if let Some(v) = &f.common().view {
        return Some(v.clone());
    }
    f.children().iter().find_map(first_view)
}

impl eframe::App for GalileoApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = Self::now(&ctx);
        let dt = (now - self.last_frame_time).max(1e-4);
        self.last_frame_time = now;
        self.fps = self.fps * 0.9 + (1.0 / dt as f32) * 0.1;
        self.poll_background(&ctx);
        self.shortcuts(&ctx);
        self.top_bar(ui);
        self.status_bar(ui);
        self.profile_panel(ui);
        self.side_panel(ui);
        egui::CentralPanel::no_frame().show(ui, |ui| self.viewport(ui));
        self.windows(&ctx);
    }

    fn save(&mut self, _storage: &mut dyn eframe::Storage) {
        if self.autoshot.is_some() {
            return;
        }
        self.settings.last_camera = Some(self.nav.camera);
        self.settings.save(&self.paths);
        if self.places.my_places().modified {
            self.save_my_places();
        }
    }

    fn on_exit(&mut self) {
        if self.autoshot.is_some() {
            return;
        }
        self.settings.last_camera = Some(self.nav.camera);
        self.settings.save(&self.paths);
        self.save_my_places();
    }
}

pub fn kind_icon(f: &Feature) -> &'static str {
    match f {
        Feature::Container(c) if c.kind == galileo_kml::ContainerKind::Document => "📄",
        Feature::Container(_) => "📁",
        Feature::Placemark(p) => match &p.geometry {
            Some(Geometry::Point(_)) => "📌",
            Some(Geometry::LineString(_))
            | Some(Geometry::LinearRing(_))
            | Some(Geometry::Track { .. }) => "〰",
            Some(Geometry::Polygon(_)) => "🔶",
            Some(Geometry::MultiGeometry(_)) => "◈",
            _ => "•",
        },
        Feature::GroundOverlay(_) => "🖼",
        Feature::Raw { .. } => "🔗",
    }
}

#[allow(dead_code)]
fn _assert_layer_kind(_: LayerKind) {}
