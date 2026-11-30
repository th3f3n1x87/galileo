//! Prioritized, cancellable, multi-threaded tile loader.
//!
//! Each frame the renderer calls [`TileLoader::request`] for every tile it wants (with a
//! priority), then [`TileLoader::end_frame`]. Queued requests that were not renewed during the
//! frame are dropped, so the queue always reflects the current view. Workers check the disk
//! cache, fall back to HTTP, decode off-thread and deliver results through a channel.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender};
use galileo_core::TileId;
use parking_lot::{Condvar, Mutex};

use crate::cache::DiskCache;
use crate::decode::{self, Heightmap, ImageTile};
use crate::source::{LayerKind, TileSource};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TileKey {
    /// [`TileSource::content_hash`] of the source.
    pub source: u64,
    pub tile: TileId,
}

#[derive(Clone, Debug)]
pub enum TileData {
    Image(Arc<ImageTile>),
    Heights(Arc<Heightmap>),
    /// The server has no tile here (404 / empty); do not retry.
    Missing,
    /// Transient failure (network, decode); may be retried later.
    Failed,
}

#[derive(Clone, Debug)]
pub struct TileResult {
    pub key: TileKey,
    pub data: TileData,
}

struct Queued {
    priority: f64,
    frame: u64,
    source: Arc<TileSource>,
}

#[derive(Default)]
struct Queue {
    queued: HashMap<TileKey, Queued>,
    inflight: HashSet<TileKey>,
    frame: u64,
}

/// Blocking HTTP client with a disk cache, shared by tiles and other resources (icons).
pub struct Http {
    agent: ureq::Agent,
    pub cache: DiskCache,
    pub bytes_downloaded: AtomicU64,
}

#[derive(Debug)]
pub enum FetchError {
    NotFound,
    Other(String),
}

impl Http {
    pub fn new(cache: DiskCache) -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .user_agent(concat!(
                "Galileo/",
                env!("CARGO_PKG_VERSION"),
                " (desktop virtual globe; +https://github.com/th3f3n1x87/galileo)"
            ))
            .max_idle_connections_per_host(8)
            .build();
        Self {
            agent: ureq::Agent::new_with_config(config),
            cache,
            bytes_downloaded: AtomicU64::new(0),
        }
    }

    pub fn get(&self, url: &str) -> Result<Vec<u8>, FetchError> {
        match self.agent.get(url).call() {
            Ok(mut resp) => {
                let body = resp
                    .body_mut()
                    .with_config()
                    .limit(64 * 1024 * 1024)
                    .read_to_vec()
                    .map_err(|e| FetchError::Other(e.to_string()))?;
                self.bytes_downloaded
                    .fetch_add(body.len() as u64, Ordering::Relaxed);
                Ok(body)
            }
            Err(ureq::Error::StatusCode(404 | 204 | 410)) => Err(FetchError::NotFound),
            Err(e) => Err(FetchError::Other(e.to_string())),
        }
    }

    /// GET with the persistent URL cache (for icons and overlay images).
    pub fn get_cached(&self, url: &str) -> Result<Vec<u8>, FetchError> {
        if let Some(b) = self.cache.get_url(url) {
            return Ok(b);
        }
        let b = self.get(url)?;
        self.cache.put_url(url, &b);
        Ok(b)
    }
}

struct Shared {
    queue: Mutex<Queue>,
    cv: Condvar,
    shutdown: AtomicBool,
    http: Arc<Http>,
    tx: Sender<TileResult>,
}

pub struct TileLoader {
    shared: Arc<Shared>,
    rx: Receiver<TileResult>,
    workers: Vec<std::thread::JoinHandle<()>>,
}

