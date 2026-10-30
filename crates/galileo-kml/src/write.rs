//! Model -> DOM -> text serialization.

use crate::model::*;
use crate::xml::{Element, Node};

const DEFAULT_NS: [(&str, &str); 4] = [
    ("xmlns", "http://www.opengis.net/kml/2.2"),
    ("xmlns:gx", "http://www.google.com/kml/ext/2.2"),
    ("xmlns:kml", "http://www.opengis.net/kml/2.2"),
    ("xmlns:atom", "http://www.w3.org/2005/Atom"),
];

pub fn write_kml(kml: &Kml) -> String {
    let mut root = Element::new("kml");
    for (k, v) in DEFAULT_NS {
        root.attrs.push((k.to_string(), v.to_string()));
    }
    for (k, v) in &kml.root_attrs {
        if !root.attrs.iter().any(|(rk, _)| rk == k) {
            root.attrs.push((k.clone(), v.clone()));
        }
    }
    for e in &kml.extra {
        if e.local() == "NetworkLinkControl" {
            root.push(e.clone());
        }
    }
    root.push(feature_element(&kml.root));
    for e in &kml.extra {
        if e.local() != "NetworkLinkControl" {
            root.push(e.clone());
        }
    }
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    root.write_to(&mut out, 0);
    out
}

pub fn fmt_num(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        // Shortest representation that round-trips, capped to ~1e-10 degrees.
        let s = format!("{:.10}", v);
        let s = s.trim_end_matches('0').trim_end_matches('.');
        let short = format!("{v}");
        if short.len() <= s.len() {
            short
        } else {
            s.to_string()
        }
    }
}

pub fn format_coordinates(coords: &[Coord]) -> String {
    let mut s = String::with_capacity(coords.len() * 28);
    for (i, c) in coords.iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        s.push_str(&fmt_num(c.lon));
        s.push(',');
        s.push_str(&fmt_num(c.lat));
        s.push(',');
        s.push_str(&fmt_num(c.alt));
    }
    s
}

fn text_el(name: &str, text: impl Into<String>) -> Element {
    Element::with_text(name, text)
}

fn rich_text(name: &str, text: &str) -> Element {
    let mut e = Element::new(name);
    if text.contains(['<', '>', '&']) {
        e.children.push(Node::CData(text.to_string()));
    } else {
        e.children.push(Node::Text(text.to_string()));
    }
    e
}

fn bool_str(b: bool) -> &'static str {
    if b { "1" } else { "0" }
}

fn push_altitude_mode(e: &mut Element, m: AltitudeMode) {
    if m == AltitudeMode::ClampToGround {
        return;
    }
    let tag = if m.is_gx() {
        "gx:altitudeMode"
    } else {
        "altitudeMode"
    };
    e.push(text_el(tag, m.as_str()));
}

fn push_common_head(e: &mut Element, c: &Common) {
    if let Some(id) = &c.id {
        e.attrs.push(("id".into(), id.clone()));
    }
    e.push(text_el("name", c.name.clone()));
    if !c.visibility {
        e.push(text_el("visibility", "0"));
    }
    if c.open {
        e.push(text_el("open", "1"));
    }
    if let Some(a) = &c.address {
        e.push(text_el("address", a.clone()));
    }
    if let Some(s) = &c.snippet {
        e.push(text_el("Snippet", s.clone()));
    }
    if let Some(d) = &c.description {
        e.push(rich_text("description", d));
    }
    if let Some(v) = &c.view {
        e.push(view_element(v));
    }
    match &c.time {
        Some(TimePrimitive::Stamp(w)) => {
            let mut t = Element::new("TimeStamp");
            t.push(text_el("when", w.clone()));
            e.push(t);
        }
        Some(TimePrimitive::Span { begin, end }) => {
            let mut t = Element::new("TimeSpan");
            if let Some(b) = begin {
                t.push(text_el("begin", b.clone()));
            }
            if let Some(en) = end {
                t.push(text_el("end", en.clone()));
            }
            e.push(t);
        }
        None => {}
    }
    if let Some(u) = &c.style_url {
        e.push(text_el("styleUrl", u.clone()));
    }
    for s in &c.styles {
        e.push(style_selector_element(s));
    }
    for x in &c.extra {
        e.push(x.clone());
    }
    if let Some(x) = &c.extended_data {
        let mut ed = Element::new("ExtendedData");
        for d in &x.data {
            let mut de = Element::new("Data");
            de.attrs.push(("name".into(), d.name.clone()));
            if let Some(dn) = &d.display_name {
                de.push(text_el("displayName", dn.clone()));
            }
            de.push(text_el("value", d.value.clone()));
            ed.push(de);
        }
        for e2 in &x.extra {
            ed.push(e2.clone());
        }
        e.push(ed);
    }
}

