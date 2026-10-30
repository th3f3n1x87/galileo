//! Tile source definitions (XYZ / TMS / WMTS-REST / quadkey URL templates).

use std::hash::{Hash, Hasher};

use galileo_core::TileId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LayerKind {
    /// Opaque base imagery.
    Imagery,
    /// Transparent imagery drawn above the base (labels, roads, borders).
    Overlay,
    /// Elevation encoded in RGB tiles.
    Terrain,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TerrainEncoding {
    /// `(R * 256 + G + B / 256) - 32768`
    #[default]
    Terrarium,
    /// `-10000 + (R * 65536 + G * 256 + B) * 0.1`
    MapboxRgb,
}

/// A user-configurable tile source.
///
/// URL placeholders: `{z} {x} {y}`, `{-y}` (TMS flipped row), `{s}` (subdomain),
/// `{key}` (API key), `{quadkey}` (Bing) and the WMTS aliases `{TileMatrix} {TileCol} {TileRow}`.
#[derive(Clone, Debug, PartialEq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct TileSource {
    pub id: String,
    pub name: String,
    pub kind: LayerKind,
    pub url: String,
    pub subdomains: Vec<String>,
    pub min_zoom: u8,
    pub max_zoom: u8,
    pub api_key: String,
    pub requires_key: bool,
    pub attribution: String,
    pub terrain_encoding: TerrainEncoding,
    pub builtin: bool,
}

impl Default for TileSource {
    fn default() -> Self {
        Self {
            id: "custom".into(),
            name: "Custom".into(),
            kind: LayerKind::Imagery,
            url: String::new(),
            subdomains: Vec::new(),
            min_zoom: 0,
            max_zoom: 19,
            api_key: String::new(),
            requires_key: false,
            attribution: String::new(),
            terrain_encoding: TerrainEncoding::Terrarium,
            builtin: false,
        }
    }
}

fn quadkey(t: TileId) -> String {
    let mut s = String::with_capacity(t.z as usize);
    for i in (1..=t.z).rev() {
        let mask = 1 << (i - 1);
        let mut d = b'0';
        if t.x & mask != 0 {
            d += 1;
        }
        if t.y & mask != 0 {
            d += 2;
        }
        s.push(d as char);
    }
    s
}

impl TileSource {
    pub fn url_for(&self, t: TileId) -> String {
        let n = TileId::count(t.z);
        let mut u = self.url.clone();
        let rep = |u: &mut String, k: &str, v: &str| {
            if u.contains(k) {
                *u = u.replace(k, v);
            }
        };
        let (z, x, y) = (t.z.to_string(), t.x.to_string(), t.y.to_string());
        rep(&mut u, "{z}", &z);
        rep(&mut u, "{x}", &x);
        rep(&mut u, "{y}", &y);
        rep(&mut u, "{-y}", &(n - 1 - t.y).to_string());
        rep(&mut u, "{TileMatrix}", &z);
        rep(&mut u, "{TileCol}", &x);
        rep(&mut u, "{TileRow}", &y);
        rep(&mut u, "{key}", &self.api_key);
        if u.contains("{quadkey}") {
            u = u.replace("{quadkey}", &quadkey(t));
        }
        if u.contains("{s}") {
            let s = if self.subdomains.is_empty() {
                String::new()
            } else {
                self.subdomains[((t.x + t.y) as usize) % self.subdomains.len()].clone()
            };
            u = u.replace("{s}", &s);
        }
        u
    }

    /// Stable identity of the source content; changes when the URL or key changes.
    pub fn content_hash(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.id.hash(&mut h);
        self.url.hash(&mut h);
        self.api_key.hash(&mut h);
        self.kind.hash(&mut h);
        self.terrain_encoding.hash(&mut h);
        h.finish()
    }

    pub fn usable(&self) -> bool {
        !self.url.is_empty() && (!self.requires_key || !self.api_key.trim().is_empty())
    }
}

