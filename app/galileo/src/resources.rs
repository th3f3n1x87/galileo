//! Asynchronous loading of KML images (icons, ground overlays) from KMZ, disk or HTTP.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crossbeam_channel::{Receiver, Sender};
use galileo_kml::KmlFile;
use galileo_render::RgbaImage;
use galileo_tiles::Http;

const MAX_IMAGE_SIDE: u32 = 4096;

pub enum ResSource {
    Bytes(Vec<u8>),
    File(PathBuf),
    Url(String),
}

pub enum ResState {
    Loading,
    Ready(Arc<RgbaImage>),
    Failed,
}

struct Job {
    key: String,
    src: ResSource,
}

pub struct ResourceLoader {
    jobs: Sender<Job>,
    results: Receiver<(String, Option<RgbaImage>)>,
    states: HashMap<String, ResState>,
    pub generation: u64,
}

/// Resolve a KML href relative to its layer (KMZ resources first, then the file's folder).
pub fn resolve_href(href: &str, file: &KmlFile, base: Option<&Path>) -> Option<ResSource> {
    let h = href.trim();
    if h.is_empty() {
        return None;
    }
    let lower = h.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(ResSource::Url(h.to_string()));
    }
    if let Some(b) = file.resource(h) {
        return Some(ResSource::Bytes(b.to_vec()));
    }
    let path = h
        .strip_prefix("file:///")
        .or(h.strip_prefix("file://"))
        .unwrap_or(h);
    let p = PathBuf::from(path);
    if p.is_absolute() {
        return Some(ResSource::File(p));
    }
    base.and_then(Path::parent)
        .map(|d| ResSource::File(d.join(p)))
}

fn decode(bytes: &[u8]) -> Option<RgbaImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let mut rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w > MAX_IMAGE_SIDE || h > MAX_IMAGE_SIDE {
        let s = MAX_IMAGE_SIDE as f64 / w.max(h) as f64;
        rgba = image::imageops::resize(
            &rgba,
            ((w as f64 * s) as u32).max(1),
            ((h as f64 * s) as u32).max(1),
            image::imageops::FilterType::Triangle,
        );
    }
    let (width, height) = rgba.dimensions();
    Some(RgbaImage {
        width,
        height,
        data: rgba.into_raw(),
    })
}

impl ResourceLoader {
    pub fn new(http: Arc<Http>, ctx: eframe::egui::Context) -> Self {
        let (jobs, job_rx) = crossbeam_channel::unbounded::<Job>();
        let (res_tx, results) = crossbeam_channel::unbounded();
        for i in 0..2 {
            let rx = job_rx.clone();
            let tx = res_tx.clone();
            let http = http.clone();
            let ctx = ctx.clone();
            let _ = std::thread::Builder::new()
                .name(format!("resource-{i}"))
                .spawn(move || {
                    for job in rx {
                        let bytes = match job.src {
                            ResSource::Bytes(b) => Some(b),
                            ResSource::File(p) => std::fs::read(p).ok(),
                            ResSource::Url(u) => http.get_cached(&u).ok(),
                        };
                        let img = bytes.and_then(|b| decode(&b));
                        if tx.send((job.key, img)).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                    }
                });
        }
        Self {
            jobs,
            results,
            states: HashMap::new(),
            generation: 0,
        }
    }

    /// Returns the image if loaded; starts loading on first call.
    pub fn get(
        &mut self,
        key: &str,
        resolve: impl FnOnce() -> Option<ResSource>,
    ) -> Option<Arc<RgbaImage>> {
        match self.states.get(key) {
            Some(ResState::Ready(i)) => return Some(i.clone()),
            Some(_) => return None,
            None => {}
        }
        match resolve() {
            Some(src) => {
                self.states.insert(key.to_string(), ResState::Loading);
                let _ = self.jobs.send(Job {
                    key: key.to_string(),
                    src,
                });
            }
            None => {
                self.states.insert(key.to_string(), ResState::Failed);
            }
        }
        None
    }

    /// Collect finished loads; returns true when something new is available.
    pub fn poll(&mut self) -> bool {
        let mut any = false;
        for (k, img) in self.results.try_iter() {
            self.states.insert(
                k,
                match img {
                    Some(i) => ResState::Ready(Arc::new(i)),
                    None => ResState::Failed,
                },
            );
            any = true;
        }
        if any {
            self.generation += 1;
        }
        any
    }

    pub fn forget_layer(&mut self, layer: u64) {
        let prefix = format!("{layer}:");
        self.states.retain(|k, _| !k.starts_with(&prefix));
    }
}