fn view_element(v: &View) -> Element {
    let mut e = Element::new(match v.kind {
        ViewKind::LookAt => "LookAt",
        ViewKind::Camera => "Camera",
    });
    e.push(text_el("longitude", fmt_num(v.lon)));
    e.push(text_el("latitude", fmt_num(v.lat)));
    e.push(text_el("altitude", fmt_num(v.alt)));
    e.push(text_el("heading", fmt_num(v.heading)));
    e.push(text_el("tilt", fmt_num(v.tilt)));
    match v.kind {
        ViewKind::LookAt => e.push(text_el("range", fmt_num(v.range))),
        ViewKind::Camera => e.push(text_el("roll", fmt_num(v.roll))),
    }
    push_altitude_mode(&mut e, v.altitude_mode);
    e
}

pub(crate) fn style_element(s: &Style) -> Element {
    let mut e = Element::new("Style");
    if let Some(id) = &s.id {
        e.attrs.push(("id".into(), id.clone()));
    }
    let push_color = |el: &mut Element, c: Option<Color>| {
        if let Some(c) = c {
            el.push(text_el("color", c.to_kml()));
        }
    };
    if let Some(i) = &s.icon {
        let mut ie = Element::new("IconStyle");
        push_color(&mut ie, i.color);
        if let Some(sc) = i.scale {
            ie.push(text_el("scale", fmt_num(sc as f64)));
        }
        if let Some(h) = i.heading {
            ie.push(text_el("heading", fmt_num(h as f64)));
        }
        if let Some(href) = &i.href {
            let mut icon = Element::new("Icon");
            icon.push(text_el("href", href.clone()));
            ie.push(icon);
        }
        for x in &i.extra {
            ie.push(x.clone());
        }
        e.push(ie);
    }
    if let Some(l) = &s.label {
        let mut le = Element::new("LabelStyle");
        push_color(&mut le, l.color);
        if let Some(sc) = l.scale {
            le.push(text_el("scale", fmt_num(sc as f64)));
        }
        e.push(le);
    }
    if let Some(l) = &s.line {
        let mut le = Element::new("LineStyle");
        push_color(&mut le, l.color);
        if let Some(w) = l.width {
            le.push(text_el("width", fmt_num(w as f64)));
        }
        e.push(le);
    }
    if let Some(p) = &s.poly {
        let mut pe = Element::new("PolyStyle");
        push_color(&mut pe, p.color);
        if let Some(f) = p.fill {
            pe.push(text_el("fill", bool_str(f)));
        }
        if let Some(o) = p.outline {
            pe.push(text_el("outline", bool_str(o)));
        }
        e.push(pe);
    }
    for x in &s.extra {
        e.push(x.clone());
    }
    e
}

fn style_selector_element(s: &StyleSelector) -> Element {
    match s {
        StyleSelector::Style(st) => style_element(st),
        StyleSelector::StyleMap(m) => {
            let mut e = Element::new("StyleMap");
            if let Some(id) = &m.id {
                e.attrs.push(("id".into(), id.clone()));
            }
            for (k, r) in &m.pairs {
                let mut p = Element::new("Pair");
                p.push(text_el("key", k.clone()));
                match r {
                    StyleRef::Url(u) => p.push(text_el("styleUrl", u.clone())),
                    StyleRef::Inline(st) => p.push(style_element(st)),
                }
                e.push(p);
            }
            e
        }
    }
}

