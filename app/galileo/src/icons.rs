//! Placemark icon palette, hot spots and local icon files.

use std::path::{Path, PathBuf};

use eframe::egui::{Pos2, Rect, Vec2};
use galileo_kml::xml::Element;
use galileo_kml::{KmlFile, Style};

const BASE: &str = "http://maps.google.com/mapfiles/kml/";

/// Standard Google Earth icons (`(group, name)` under [`BASE`], `.png`), understood by every KML viewer.
pub const PALETTE: &[(&str, &[&str])] = &[
    (
        "Puntine",
        &[
            "pushpin/ylw-pushpin",
            "pushpin/red-pushpin",
            "pushpin/grn-pushpin",
            "pushpin/blue-pushpin",
            "pushpin/ltblu-pushpin",
            "pushpin/purple-pushpin",
            "pushpin/pink-pushpin",
            "pushpin/wht-pushpin",
        ],
    ),
    (
        "Segnalini",
        &[
            "paddle/red-circle",
            "paddle/orange-circle",
            "paddle/ylw-circle",
            "paddle/grn-circle",
            "paddle/ltblu-circle",
            "paddle/blu-circle",
            "paddle/purple-circle",
            "paddle/pink-circle",
            "paddle/wht-circle",
            "paddle/red-stars",
            "paddle/ylw-stars",
            "paddle/grn-stars",
            "paddle/blu-stars",
            "paddle/1",
            "paddle/2",
            "paddle/3",
            "paddle/A",
            "paddle/B",
            "paddle/C",
        ],
    ),
    (
        "Forme",
        &[
            "shapes/placemark_circle",
            "shapes/placemark_square",
            "shapes/star",
            "shapes/flag",
            "shapes/triangle",
            "shapes/square",
            "shapes/target",
            "shapes/cross-hairs",
            "shapes/open-diamond",
            "shapes/arrow",
            "shapes/caution",
            "shapes/forbidden",
            "shapes/info-i",
            "shapes/info_circle",
        ],
    ),
    (
        "Luoghi",
        &[
            "shapes/homegardenbusiness",
            "shapes/lodging",
            "shapes/dining",
            "shapes/coffee",
            "shapes/shopping",
            "shapes/convenience",
            "shapes/hospitals",
            "shapes/police",
            "shapes/firedept",
            "shapes/schools",
            "shapes/church",
            "shapes/museum",
            "shapes/movies",
            "shapes/post_office",
            "shapes/phone",
            "shapes/toilets",
            "shapes/wheel_chair_accessible",
            "shapes/euro",
            "shapes/camera",
            "shapes/man",
            "shapes/woman",
        ],
    ),
    (
        "Trasporti",
        &[
            "shapes/airports",
            "shapes/rail",
            "shapes/subway",
            "shapes/tram",
            "shapes/bus",
            "shapes/cabs",
            "shapes/ferry",
            "shapes/truck",
            "shapes/motorcycling",
            "shapes/cycling",
            "shapes/parking_lot",
            "shapes/gas_stations",
        ],
    ),
    (
        "Natura e sport",
        &[
            "shapes/mountains",
            "shapes/hiker",
            "shapes/trail",
            "shapes/campground",
            "shapes/picnic",
            "shapes/ranger_station",
            "shapes/water",
            "shapes/swimming",
            "shapes/sailing",
            "shapes/marina",
            "shapes/fishing",
            "shapes/ski",
            "shapes/golf",
            "shapes/horsebackriding",
            "shapes/play",
            "shapes/volcano",
            "shapes/earthquake",
            "shapes/sunny",
            "shapes/partly_cloudy",
            "shapes/rainy",
            "shapes/snowflake_simple",
        ],
    ),
];

pub fn url(name: &str) -> String {
    format!("{BASE}{name}.png")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Pushpin,
    Paddle,
    Other,
}

fn kind(href: &str) -> Kind {
    if href.contains("pushpin") {
        Kind::Pushpin
    } else if href.contains("/paddle/") {
        Kind::Paddle
    } else {
        Kind::Other
    }
}

/// Anchor of the icon as a fraction of its size from the top-left corner.
pub fn anchor(href: Option<&str>) -> Vec2 {
    match href.map(kind) {
        Some(Kind::Pushpin) => Vec2::new(0.31, 0.97),
        Some(Kind::Paddle) => Vec2::new(0.5, 0.98),
        _ => Vec2::new(0.5, 0.5),
    }
}

/// Screen size of an icon with the given KML scale.
pub fn icon_size(scale: f32) -> f32 {
    24.0 * scale.clamp(0.2, 4.0)
}

