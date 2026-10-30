//! KML 2.2 / KMZ support for Galileo.
//!
//! - [`parse_kml`] / [`write_kml`] convert between text and the typed [`model`].
//! - [`KmlFile`] adds KMZ packaging: the main document plus embedded resources (icons, overlays).
//! - Unknown elements are preserved verbatim, so import -> export does not lose data.

pub mod model;
pub mod read;
pub mod style;
pub mod write;
pub mod xml;

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::path::Path;

pub use model::*;
pub use read::{parse_coordinates, parse_kml};
pub use style::{ResolvedStyle, StyleIndex};
pub use write::{format_coordinates, write_kml};

#[derive(Debug, thiserror::Error)]
pub enum KmlError {
    #[error("XML error {0}")]
    Xml(String),
    #[error("document has no root element")]
    NoRoot,
    #[error("not a KML document (root element <{0}>)")]
    NotKml(String),
    #[error("KMZ archive error: {0}")]
    Zip(String),
    #[error("KMZ archive contains no .kml file")]
    NoKmlInKmz,
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// A KML document plus the resources packaged with it (from a KMZ).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KmlFile {
    pub kml: Kml,
    /// Archive-relative path (forward slashes) -> file bytes.
    pub resources: BTreeMap<String, Vec<u8>>,
}

impl KmlFile {
    pub fn new(kml: Kml) -> Self {
        Self {
            kml,
            resources: BTreeMap::new(),
        }
    }

    /// Read a `.kml` or `.kmz` (detected by content, not extension).
    pub fn read_bytes(bytes: &[u8]) -> Result<Self, KmlError> {
        if bytes.starts_with(b"PK") {
            Self::read_kmz(bytes)
        } else {
            Ok(Self::new(parse_kml(&decode_text(bytes))?))
        }
    }

    pub fn open(path: &Path) -> Result<Self, KmlError> {
        Self::read_bytes(&std::fs::read(path)?)
    }

    pub fn read_kmz(bytes: &[u8]) -> Result<Self, KmlError> {
        let zerr = |e: zip::result::ZipError| KmlError::Zip(e.to_string());
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(zerr)?;
        let mut resources = BTreeMap::new();
        let mut main: Option<(String, Vec<u8>)> = None;
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).map_err(zerr)?;
            if f.is_dir() {
                continue;
            }
            let name = String::from_utf8_lossy(f.name_raw()).replace('\\', "/");
            let mut data = Vec::with_capacity(f.size() as usize);
            f.read_to_end(&mut data)?;
            let is_kml = name.to_ascii_lowercase().ends_with(".kml");
            // The main document is doc.kml if present, otherwise the first root-level .kml.
            let better = match &main {
                None => is_kml,
                Some((m, _)) => {
                    is_kml
                        && (name.eq_ignore_ascii_case("doc.kml")
                            || (m.contains('/') && !name.contains('/')))
                        && !m.eq_ignore_ascii_case("doc.kml")
                }
            };
            if better {
                if let Some((n, d)) = main.take() {
                    resources.insert(n, d);
                }
                main = Some((name, data));
            } else {
                resources.insert(name, data);
            }
        }
        let (_, doc) = main.ok_or(KmlError::NoKmlInKmz)?;
        Ok(Self {
            kml: parse_kml(&decode_text(&doc))?,
            resources,
        })
    }

    pub fn to_kml_string(&self) -> String {
        write_kml(&self.kml)
    }

    pub fn to_kmz_bytes(&self) -> Result<Vec<u8>, KmlError> {
        let zerr = |e: zip::result::ZipError| KmlError::Zip(e.to_string());
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("doc.kml", opts).map_err(zerr)?;
        zip.write_all(self.to_kml_string().as_bytes())?;
        for (name, data) in &self.resources {
            // Already-compressed images are stored as-is.
            let stored = name.rsplit('.').next().is_some_and(|e| {
                matches!(
                    e.to_ascii_lowercase().as_str(),
                    "png" | "jpg" | "jpeg" | "gif" | "webp"
                )
            });
            let o = if stored {
                opts.compression_method(zip::CompressionMethod::Stored)
            } else {
                opts
            };
            zip.start_file(name.as_str(), o).map_err(zerr)?;
            zip.write_all(data)?;
        }
        Ok(zip.finish().map_err(zerr)?.into_inner())
    }

    /// Save as KMZ when the extension is `.kmz`, otherwise as plain KML.
    /// Embedded resources are only kept in KMZ output.
    pub fn save(&self, path: &Path) -> Result<(), KmlError> {
        let is_kmz = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("kmz"));
        let bytes = if is_kmz {
            self.to_kmz_bytes()?
        } else {
            self.to_kml_string().into_bytes()
        };
        // Write atomically so a crash never leaves a truncated file.
        let tmp = path.with_extension("tmp~");
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    /// Look up an embedded resource by href (relative path, case-insensitive fallback).
    pub fn resource(&self, href: &str) -> Option<&[u8]> {
        let h = href.trim().trim_start_matches("./").replace('\\', "/");
        self.resources.get(&h).map(Vec::as_slice).or_else(|| {
            self.resources
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(&h))
                .map(|(_, v)| v.as_slice())
        })
    }
}

/// Decode bytes as UTF-8 (BOM aware) or UTF-16 with BOM; falls back to lossy UTF-8.
fn decode_text(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    let utf16 = |le: bool, b: &[u8]| {
        let units: Vec<u16> = b
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| {
                if le {
                    u16::from_le_bytes([c[0], c[1]])
                } else {
                    u16::from_be_bytes([c[0], c[1]])
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(true, rest);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(false, rest);
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        // Legacy files declared as ISO-8859-1: map bytes to code points.
        Err(_) => bytes.iter().map(|&b| b as char).collect(),
    }
}
