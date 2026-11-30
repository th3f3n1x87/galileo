//! Online services: geocoding (place search) and reverse geocoding via Nominatim.
//!
//! Nominatim's usage policy requires an identifying User-Agent and at most one request per
//! second; both are enforced here. Results are cached in memory for the session.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Deserialize;

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    /// (west, south, east, north)
    pub bbox: Option<[f64; 4]>,
    pub category: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    #[error("network error: {0}")]
    Network(String),
    #[error("invalid response: {0}")]
    Parse(String),
}

#[derive(Deserialize)]
struct NominatimItem {
    lat: String,
    lon: String,
    display_name: String,
    #[serde(default)]
    boundingbox: Vec<String>,
    #[serde(default)]
    class: String,
    #[serde(default, rename = "type")]
    kind: String,
}

pub struct Geocoder {
    agent: ureq::Agent,
    base_url: String,
    language: String,
    last_request: Mutex<Option<Instant>>,
    cache: Mutex<HashMap<String, Vec<Place>>>,
}

impl Default for Geocoder {
    fn default() -> Self {
        Self::new("https://nominatim.openstreetmap.org", "it,en")
    }
}

impl Geocoder {
    pub fn new(base_url: &str, language: &str) -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(15)))
            .user_agent(concat!(
                "Galileo/",
                env!("CARGO_PKG_VERSION"),
                " (desktop virtual globe; +https://github.com/th3f3n1x87/galileo)"
            ))
            .build();
        Self {
            agent: ureq::Agent::new_with_config(config),
            base_url: base_url.trim_end_matches('/').to_string(),
            language: language.to_string(),
            last_request: Mutex::new(None),
            cache: Mutex::new(HashMap::new()),
        }
    }

    fn throttle(&self) {
        let mut last = self.last_request.lock().unwrap();
        if let Some(t) = *last {
            let wait = Duration::from_millis(1100).saturating_sub(t.elapsed());
            if !wait.is_zero() {
                std::thread::sleep(wait);
            }
        }
        *last = Some(Instant::now());
    }

    fn get_json(&self, url: &str) -> Result<String, ServiceError> {
        self.throttle();
        let mut resp = self
            .agent
            .get(url)
            .header("Accept-Language", &self.language)
            .call()
            .map_err(|e| ServiceError::Network(e.to_string()))?;
        resp.body_mut()
            .read_to_string()
            .map_err(|e| ServiceError::Network(e.to_string()))
    }

    /// Forward geocoding. Blocking: call from a background thread.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<Place>, ServiceError> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        if let Some(hit) = self.cache.lock().unwrap().get(q) {
            return Ok(hit.clone());
        }
        let url = format!(
            "{}/search?format=jsonv2&limit={}&q={}",
            self.base_url,
            limit.clamp(1, 40),
            urlencoding::encode(q)
        );
        let body = self.get_json(&url)?;
        let places = parse_search(&body)?;
        self.cache
            .lock()
            .unwrap()
            .insert(q.to_string(), places.clone());
        Ok(places)
    }

    /// Reverse geocoding: the address/name at a coordinate.
    pub fn reverse(&self, lat: f64, lon: f64, zoom: u8) -> Result<Option<String>, ServiceError> {
        let url = format!(
            "{}/reverse?format=jsonv2&lat={lat}&lon={lon}&zoom={}",
            self.base_url,
            zoom.min(18)
        );
        let body = self.get_json(&url)?;
        let v: serde_json::Value =
            serde_json::from_str(&body).map_err(|e| ServiceError::Parse(e.to_string()))?;
        Ok(v.get("display_name")
            .and_then(|d| d.as_str())
            .map(str::to_string))
    }
}

fn parse_search(body: &str) -> Result<Vec<Place>, ServiceError> {
    let items: Vec<NominatimItem> =
        serde_json::from_str(body).map_err(|e| ServiceError::Parse(e.to_string()))?;
    Ok(items
        .into_iter()
        .filter_map(|it| {
            let lat = it.lat.parse().ok()?;
            let lon = it.lon.parse().ok()?;
            let b: Vec<f64> = it
                .boundingbox
                .iter()
                .filter_map(|s| s.parse().ok())
                .collect();
            // Nominatim order: south, north, west, east
            let bbox = (b.len() == 4).then(|| [b[2], b[0], b[3], b[1]]);
            Some(Place {
                name: it.display_name,
                lat,
                lon,
                bbox,
                category: format!("{}/{}", it.class, it.kind),
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nominatim() {
        let body = r#"[{"place_id":1,"lat":"41.8933203","lon":"12.4829321","display_name":"Roma, Lazio, Italia",
            "boundingbox":["41.6","42.1","12.2","12.9"],"class":"boundary","type":"administrative"}]"#;
        let p = parse_search(body).unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].bbox, Some([12.2, 41.6, 12.9, 42.1]));
        assert_eq!(p[0].category, "boundary/administrative");
    }

    #[test]
    #[ignore]
    fn live_search() {
        let g = Geocoder::default();
        let r = g.search("Roma", 3).unwrap();
        assert!(!r.is_empty());
        assert!((r[0].lat - 41.9).abs() < 0.5);
    }
}
