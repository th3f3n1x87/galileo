//! Style resolution: shared styles, StyleMaps and inline overrides into a flat style.

use std::collections::HashMap;

use crate::model::*;

/// Fully resolved style with defaults applied (matches Google Earth defaults).
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedStyle {
    pub icon_color: Color,
    pub icon_scale: f32,
    pub icon_heading: f32,
    pub icon_href: Option<String>,
    pub label_color: Color,
    pub label_scale: f32,
    pub line_color: Color,
    pub line_width: f32,
    pub poly_color: Color,
    pub fill: bool,
    pub outline: bool,
}

impl Default for ResolvedStyle {
    fn default() -> Self {
        Self {
            icon_color: Color::WHITE,
            icon_scale: 1.0,
            icon_heading: 0.0,
            icon_href: None,
            label_color: Color::WHITE,
            label_scale: 1.0,
            line_color: Color::WHITE,
            line_width: 1.0,
            poly_color: Color::WHITE,
            fill: true,
            outline: true,
        }
    }
}

impl ResolvedStyle {
    fn apply(&mut self, s: &Style) {
        if let Some(i) = &s.icon {
            if let Some(c) = i.color {
                self.icon_color = c;
            }
            if let Some(v) = i.scale {
                self.icon_scale = v;
            }
            if let Some(v) = i.heading {
                self.icon_heading = v;
            }
            if i.href.is_some() {
                self.icon_href = i.href.clone();
            }
        }
        if let Some(l) = &s.label {
            if let Some(c) = l.color {
                self.label_color = c;
            }
            if let Some(v) = l.scale {
                self.label_scale = v;
            }
        }
        if let Some(l) = &s.line {
            if let Some(c) = l.color {
                self.line_color = c;
            }
            if let Some(v) = l.width {
                self.line_width = v;
            }
        }
        if let Some(p) = &s.poly {
            if let Some(c) = p.color {
                self.poly_color = c;
            }
            if let Some(v) = p.fill {
                self.fill = v;
            }
            if let Some(v) = p.outline {
                self.outline = v;
            }
        }
    }
}

/// Index of all shared styles in a document, keyed by id.
#[derive(Clone, Debug, Default)]
pub struct StyleIndex {
    styles: HashMap<String, StyleSelector>,
}

impl StyleIndex {
    pub fn build(root: &Feature) -> Self {
        let mut styles = HashMap::new();
        root.walk(&mut |_, f| {
            for s in &f.common().styles {
                if let Some(id) = s.id() {
                    styles.entry(id.to_string()).or_insert_with(|| s.clone());
                }
            }
        });
        Self { styles }
    }

    pub fn get(&self, id: &str) -> Option<&StyleSelector> {
        self.styles.get(id)
    }

    pub fn all(&self) -> impl Iterator<Item = &StyleSelector> {
        self.styles.values()
    }

    fn apply_url(&self, out: &mut ResolvedStyle, url: &str, highlight: bool, depth: u8) {
        if depth > 8 {
            return;
        }
        // Only local references ("#id") are resolved; external "file.kml#id" are ignored.
        let Some(id) = url.trim().strip_prefix('#') else {
            return;
        };
        match self.styles.get(id) {
            Some(StyleSelector::Style(s)) => out.apply(s),
            Some(StyleSelector::StyleMap(m)) => self.apply_map(out, m, highlight, depth),
            None => {}
        }
    }

    fn apply_map(&self, out: &mut ResolvedStyle, m: &StyleMap, highlight: bool, depth: u8) {
        let key = if highlight { "highlight" } else { "normal" };
        let pair = m.pairs.iter().find(|(k, _)| k == key).or(m.pairs.first());
        match pair.map(|(_, r)| r) {
            Some(StyleRef::Url(u)) => self.apply_url(out, u, highlight, depth + 1),
            Some(StyleRef::Inline(s)) => out.apply(s),
            None => {}
        }
    }

    /// Resolve the effective style of a feature.
    pub fn resolve(&self, common: &Common, highlight: bool) -> ResolvedStyle {
        let mut out = ResolvedStyle::default();
        if let Some(u) = &common.style_url {
            self.apply_url(&mut out, u, highlight, 0);
        }
        for s in &common.styles {
            match s {
                StyleSelector::Style(st) => out.apply(st),
                StyleSelector::StyleMap(m) => self.apply_map(&mut out, m, highlight, 0),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_stylemap() {
        let src = r##"<kml><Document>
            <Style id="n"><LineStyle><color>ff0000ff</color><width>3</width></LineStyle></Style>
            <Style id="h"><LineStyle><width>6</width></LineStyle></Style>
            <StyleMap id="m"><Pair><key>normal</key><styleUrl>#n</styleUrl></Pair>
              <Pair><key>highlight</key><styleUrl>#h</styleUrl></Pair></StyleMap>
            <Placemark><styleUrl>#m</styleUrl><Style><PolyStyle><fill>0</fill></PolyStyle></Style>
              <LineString><coordinates>0,0 1,1</coordinates></LineString></Placemark>
        </Document></kml>"##;
        let kml = crate::parse_kml(src).unwrap();
        let idx = StyleIndex::build(&kml.root);
        let pm = kml.root.at_path(&[0]).unwrap();
        let s = idx.resolve(pm.common(), false);
        assert_eq!(s.line_color, Color::rgba(255, 0, 0, 255));
        assert_eq!(s.line_width, 3.0);
        assert!(!s.fill);
        assert_eq!(idx.resolve(pm.common(), true).line_width, 6.0);
    }
}
