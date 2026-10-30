//! DOM -> model conversion.

use crate::KmlError;
use crate::model::*;
use crate::xml::{self, Element};

pub fn parse_kml(src: &str) -> Result<Kml, KmlError> {
    let root = xml::parse(src)?;
    if root.local() != "kml" {
        // Some generators omit <kml>; accept a bare feature as root.
        if let Some(f) = read_feature(&root) {
            return Ok(Kml {
                root: f,
                root_attrs: Vec::new(),
                extra: Vec::new(),
            });
        }
        return Err(KmlError::NotKml(root.name.clone()));
    }
    let mut feature = None;
    let mut extra = Vec::new();
    for c in root.elements() {
        if feature.is_none()
            && let Some(f) = read_feature(c)
        {
            feature = Some(f);
            continue;
        }
        extra.push(c.clone());
    }
    let root_feature = feature.unwrap_or_else(|| Kml::new("").root);
    Ok(Kml {
        root: root_feature,
        root_attrs: root.attrs.clone(),
        extra,
    })
}

fn parse_bool(s: &str) -> bool {
    matches!(s.trim(), "1" | "true")
}

fn parse_f64(s: &str) -> Option<f64> {
    s.trim().parse().ok()
}

pub(crate) fn read_feature(e: &Element) -> Option<Feature> {
    if !matches!(e.prefix(), "" | "kml" | "gx") {
        return None;
    }
    let f = match e.local() {
        "Document" | "Folder" => {
            let kind = if e.local() == "Document" {
                ContainerKind::Document
            } else {
                ContainerKind::Folder
            };
            let mut children = Vec::new();
            let common = read_common(e, &mut |c| {
                if let Some(f) = read_feature(c) {
                    children.push(f);
                    true
                } else {
                    false
                }
            });
            Feature::Container(Container {
                kind,
                common,
                children,
            })
        }
        "Placemark" => {
            let mut geometry = None;
            let common = read_common(e, &mut |c| {
                if geometry.is_none()
                    && let Some(g) = read_geometry(c)
                {
                    geometry = Some(g);
                    return true;
                }
                false
            });
            Feature::Placemark(Placemark { common, geometry })
        }
        "GroundOverlay" => {
            let mut g = GroundOverlay::default();
            let common = read_common(e, &mut |c| {
                match (c.prefix(), c.local()) {
                    ("" | "kml", "color") => g.color = Color::from_kml(&c.text()),
                    ("" | "kml", "drawOrder") => g.draw_order = c.text().parse().unwrap_or(0),
                    ("" | "kml", "altitude") => g.altitude = parse_f64(&c.text()).unwrap_or(0.0),
                    (_, "altitudeMode") => g.altitude_mode = AltitudeMode::parse(&c.text()),
                    ("" | "kml", "Icon") => {
                        for ic in c.elements() {
                            if ic.is("href") {
                                g.href = Some(ic.text());
                            } else {
                                g.icon_extra.push(ic.clone());
                            }
                        }
                    }
                    ("" | "kml", "LatLonBox") => {
                        let v = |n: &str| c.child_text(n).and_then(|t| parse_f64(&t));
                        g.lat_lon_box = Some(LatLonBox {
                            north: v("north").unwrap_or(0.0),
                            south: v("south").unwrap_or(0.0),
                            east: v("east").unwrap_or(0.0),
                            west: v("west").unwrap_or(0.0),
                            rotation: v("rotation").unwrap_or(0.0),
                        });
                    }
                    _ => return false,
                }
                true
            });
            g.common = common;
            Feature::GroundOverlay(g)
        }
        "NetworkLink" | "ScreenOverlay" | "PhotoOverlay" | "Tour" => {
            let common = read_common(e, &mut |_| false);
            Feature::Raw {
                common,
                element: e.clone(),
            }
        }
        _ => return None,
    };
    Some(f)
}

