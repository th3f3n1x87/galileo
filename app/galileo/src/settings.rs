//! Persistent user settings and the location of every file Galileo writes.
//!
//! All user data lives in one local folder, `galileo-data/`, next to the executable
//! (portable layout). When running from a Cargo build the folder is placed at the
//! workspace root instead of inside `target/`. The folder is git-ignored: it holds
//! API keys and personal places.

use std::path::{Path, PathBuf};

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

/// Name of the local data folder.
pub const DATA_DIR_NAME: &str = "galileo-data";

impl Paths {
    /// Local data folder next to the executable. `GALILEO_HOME` overrides it; if the
    /// folder cannot be written (e.g. a read-only install location) the per-user
    /// system folders are used as a fallback.
    pub fn detect() -> Self {
        let base = std::env::var_os("GALILEO_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                let exe = std::env::current_exe().ok()?;
                Some(local_base(exe.parent()?))
            });
        let local = base.filter(|b| is_writable(b)).map(|b| Self::under(&b));
        match local {
            Some(paths) => {
                if let Some(legacy) = Self::system() {
                    paths.import_legacy(&legacy);
                }
                paths
            }
            None => {
                tracing::warn!("local data folder not writable, using the user profile");
                Self::system().unwrap_or_else(|| Self::under(Path::new(DATA_DIR_NAME)))
            }
        }
    }

    /// Layout inside a single base folder.
    pub fn under(base: &Path) -> Self {
        Self {
            config_dir: base.join("config"),
            data_dir: base.join("data"),
            cache_dir: base.join("cache"),
        }
    }

    /// Per-user system folders (`%APPDATA%\Galileo`, `~/.config/galileo`, ...), used by
    /// v0.1.x and as a fallback.
    fn system() -> Option<Self> {
        directories::ProjectDirs::from("", "", "Galileo").map(|p| Self {
            config_dir: p.config_dir().to_path_buf(),
            data_dir: p.data_dir().to_path_buf(),
            cache_dir: p.cache_dir().to_path_buf(),
        })
    }

    /// One-time copy of settings and places from the system folders used by v0.1.x.
    /// Only runs when the local folder has no settings yet; the old files are left
    /// in place and the tile cache is not copied (it is rebuilt on demand).
    fn import_legacy(&self, legacy: &Paths) {
        if self.settings_file().exists() || !legacy.settings_file().exists() {
            return;
        }
        let copies = [
            (legacy.settings_file(), self.settings_file()),
            (legacy.my_places_file(), self.my_places_file()),
        ];
        for (from, to) in copies {
            if from.exists() {
                if let Some(dir) = to.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                if let Err(e) = std::fs::copy(&from, &to) {
                    tracing::warn!("cannot import {}: {e}", from.display());
                }
            }
        }
        copy_dir(&legacy.icons_dir(), &self.icons_dir());
        tracing::info!(
            "imported settings and places from {}",
            legacy.config_dir.display()
        );
    }

    /// eframe window state (`app.ron`).
    pub fn window_state_file(&self) -> PathBuf {
        self.config_dir.join("app.ron")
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

/// Base data folder for an executable living in `exe_dir`. A Cargo build output
/// (`<workspace>/target/<profile>[/<triple>]`) maps to the workspace root, so
/// `cargo run` and the released binary behave the same way.
fn local_base(exe_dir: &Path) -> PathBuf {
    let workspace = exe_dir
        .ancestors()
        .take(4)
        .find(|a| a.file_name().is_some_and(|n| n == "target"))
        .and_then(Path::parent)
        .filter(|root| root.join("Cargo.toml").is_file());
    workspace.unwrap_or(exe_dir).join(DATA_DIR_NAME)
}

fn is_writable(dir: &Path) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(".write-test");
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

fn copy_dir(from: &Path, to: &Path) {
    let Ok(entries) = std::fs::read_dir(from) else {
        return;
    };
    let _ = std::fs::create_dir_all(to);
    for e in entries.flatten() {
        let target = to.join(e.file_name());
        if e.path().is_dir() {
            copy_dir(&e.path(), &target);
        } else if !target.exists() {
            let _ = std::fs::copy(e.path(), target);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_folder_next_to_installed_exe() {
        let dir = std::env::temp_dir().join("galileo-paths-test/app");
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(local_base(&dir), dir.join(DATA_DIR_NAME));
    }

    #[test]
    fn cargo_build_uses_workspace_root() {
        let root = std::env::temp_dir().join("galileo-paths-test/ws");
        let exe_dir = root.join("target").join("release");
        std::fs::create_dir_all(&exe_dir).unwrap();
        std::fs::write(root.join("Cargo.toml"), "").unwrap();
        assert_eq!(local_base(&exe_dir), root.join(DATA_DIR_NAME));
        let cross = root.join("target/x86_64-pc-windows-msvc/release");
        assert_eq!(local_base(&cross), root.join(DATA_DIR_NAME));
    }

    #[test]
    fn layout_and_legacy_import() {
        let base = std::env::temp_dir().join("galileo-paths-test/import");
        let _ = std::fs::remove_dir_all(&base);
        let legacy = Paths::under(&base.join("old"));
        std::fs::create_dir_all(legacy.icons_dir()).unwrap();
        std::fs::create_dir_all(&legacy.config_dir).unwrap();
        std::fs::write(legacy.settings_file(), "units = \"Metric\"").unwrap();
        std::fs::write(legacy.my_places_file(), "<kml/>").unwrap();
        std::fs::write(legacy.icons_dir().join("a.png"), "x").unwrap();

        let local = Paths::under(&base.join(DATA_DIR_NAME));
        assert!(local.settings_file().starts_with(base.join(DATA_DIR_NAME)));
        local.import_legacy(&legacy);
        assert!(local.settings_file().is_file());
        assert!(local.my_places_file().is_file());
        assert!(local.icons_dir().join("a.png").is_file());

        // Never overwrites existing local settings.
        std::fs::write(local.settings_file(), "local").unwrap();
        local.import_legacy(&legacy);
        assert_eq!(
            std::fs::read_to_string(local.settings_file()).unwrap(),
            "local"
        );
    }
}