/// Screen rectangle of an icon anchored at `tip`. Without an href the built-in pin is drawn above the tip.
pub fn icon_rect(href: Option<&str>, scale: f32, tip: Pos2) -> Rect {
    let size = icon_size(scale);
    match href {
        Some(h) => Rect::from_min_size(tip - anchor(Some(h)) * size, Vec2::splat(size)),
        None => Rect::from_center_size(tip - Vec2::new(0.0, size * 0.55), Vec2::splat(size * 0.8)),
    }
}

/// `<hotSpot>` written for well-known icons so other viewers anchor them like Galileo does.
fn hotspot_element(href: &str) -> Option<Element> {
    let (x, y) = match kind(href) {
        Kind::Pushpin => ("20", "2"),
        Kind::Paddle => ("32", "1"),
        Kind::Other => return None,
    };
    let mut e = Element::new("hotSpot");
    e.attrs = vec![
        ("x".into(), x.into()),
        ("y".into(), y.into()),
        ("xunits".into(), "pixels".into()),
        ("yunits".into(), "pixels".into()),
    ];
    Some(e)
}

/// Extra `<IconStyle>` children for a new href: the old ones without `<hotSpot>`, plus the hot spot of the new icon.
pub fn icon_extra(old: &[Element], href: Option<&str>) -> Vec<Element> {
    let mut out: Vec<Element> = old.iter().filter(|e| !e.is("hotSpot")).cloned().collect();
    if let Some(e) = href.and_then(hotspot_element) {
        out.push(e);
    }
    out
}

fn fnv1a(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ *b as u64).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Copy a user image into the icon folder (named by content) and return its absolute path as href.
pub fn import_icon(icons_dir: &Path, src: &Path) -> std::io::Result<String> {
    let data = std::fs::read(src)?;
    image::load_from_memory(&data)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("png")
        .to_ascii_lowercase();
    std::fs::create_dir_all(icons_dir)?;
    let dst = icons_dir.join(format!("{:016x}.{ext}", fnv1a(&data)));
    if !dst.exists() {
        std::fs::write(&dst, &data)?;
    }
    Ok(dst.to_string_lossy().into_owned())
}

fn local_path(href: &str) -> Option<PathBuf> {
    let h = href.trim();
    let lower = h.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return None;
    }
    let p = PathBuf::from(
        h.strip_prefix("file:///")
            .or(h.strip_prefix("file://"))
            .unwrap_or(h),
    );
    p.is_absolute().then_some(p)
}

/// Embed icons referenced by absolute local paths into the KMZ resources (`files/...`) and rewrite their hrefs.
pub fn pack_local_icons(file: &mut KmlFile) {
    let mut resources = std::mem::take(&mut file.resources);
    file.kml.root.for_each_style_mut(&mut |st: &mut Style| {
        let Some(icon) = st.icon.as_mut() else {
            return;
        };
        let Some(path) = icon.href.as_deref().and_then(local_path) else {
            return;
        };
        let Ok(data) = std::fs::read(&path) else {
            return;
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "icon.png".into());
        let mut key = format!("files/{name}");
        let mut n = 1;
        while resources.get(&key).is_some_and(|d| *d != data) {
            key = format!("files/{n}-{name}");
            n += 1;
        }
        resources.insert(key.clone(), data);
        icon.href = Some(key);
    });
    file.resources = resources;
}

#[cfg(test)]
mod tests {
    use super::*;
    use galileo_kml::{Common, Feature, IconStyle, Kml, Placemark, StyleSelector};

    #[test]
    fn hotspot_replaced() {
        let old = vec![Element::new("hotSpot"), Element::new("gx:foo")];
        let e = icon_extra(&old, Some(&url("paddle/red-circle")));
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].name, "gx:foo");
        assert_eq!(e[1].attr("x"), Some("32"));
        assert_eq!(icon_extra(&old, Some(&url("shapes/star"))).len(), 1);
    }

    #[test]
    fn packs_local_icon() {
        let dir = std::env::temp_dir().join(format!("galileo-icons-{}", std::process::id()));
        let png = dir.join("src.png");
        std::fs::create_dir_all(&dir).unwrap();
        image::RgbaImage::new(2, 2).save(&png).unwrap();
        let href = import_icon(&dir.join("icons"), &png).unwrap();

        let mut common = Common::named("p");
        common.styles.push(StyleSelector::Style(Style {
            icon: Some(IconStyle {
                href: Some(href),
                ..Default::default()
            }),
            ..Default::default()
        }));
        let mut file = KmlFile::new(Kml::from_feature(Feature::Placemark(Placemark {
            common,
            geometry: None,
        })));
        pack_local_icons(&mut file);
        let key = file.resources.keys().next().unwrap().clone();
        assert!(key.starts_with("files/") && key.ends_with(".png"));
        let mut hrefs = Vec::new();
        file.kml
            .root
            .for_each_style_mut(&mut |s| hrefs.push(s.icon.as_ref().unwrap().href.clone()));
        assert_eq!(hrefs, vec![Some(key)]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