/// Read the common feature fields; `specific` handles type-specific children
/// and returns `true` when it consumed one.
fn read_common(e: &Element, specific: &mut dyn FnMut(&Element) -> bool) -> Common {
    let mut c = Common {
        id: e.attr("id").map(str::to_string),
        ..Default::default()
    };
    for ch in e.elements() {
        let kml = matches!(ch.prefix(), "" | "kml");
        match ch.local() {
            "name" if kml => c.name = ch.text(),
            "visibility" if kml => c.visibility = parse_bool(&ch.text()),
            "open" if kml => c.open = parse_bool(&ch.text()),
            "description" if kml => c.description = Some(ch.text()),
            "Snippet" | "snippet" if kml => c.snippet = Some(ch.text()),
            "address" if kml => c.address = Some(ch.text()),
            "styleUrl" if kml => c.style_url = Some(ch.text()),
            "Style" if kml => c.styles.push(StyleSelector::Style(read_style(ch))),
            "StyleMap" if kml => c.styles.push(StyleSelector::StyleMap(read_style_map(ch))),
            "LookAt" | "Camera" if kml => c.view = Some(read_view(ch)),
            "TimeStamp" if kml => {
                c.time = Some(TimePrimitive::Stamp(
                    ch.child_text("when").unwrap_or_default(),
                ))
            }
            "TimeSpan" if kml => {
                c.time = Some(TimePrimitive::Span {
                    begin: ch.child_text("begin"),
                    end: ch.child_text("end"),
                })
            }
            "ExtendedData" if kml => c.extended_data = Some(read_extended(ch)),
            _ => {
                if !specific(ch) {
                    c.extra.push(ch.clone());
                }
            }
        }
    }
    c
}

fn read_extended(e: &Element) -> ExtendedData {
    let mut x = ExtendedData::default();
    for c in e.elements() {
        if c.is("Data") {
            x.data.push(DataItem {
                name: c.attr("name").unwrap_or_default().to_string(),
                display_name: c.child_text("displayName"),
                value: c.child_text("value").unwrap_or_default(),
            });
        } else {
            x.extra.push(c.clone());
        }
    }
    x
}

fn read_view(e: &Element) -> View {
    let v = |n: &str| e.child_text(n).and_then(|t| parse_f64(&t)).unwrap_or(0.0);
    View {
        kind: if e.local() == "Camera" {
            ViewKind::Camera
        } else {
            ViewKind::LookAt
        },
        lon: v("longitude"),
        lat: v("latitude"),
        alt: v("altitude"),
        heading: v("heading"),
        tilt: v("tilt"),
        range: v("range"),
        roll: v("roll"),
        altitude_mode: e
            .child_any_ns("altitudeMode")
            .map(|m| AltitudeMode::parse(&m.text()))
            .unwrap_or_default(),
    }
}

pub(crate) fn read_style(e: &Element) -> Style {
    let mut s = Style {
        id: e.attr("id").map(str::to_string),
        ..Default::default()
    };
    let color = |c: &Element| c.child_text("color").and_then(|t| Color::from_kml(&t));
    let scale = |c: &Element| c.child_text("scale").and_then(|t| t.trim().parse().ok());
    for c in e.elements() {
        match c.local() {
            "IconStyle" if c.is("IconStyle") => {
                let mut is = IconStyle {
                    color: color(c),
                    scale: scale(c),
                    heading: c.child_text("heading").and_then(|t| t.trim().parse().ok()),
                    ..Default::default()
                };
                for ic in c.elements() {
                    match ic.local() {
                        "color" | "scale" | "heading" => {}
                        "Icon" => is.href = ic.child_text("href"),
                        _ => is.extra.push(ic.clone()),
                    }
                }
                s.icon = Some(is);
            }
            "LabelStyle" if c.is("LabelStyle") => {
                s.label = Some(LabelStyle {
                    color: color(c),
                    scale: scale(c),
                })
            }
            "LineStyle" if c.is("LineStyle") => {
                s.line = Some(LineStyle {
                    color: color(c),
                    width: c.child_text("width").and_then(|t| t.trim().parse().ok()),
                })
            }
            "PolyStyle" if c.is("PolyStyle") => {
                s.poly = Some(PolyStyle {
                    color: color(c),
                    fill: c.child_text("fill").map(|t| parse_bool(&t)),
                    outline: c.child_text("outline").map(|t| parse_bool(&t)),
                })
            }
            _ => s.extra.push(c.clone()),
        }
    }
    s
}

fn read_style_map(e: &Element) -> StyleMap {
    let mut m = StyleMap {
        id: e.attr("id").map(str::to_string),
        pairs: Vec::new(),
    };
    for p in e.elements().filter(|p| p.is("Pair")) {
        let key = p.child_text("key").unwrap_or_else(|| "normal".into());
        if let Some(u) = p.child_text("styleUrl") {
            m.pairs.push((key, StyleRef::Url(u)));
        } else if let Some(st) = p.child("Style") {
            m.pairs.push((key, StyleRef::Inline(read_style(st))));
        }
    }
    m
}

