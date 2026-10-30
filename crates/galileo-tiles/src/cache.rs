//! Persistent on-disk cache for raw tile and resource bytes.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use galileo_core::TileId;

#[derive(Clone, Debug)]
pub struct DiskCache {
    root: Option<PathBuf>,
}

impl DiskCache {
    pub fn new(root: Option<PathBuf>) -> Self {
        if let Some(r) = &root
            && let Err(e) = std::fs::create_dir_all(r)
        {
            tracing::warn!("cannot create cache dir {}: {e}", r.display());
            return Self { root: None };
        }
        Self { root }
    }

    pub fn disabled() -> Self {
        Self { root: None }
    }

    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    fn tile_path(&self, source: u64, t: TileId) -> Option<PathBuf> {
        let r = self.root.as_ref()?;
        Some(
            r.join(format!("{source:016x}"))
                .join(t.z.to_string())
                .join(t.x.to_string())
                .join(t.y.to_string()),
        )
    }

    fn url_path(&self, url: &str) -> Option<PathBuf> {
        use std::hash::{Hash, Hasher};
        let r = self.root.as_ref()?;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        url.hash(&mut h);
        Some(r.join("res").join(format!("{:016x}", h.finish())))
    }

    pub fn get_tile(&self, source: u64, t: TileId) -> Option<Vec<u8>> {
        std::fs::read(self.tile_path(source, t)?).ok()
    }

    pub fn put_tile(&self, source: u64, t: TileId, data: &[u8]) {
        if let Some(p) = self.tile_path(source, t) {
            write_atomic(&p, data);
        }
    }

    /// Tiles known to be absent are recorded as empty files.
    pub fn put_missing(&self, source: u64, t: TileId) {
        self.put_tile(source, t, &[]);
    }

    pub fn get_url(&self, url: &str) -> Option<Vec<u8>> {
        std::fs::read(self.url_path(url)?).ok()
    }

    pub fn put_url(&self, url: &str, data: &[u8]) {
        if let Some(p) = self.url_path(url) {
            write_atomic(&p, data);
        }
    }

    /// Total size in bytes (walks the directory; call off the UI thread).
    pub fn size(&self) -> u64 {
        let mut files = Vec::new();
        if let Some(r) = &self.root {
            collect_files(r, &mut files);
        }
        files.iter().map(|f| f.1).sum()
    }

    /// Delete least recently modified files until the cache is below `max_bytes`.
    pub fn prune(&self, max_bytes: u64) -> u64 {
        let Some(r) = &self.root else { return 0 };
        let mut files = Vec::new();
        collect_files(r, &mut files);
        let mut total: u64 = files.iter().map(|f| f.1).sum();
        if total <= max_bytes {
            return total;
        }
        files.sort_by_key(|f| f.2);
        let target = max_bytes / 10 * 9;
        for (path, size, _) in files {
            if total <= target {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total -= size;
            }
        }
        total
    }

    pub fn clear(&self) {
        if let Some(r) = &self.root {
            let _ = std::fs::remove_dir_all(r);
            let _ = std::fs::create_dir_all(r);
        }
    }
}

fn write_atomic(path: &Path, data: &[u8]) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    if std::fs::write(&tmp, data).is_ok() && std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

fn collect_files(dir: &Path, out: &mut Vec<(PathBuf, u64, SystemTime)>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let Ok(md) = e.metadata() else { continue };
        if md.is_dir() {
            collect_files(&e.path(), out);
        } else {
            out.push((
                e.path(),
                md.len(),
                md.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            ));
        }
    }
}