impl TileLoader {
    pub fn new(http: Arc<Http>, threads: usize) -> Self {
        let (tx, rx) = crossbeam_channel::unbounded();
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue::default()),
            cv: Condvar::new(),
            shutdown: AtomicBool::new(false),
            http,
            tx,
        });
        let workers = (0..threads.max(1))
            .map(|i| {
                let s = shared.clone();
                std::thread::Builder::new()
                    .name(format!("tile-worker-{i}"))
                    .spawn(move || worker(s))
                    .expect("spawn tile worker")
            })
            .collect();
        Self {
            shared,
            rx,
            workers,
        }
    }

    pub fn http(&self) -> &Arc<Http> {
        &self.shared.http
    }

    /// Request (or renew) a tile for this frame. Higher priority loads first.
    pub fn request(&self, source: &Arc<TileSource>, tile: TileId, priority: f64) {
        let key = TileKey {
            source: source.content_hash(),
            tile,
        };
        self.request_key(key, source, priority);
    }

    pub fn request_key(&self, key: TileKey, source: &Arc<TileSource>, priority: f64) {
        let mut q = self.shared.queue.lock();
        if q.inflight.contains(&key) {
            return;
        }
        let frame = q.frame;
        let fresh = !q.queued.contains_key(&key);
        let e = q.queued.entry(key).or_insert_with(|| Queued {
            priority,
            frame,
            source: source.clone(),
        });
        e.priority = priority;
        e.frame = frame;
        drop(q);
        if fresh {
            self.shared.cv.notify_one();
        }
    }

    /// Drop queued requests that were not renewed since the previous `end_frame`.
    pub fn end_frame(&self) {
        let mut q = self.shared.queue.lock();
        let frame = q.frame;
        q.queued.retain(|_, v| v.frame == frame);
        q.frame += 1;
    }

    pub fn poll(&self) -> impl Iterator<Item = TileResult> + '_ {
        self.rx.try_iter()
    }

    /// (queued, in flight)
    pub fn pending(&self) -> (usize, usize) {
        let q = self.shared.queue.lock();
        (q.queued.len(), q.inflight.len())
    }

    pub fn is_busy(&self, key: &TileKey) -> bool {
        let q = self.shared.queue.lock();
        q.queued.contains_key(key) || q.inflight.contains(key)
    }
}

impl Drop for TileLoader {
    fn drop(&mut self) {
        self.shared.shutdown.store(true, Ordering::SeqCst);
        self.shared.queue.lock().queued.clear();
        self.shared.cv.notify_all();
        // Workers may be blocked in HTTP; do not join them to keep shutdown instant.
        self.workers.clear();
    }
}

fn worker(s: Arc<Shared>) {
    loop {
        let (key, source) = {
            let mut q = s.queue.lock();
            loop {
                if s.shutdown.load(Ordering::SeqCst) {
                    return;
                }
                let best = q
                    .queued
                    .iter()
                    .max_by(|a, b| a.1.priority.total_cmp(&b.1.priority))
                    .map(|(k, _)| *k);
                if let Some(k) = best {
                    let item = q.queued.remove(&k).unwrap();
                    q.inflight.insert(k);
                    break (k, item.source);
                }
                s.cv.wait(&mut q);
            }
        };
        let data = load(&s.http, &source, key);
        s.queue.lock().inflight.remove(&key);
        if s.tx.send(TileResult { key, data }).is_err() {
            return;
        }
    }
}

fn load(http: &Http, source: &TileSource, key: TileKey) -> TileData {
    let t = key.tile;
    if t.z > source.max_zoom || t.z < source.min_zoom || !source.usable() {
        return TileData::Missing;
    }
    let bytes = match http.cache.get_tile(key.source, t) {
        Some(b) => b,
        None => match http.get(&source.url_for(t)) {
            Ok(b) => {
                http.cache.put_tile(key.source, t, &b);
                b
            }
            Err(FetchError::NotFound) => {
                http.cache.put_missing(key.source, t);
                return TileData::Missing;
            }
            Err(FetchError::Other(e)) => {
                tracing::debug!("tile {t:?} from {}: {e}", source.id);
                return TileData::Failed;
            }
        },
    };
    if bytes.is_empty() {
        return TileData::Missing;
    }
    let decoded = match source.kind {
        LayerKind::Terrain => decode::decode_heightmap(&bytes, source.terrain_encoding)
            .map(|h| TileData::Heights(Arc::new(h))),
        LayerKind::Imagery | LayerKind::Overlay => {
            decode::decode_image(&bytes).map(|i| TileData::Image(Arc::new(i)))
        }
    };
    decoded.unwrap_or_else(|e| {
        tracing::debug!("decode {t:?} from {}: {e}", source.id);
        TileData::Missing
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Live network check: `cargo test -p galileo-tiles -- --ignored`
    #[test]
    #[ignore]
    fn fetch_real_tiles() {
        let http = Arc::new(Http::new(DiskCache::disabled()));
        let loader = TileLoader::new(http, 4);
        let sources = crate::builtin_sources();
        let imagery = Arc::new(sources[0].clone());
        let terrain = Arc::new(
            sources
                .iter()
                .find(|s| s.id == "aws-terrarium")
                .unwrap()
                .clone(),
        );
        loader.request(&imagery, TileId::new(3, 4, 2), 1.0);
        loader.request(&terrain, TileId::new(5, 17, 11), 1.0);
        let mut got = 0;
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while got < 2 && std::time::Instant::now() < deadline {
            for r in loader.poll() {
                match r.data {
                    TileData::Image(i) => assert_eq!(i.size, 256),
                    TileData::Heights(h) => {
                        assert!(h.max > 1000.0, "Alps should be high: {}", h.max)
                    }
                    other => panic!("unexpected {other:?}"),
                }
                got += 1;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(got, 2);
    }
}
