//! Persistent user settings (TOML in the platform config directory).

use std::path::PathBuf;

use galileo_core::OrbitCamera;
use galileo_core::coords::{CoordFormat, Units};
use galileo_tiles::{LayerKind, TileSource, builtin_sources};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug)]
pub struct Paths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
}

impl Paths {
    pub fn detect() -> Self {
        match directories::ProjectDirs::from("", "", "Galileo") {
            Some(p) => Self {
                config_dir: p.config_dir().to_path_buf(),
                data_dir: p.data_dir().to_path_buf(),
                cache_dir: p.cache_dir().to_path_buf(),
            },
            None => {
                let base = std::env::current_dir()
                    .unwrap_or_default()
                    .join("galileo-data");
                Self {
                    config_dir: base.clone(),
                    data_dir: base.clone(),
                    cache_dir: base.join("cache"),
                }
            }
        }
    }

    pub fn settings_file(&self) -> PathBuf {
        self.config_dir.join("settings.toml")
    }

    pub fn my_places_file(&self) -> PathBuf {
        self.data_dir.join("myplaces.kml")
    }

    /// Icons imported by the user, referenced by absolute path from My Places.
    pub fn icons_dir(&self) -> PathBuf {
        self.data_dir.join("icons")
    }

    pub fn tile_cache_dir(&self) -> PathBuf {
        self.cache_dir.join("tiles")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub sources: Vec<TileSource>,
    pub imagery_id: String,
    pub overlay_ids: Vec<String>,
    pub terrain_id: Option<String>,
    pub terrain_exaggeration: f32,
    /// 0.5 (sharp, more tiles) .. 3.0 (blurry, fast)
    pub lod_threshold: f64,
    pub cache_max_mb: u64,
    pub units: Units,
    pub coord_format: CoordFormat,
    pub show_atmosphere: bool,
    pub show_grid: bool,
    pub show_labels: bool,
    pub show_debug: bool,
    pub fly_speed: f64,
    pub mouse_zoom_speed: f64,
    pub last_camera: Option<OrbitCamera>,
    pub recent_files: Vec<PathBuf>,
    pub geocoder_url: String,
    pub language: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            sources: builtin_sources(),
            imagery_id: "esri-imagery".into(),
            overlay_ids: vec!["esri-places".into()],
            terrain_id: Some("aws-terrarium".into()),
            terrain_exaggeration: 1.0,
            lod_threshold: 1.1,
            cache_max_mb: 4096,
            units: Units::Metric,
            coord_format: CoordFormat::Decimal,
            show_atmosphere: true,
            show_grid: false,
            show_labels: true,
            show_debug: false,
            fly_speed: 1.0,
            mouse_zoom_speed: 1.0,
            last_camera: None,
            recent_files: Vec::new(),
            geocoder_url: "https://nominatim.openstreetmap.org".into(),
            language: "it,en".into(),
        }
    }
}

impl Settings {
    pub fn load(paths: &Paths) -> Self {
        let mut s: Settings = std::fs::read_to_string(paths.settings_file())
            .ok()
            .and_then(|t| match toml::from_str(&t) {
                Ok(s) => Some(s),
                Err(e) => {
                    tracing::warn!("settings.toml ignored: {e}");
                    None
                }
            })
            .unwrap_or_default();
        s.merge_builtin_sources();
        s
    }

    pub fn save(&self, paths: &Paths) {
        let _ = std::fs::create_dir_all(&paths.config_dir);
        match toml::to_string_pretty(self) {
            Ok(t) => {
                if let Err(e) = std::fs::write(paths.settings_file(), t) {
                    tracing::warn!("cannot save settings: {e}");
                }
            }
            Err(e) => tracing::warn!("cannot serialize settings: {e}"),
        }
    }

    /// Refresh built-in source definitions from the binary while keeping the user's API keys.
    fn merge_builtin_sources(&mut self) {
        let mut merged = Vec::new();
        for b in builtin_sources() {
            let mut b = b;
            if let Some(old) = self.sources.iter().find(|s| s.builtin && s.id == b.id) {
                b.api_key = old.api_key.clone();
            }
            merged.push(b);
        }
        merged.extend(self.sources.iter().filter(|s| !s.builtin).cloned());
        self.sources = merged;
    }

    pub fn source(&self, id: &str) -> Option<&TileSource> {
        self.sources.iter().find(|s| s.id == id)
    }

    pub fn sources_of(&self, kind: LayerKind) -> impl Iterator<Item = &TileSource> {
        self.sources.iter().filter(move |s| s.kind == kind)
    }

    pub fn add_recent(&mut self, p: PathBuf) {
        self.recent_files.retain(|r| r != &p);
        self.recent_files.insert(0, p);
        self.recent_files.truncate(10);
    }
}