fn line_element(name: &str, l: &LineString) -> Element {
    let mut e = Element::new(name);
    if l.extrude {
        e.push(text_el("extrude", "1"));
    }
    if l.tessellate {
        e.push(text_el("tessellate", "1"));
    }
    push_altitude_mode(&mut e, l.altitude_mode);
    e.push(text_el("coordinates", format_coordinates(&l.coords)));
    e
}

fn ring(name: &str, coords: &[Coord]) -> Element {
    let mut b = Element::new(name);
    let mut r = Element::new("LinearRing");
    r.push(text_el("coordinates", format_coordinates(coords)));
    b.push(r);
    b
}

pub(crate) fn geometry_element(g: &Geometry) -> Element {
    match g {
        Geometry::Point(p) => {
            let mut e = Element::new("Point");
            if p.extrude {
                e.push(text_el("extrude", "1"));
            }
            push_altitude_mode(&mut e, p.altitude_mode);
            e.push(text_el(
                "coordinates",
                format_coordinates(std::slice::from_ref(&p.coord)),
            ));
            e
        }
        Geometry::LineString(l) => line_element("LineString", l),
        Geometry::LinearRing(l) => line_element("LinearRing", l),
        Geometry::Polygon(p) => {
            let mut e = Element::new("Polygon");
            if p.extrude {
                e.push(text_el("extrude", "1"));
            }
            if p.tessellate {
                e.push(text_el("tessellate", "1"));
            }
            push_altitude_mode(&mut e, p.altitude_mode);
            e.push(ring("outerBoundaryIs", &p.outer));
            for inner in &p.inner {
                e.push(ring("innerBoundaryIs", inner));
            }
            e
        }
        Geometry::MultiGeometry(gs) => {
            let mut e = Element::new("MultiGeometry");
            for g in gs {
                e.push(geometry_element(g));
            }
            e
        }
        Geometry::Track { raw, .. } => raw.clone(),
        Geometry::Raw(raw) => raw.clone(),
    }
}

pub(crate) fn feature_element(f: &Feature) -> Element {
    match f {
        Feature::Container(c) => {
            let mut e = Element::new(match c.kind {
                ContainerKind::Document => "Document",
                ContainerKind::Folder => "Folder",
            });
            push_common_head(&mut e, &c.common);
            for ch in &c.children {
                e.push(feature_element(ch));
            }
            e
        }
        Feature::Placemark(p) => {
            let mut e = Element::new("Placemark");
            push_common_head(&mut e, &p.common);
            if let Some(g) = &p.geometry {
                e.push(geometry_element(g));
            }
            e
        }
        Feature::GroundOverlay(g) => {
            let mut e = Element::new("GroundOverlay");
            push_common_head(&mut e, &g.common);
            if let Some(c) = g.color {
                e.push(text_el("color", c.to_kml()));
            }
            if g.draw_order != 0 {
                e.push(text_el("drawOrder", g.draw_order.to_string()));
            }
            if g.href.is_some() || !g.icon_extra.is_empty() {
                let mut icon = Element::new("Icon");
                if let Some(h) = &g.href {
                    icon.push(text_el("href", h.clone()));
                }
                for x in &g.icon_extra {
                    icon.push(x.clone());
                }
                e.push(icon);
            }
            if g.altitude != 0.0 {
                e.push(text_el("altitude", fmt_num(g.altitude)));
            }
            push_altitude_mode(&mut e, g.altitude_mode);
            if let Some(b) = &g.lat_lon_box {
                let mut be = Element::new("LatLonBox");
                be.push(text_el("north", fmt_num(b.north)));
                be.push(text_el("south", fmt_num(b.south)));
                be.push(text_el("east", fmt_num(b.east)));
                be.push(text_el("west", fmt_num(b.west)));
                if b.rotation != 0.0 {
                    be.push(text_el("rotation", fmt_num(b.rotation)));
                }
                e.push(be);
            }
            e
        }
        Feature::Raw { common, element } => {
            // Write back the original element, updating the editable name/visibility.
            let mut e = element.clone();
            for n in e.children.iter_mut() {
                if let Node::Element(ch) = n {
                    if ch.is("name") {
                        *ch = text_el("name", common.name.clone());
                    } else if ch.is("visibility") {
                        *ch = text_el("visibility", bool_str(common.visibility));
                    }
                }
            }
            e
        }
    }
}