/// Parse a KML `<coordinates>` string. Tolerates spaces around commas and missing altitude.
pub fn parse_coordinates(s: &str) -> Vec<Coord> {
    // Remove whitespace adjacent to commas so tuples are whitespace-separated.
    let mut norm = String::with_capacity(s.len());
    let mut pending_ws = false;
    for ch in s.chars() {
        if ch.is_whitespace() {
            pending_ws = true;
            continue;
        }
        if ch == ',' {
            pending_ws = false;
            norm.push(',');
            continue;
        }
        if pending_ws && !norm.is_empty() && !norm.ends_with(',') {
            norm.push(' ');
        }
        pending_ws = false;
        norm.push(ch);
    }
    norm.split(' ')
        .filter_map(|tuple| {
            let mut it = tuple.split(',').map(|v| v.parse::<f64>());
            let lon = it.next()?.ok()?;
            let lat = it.next()?.ok()?;
            let alt = it.next().and_then(|r| r.ok()).unwrap_or(0.0);
            (lon.is_finite() && lat.is_finite()).then_some(Coord::new(lon, lat, alt))
        })
        .collect()
}

fn read_line(e: &Element) -> LineString {
    LineString {
        coords: e
            .child_text("coordinates")
            .map(|t| parse_coordinates(&t))
            .unwrap_or_default(),
        altitude_mode: altitude_mode(e),
        extrude: e.child_text("extrude").is_some_and(|t| parse_bool(&t)),
        tessellate: e.child_text("tessellate").is_some_and(|t| parse_bool(&t)),
    }
}

fn altitude_mode(e: &Element) -> AltitudeMode {
    e.child_any_ns("altitudeMode")
        .map(|m| AltitudeMode::parse(&m.text()))
        .unwrap_or_default()
}

fn ring_coords(e: Option<&Element>) -> Vec<Coord> {
    e.and_then(|b| b.child("LinearRing"))
        .and_then(|r| r.child_text("coordinates"))
        .map(|t| parse_coordinates(&t))
        .unwrap_or_default()
}

pub(crate) fn read_geometry(e: &Element) -> Option<Geometry> {
    let g = match (e.prefix(), e.local()) {
        ("" | "kml", "Point") => {
            let coord = e
                .child_text("coordinates")
                .and_then(|t| parse_coordinates(&t).into_iter().next())
                .unwrap_or_default();
            Geometry::Point(Point {
                coord,
                altitude_mode: altitude_mode(e),
                extrude: e.child_text("extrude").is_some_and(|t| parse_bool(&t)),
            })
        }
        ("" | "kml", "LineString") => Geometry::LineString(read_line(e)),
        ("" | "kml", "LinearRing") => Geometry::LinearRing(read_line(e)),
        ("" | "kml", "Polygon") => Geometry::Polygon(Polygon {
            outer: ring_coords(e.child("outerBoundaryIs")),
            inner: e
                .elements()
                .filter(|c| c.is("innerBoundaryIs"))
                .map(|c| ring_coords(Some(c)))
                .collect(),
            altitude_mode: altitude_mode(e),
            extrude: e.child_text("extrude").is_some_and(|t| parse_bool(&t)),
            tessellate: e.child_text("tessellate").is_some_and(|t| parse_bool(&t)),
        }),
        ("" | "kml", "MultiGeometry") => {
            Geometry::MultiGeometry(e.elements().filter_map(read_geometry).collect())
        }
        ("gx", "Track") | ("gx", "MultiTrack") => {
            let mut coords = Vec::new();
            collect_track_coords(e, &mut coords);
            Geometry::Track {
                coords,
                altitude_mode: altitude_mode(e),
                raw: e.clone(),
            }
        }
        ("" | "kml", "Model") => Geometry::Raw(e.clone()),
        _ => return None,
    };
    Some(g)
}

fn collect_track_coords(e: &Element, out: &mut Vec<Coord>) {
    for c in e.elements() {
        if c.local() == "coord" {
            let v: Vec<f64> = c
                .text()
                .split_whitespace()
                .filter_map(|t| t.parse().ok())
                .collect();
            if v.len() >= 2 {
                out.push(Coord::new(v[0], v[1], v.get(2).copied().unwrap_or(0.0)));
            }
        } else if c.local() == "Track" {
            collect_track_coords(c, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinates_variants() {
        let c = parse_coordinates(" 12.5,41.9,10\n  9.19,45.46 ");
        assert_eq!(
            c,
            vec![Coord::new(12.5, 41.9, 10.0), Coord::new(9.19, 45.46, 0.0)]
        );
        let c = parse_coordinates("12.5, 41.9, 0 9.1 ,45.4");
        assert_eq!(c.len(), 2);
        assert_eq!(c[1].lat, 45.4);
    }
}