/// Built-in sources. Free sources need no key; keyed ones are disabled until a key is set.
pub fn builtin_sources() -> Vec<TileSource> {
    let esri = |id: &str, name: &str, path: &str, kind: LayerKind, attribution: &str| TileSource {
        id: id.into(),
        name: name.into(),
        kind,
        url: format!(
            "https://server.arcgisonline.com/ArcGIS/rest/services/{path}/MapServer/tile/{{z}}/{{y}}/{{x}}"
        ),
        max_zoom: 19,
        attribution: attribution.into(),
        builtin: true,
        ..Default::default()
    };
    vec![
        esri(
            "esri-imagery",
            "Esri World Imagery",
            "World_Imagery",
            LayerKind::Imagery,
            "Imagery © Esri, Maxar, Earthstar Geographics, GIS User Community",
        ),
        TileSource {
            id: "osm".into(),
            name: "OpenStreetMap".into(),
            url: "https://tile.openstreetmap.org/{z}/{x}/{y}.png".into(),
            max_zoom: 19,
            attribution: "© OpenStreetMap contributors".into(),
            builtin: true,
            ..Default::default()
        },
        esri(
            "esri-street",
            "Esri World Street Map",
            "World_Street_Map",
            LayerKind::Imagery,
            "© Esri",
        ),
        esri(
            "esri-topo",
            "Esri World Topographic",
            "World_Topo_Map",
            LayerKind::Imagery,
            "© Esri",
        ),
        TileSource {
            id: "maptiler-satellite".into(),
            name: "MapTiler Satellite (API key)".into(),
            url: "https://api.maptiler.com/tiles/satellite-v2/{z}/{x}/{y}.jpg?key={key}".into(),
            max_zoom: 20,
            requires_key: true,
            attribution: "© MapTiler © OpenStreetMap contributors".into(),
            builtin: true,
            ..Default::default()
        },
        TileSource {
            id: "mapbox-satellite".into(),
            name: "Mapbox Satellite (API key)".into(),
            url: "https://api.mapbox.com/v4/mapbox.satellite/{z}/{x}/{y}.jpg90?access_token={key}"
                .into(),
            max_zoom: 19,
            requires_key: true,
            attribution: "© Mapbox © OpenStreetMap © Maxar".into(),
            builtin: true,
            ..Default::default()
        },
        esri(
            "esri-places",
            "Borders & Places",
            "Reference/World_Boundaries_and_Places",
            LayerKind::Overlay,
            "Labels © Esri",
        ),
        esri(
            "esri-transport",
            "Roads",
            "Reference/World_Transportation",
            LayerKind::Overlay,
            "Roads © Esri",
        ),
        TileSource {
            id: "aws-terrarium".into(),
            name: "AWS Terrain Tiles (Terrarium)".into(),
            kind: LayerKind::Terrain,
            url: "https://s3.amazonaws.com/elevation-tiles-prod/terrarium/{z}/{x}/{y}.png".into(),
            max_zoom: 15,
            attribution: "Terrain: Mapzen / AWS Terrain Tiles (SRTM, GMTED, ETOPO1)".into(),
            builtin: true,
            ..Default::default()
        },
        TileSource {
            id: "maptiler-terrain".into(),
            name: "MapTiler Terrain RGB (API key)".into(),
            kind: LayerKind::Terrain,
            url: "https://api.maptiler.com/tiles/terrain-rgb-v2/{z}/{x}/{y}.webp?key={key}".into(),
            max_zoom: 14,
            requires_key: true,
            attribution: "Terrain © MapTiler".into(),
            terrain_encoding: TerrainEncoding::MapboxRgb,
            builtin: true,
            ..Default::default()
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates() {
        let s = TileSource {
            url: "https://{s}.t/{z}/{x}/{-y}?k={key}&q={quadkey}".into(),
            subdomains: vec!["a".into(), "b".into()],
            api_key: "K".into(),
            ..Default::default()
        };
        assert_eq!(
            s.url_for(TileId::new(3, 1, 2)),
            "https://b.t/3/1/5?k=K&q=021"
        );
        let esri = &builtin_sources()[0];
        assert!(esri.url_for(TileId::new(2, 1, 3)).ends_with("/tile/2/3/1"));
    }
}
