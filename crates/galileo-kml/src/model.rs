//! Typed KML 2.2 data model.

use crate::xml::Element;

/// RGBA color. KML stores colors as `aabbggrr` hex.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const WHITE: Color = Color::rgba(255, 255, 255, 255);
    pub const YELLOW: Color = Color::rgba(255, 255, 0, 255);

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Parse KML `aabbggrr` (tolerates a leading `#` and 6-digit `bbggrr`).
    pub fn from_kml(s: &str) -> Option<Color> {
        let s = s.trim().trim_start_matches('#').trim_start_matches("0x");
        let v = u32::from_str_radix(s, 16).ok()?;
        match s.len() {
            8 => Some(Color {
                a: (v >> 24) as u8,
                b: (v >> 16) as u8,
                g: (v >> 8) as u8,
                r: v as u8,
            }),
            6 => Some(Color {
                a: 255,
                b: (v >> 16) as u8,
                g: (v >> 8) as u8,
                r: v as u8,
            }),
            _ => None,
        }
    }

    pub fn to_kml(self) -> String {
        format!("{:02x}{:02x}{:02x}{:02x}", self.a, self.b, self.g, self.r)
    }

    /// KML `colorMode`-free multiply used to tint icons.
    pub fn multiply(self, o: Color) -> Color {
        let m = |a: u8, b: u8| ((a as u16 * b as u16) / 255) as u8;
        Color {
            r: m(self.r, o.r),
            g: m(self.g, o.g),
            b: m(self.b, o.b),
            a: m(self.a, o.a),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Coord {
    pub lon: f64,
    pub lat: f64,
    pub alt: f64,
}

impl Coord {
    pub const fn new(lon: f64, lat: f64, alt: f64) -> Self {
        Self { lon, lat, alt }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AltitudeMode {
    #[default]
    ClampToGround,
    RelativeToGround,
    Absolute,
    ClampToSeaFloor,
    RelativeToSeaFloor,
}

impl AltitudeMode {
    pub fn parse(s: &str) -> Self {
        match s.trim() {
            "relativeToGround" => Self::RelativeToGround,
            "absolute" => Self::Absolute,
            "clampToSeaFloor" => Self::ClampToSeaFloor,
            "relativeToSeaFloor" => Self::RelativeToSeaFloor,
            _ => Self::ClampToGround,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ClampToGround => "clampToGround",
            Self::RelativeToGround => "relativeToGround",
            Self::Absolute => "absolute",
            Self::ClampToSeaFloor => "clampToSeaFloor",
            Self::RelativeToSeaFloor => "relativeToSeaFloor",
        }
    }

    /// `gx:` extension modes are written with the `gx:altitudeMode` tag.
    pub fn is_gx(self) -> bool {
        matches!(self, Self::ClampToSeaFloor | Self::RelativeToSeaFloor)
    }

    pub fn is_clamped(self) -> bool {
        matches!(self, Self::ClampToGround | Self::ClampToSeaFloor)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Point {
    pub coord: Coord,
    pub altitude_mode: AltitudeMode,
    pub extrude: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineString {
    pub coords: Vec<Coord>,
    pub altitude_mode: AltitudeMode,
    pub extrude: bool,
    pub tessellate: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Polygon {
    pub outer: Vec<Coord>,
    pub inner: Vec<Vec<Coord>>,
    pub altitude_mode: AltitudeMode,
    pub extrude: bool,
    pub tessellate: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Geometry {
    Point(Point),
    LineString(LineString),
    LinearRing(LineString),
    Polygon(Polygon),
    MultiGeometry(Vec<Geometry>),
    /// `gx:Track` / `gx:MultiTrack`: kept verbatim, with the coordinates extracted for display.
    Track {
        coords: Vec<Coord>,
        altitude_mode: AltitudeMode,
        raw: Element,
    },
    /// Unsupported geometry (e.g. `Model`), preserved verbatim.
    Raw(Element),
}

impl Geometry {
    /// Visit every coordinate (used for bounding boxes and fly-to).
    pub fn for_each_coord(&self, f: &mut dyn FnMut(&Coord)) {
        match self {
            Geometry::Point(p) => f(&p.coord),
            Geometry::LineString(l) | Geometry::LinearRing(l) => l.coords.iter().for_each(f),
            Geometry::Polygon(p) => {
                p.outer.iter().for_each(&mut *f);
                p.inner.iter().flatten().for_each(f);
            }
            Geometry::MultiGeometry(g) => g.iter().for_each(|g| g.for_each_coord(f)),
            Geometry::Track { coords, .. } => coords.iter().for_each(f),
            Geometry::Raw(_) => {}
        }
    }

    pub fn kind_name(&self) -> &'static str {
        match self {
            Geometry::Point(_) => "Point",
            Geometry::LineString(_) => "LineString",
            Geometry::LinearRing(_) => "LinearRing",
            Geometry::Polygon(_) => "Polygon",
            Geometry::MultiGeometry(_) => "MultiGeometry",
            Geometry::Track { .. } => "Track",
            Geometry::Raw(_) => "Other",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct IconStyle {
    pub color: Option<Color>,
    pub scale: Option<f32>,
    pub heading: Option<f32>,
    pub href: Option<String>,
    /// `<hotSpot>` and other children, preserved.
    pub extra: Vec<Element>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LabelStyle {
    pub color: Option<Color>,
    pub scale: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineStyle {
    pub color: Option<Color>,
    pub width: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PolyStyle {
    pub color: Option<Color>,
    pub fill: Option<bool>,
    pub outline: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Style {
    pub id: Option<String>,
    pub icon: Option<IconStyle>,
    pub label: Option<LabelStyle>,
    pub line: Option<LineStyle>,
    pub poly: Option<PolyStyle>,
    /// `BalloonStyle`, `ListStyle`, ... preserved verbatim.
    pub extra: Vec<Element>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StyleRef {
    Url(String),
    Inline(Style),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StyleMap {
    pub id: Option<String>,
    /// `(key, style)` pairs; key is `normal` or `highlight`.
    pub pairs: Vec<(String, StyleRef)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StyleSelector {
    Style(Style),
    StyleMap(StyleMap),
}

impl StyleSelector {
    pub fn id(&self) -> Option<&str> {
        match self {
            StyleSelector::Style(s) => s.id.as_deref(),
            StyleSelector::StyleMap(m) => m.id.as_deref(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewKind {
    #[default]
    LookAt,
    Camera,
}

/// `<LookAt>` or `<Camera>`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub kind: ViewKind,
    pub lon: f64,
    pub lat: f64,
    pub alt: f64,
    pub heading: f64,
    pub tilt: f64,
    /// LookAt range (meters); unused for Camera.
    pub range: f64,
    /// Camera roll; unused for LookAt.
    pub roll: f64,
    pub altitude_mode: AltitudeMode,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TimePrimitive {
    Stamp(String),
    Span {
        begin: Option<String>,
        end: Option<String>,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DataItem {
    pub name: String,
    pub display_name: Option<String>,
    pub value: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExtendedData {
    pub data: Vec<DataItem>,
    /// `SchemaData` and foreign-namespace children, preserved verbatim.
    pub extra: Vec<Element>,
}

/// Fields shared by all KML features.
#[derive(Clone, Debug, PartialEq)]
pub struct Common {
    pub id: Option<String>,
    pub name: String,
    pub visibility: bool,
    pub open: bool,
    pub description: Option<String>,
    pub snippet: Option<String>,
    pub address: Option<String>,
    pub view: Option<View>,
    pub time: Option<TimePrimitive>,
    pub style_url: Option<String>,
    /// Inline styles (for Placemarks) or shared styles (for Documents).
    pub styles: Vec<StyleSelector>,
    pub extended_data: Option<ExtendedData>,
    /// Unrecognized children (Region, atom:*, gx:balloonVisibility, Schema, ...), preserved verbatim.
    pub extra: Vec<Element>,
}

impl Default for Common {
    fn default() -> Self {
        Self {
            id: None,
            name: String::new(),
            visibility: true,
            open: false,
            description: None,
            snippet: None,
            address: None,
            view: None,
            time: None,
            style_url: None,
            styles: Vec::new(),
            extended_data: None,
            extra: Vec::new(),
        }
    }
}

impl Common {
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Default::default()
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ContainerKind {
    #[default]
    Document,
    Folder,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Container {
    pub kind: ContainerKind,
    pub common: Common,
    pub children: Vec<Feature>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Placemark {
    pub common: Common,
    pub geometry: Option<Geometry>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LatLonBox {
    pub north: f64,
    pub south: f64,
    pub east: f64,
    pub west: f64,
    pub rotation: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GroundOverlay {
    pub common: Common,
    pub color: Option<Color>,
    pub draw_order: i32,
    pub href: Option<String>,
    pub altitude: f64,
    pub altitude_mode: AltitudeMode,
    pub lat_lon_box: Option<LatLonBox>,
    /// Extra `<Icon>` children (refreshMode, viewFormat, ...) and `gx:LatLonQuad`.
    pub icon_extra: Vec<Element>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Feature {
    Container(Container),
    Placemark(Placemark),
    GroundOverlay(GroundOverlay),
    /// NetworkLink, ScreenOverlay, PhotoOverlay, gx:Tour, ...: shown in the tree, preserved verbatim.
    Raw {
        common: Common,
        element: Element,
    },
}

impl Feature {
    pub fn common(&self) -> &Common {
        match self {
            Feature::Container(c) => &c.common,
            Feature::Placemark(p) => &p.common,
            Feature::GroundOverlay(g) => &g.common,
            Feature::Raw { common, .. } => common,
        }
    }

    pub fn common_mut(&mut self) -> &mut Common {
        match self {
            Feature::Container(c) => &mut c.common,
            Feature::Placemark(p) => &mut p.common,
            Feature::GroundOverlay(g) => &mut g.common,
            Feature::Raw { common, .. } => common,
        }
    }

    pub fn name(&self) -> &str {
        &self.common().name
    }

    pub fn children(&self) -> &[Feature] {
        match self {
            Feature::Container(c) => &c.children,
            _ => &[],
        }
    }

    pub fn kind_name(&self) -> &str {
        match self {
            Feature::Container(c) => match c.kind {
                ContainerKind::Document => "Document",
                ContainerKind::Folder => "Folder",
            },
            Feature::Placemark(_) => "Placemark",
            Feature::GroundOverlay(_) => "GroundOverlay",
            Feature::Raw { element, .. } => element.local(),
        }
    }

    /// Feature at a child-index path below this one.
    pub fn at_path(&self, path: &[usize]) -> Option<&Feature> {
        let mut f = self;
        for &i in path {
            f = f.children().get(i)?;
        }
        Some(f)
    }

    pub fn at_path_mut(&mut self, path: &[usize]) -> Option<&mut Feature> {
        let mut f = self;
        for &i in path {
            f = match f {
                Feature::Container(c) => c.children.get_mut(i)?,
                _ => return None,
            };
        }
        Some(f)
    }

    /// Visit every feature with its path (depth first, self included with an empty path).
    pub fn walk(&self, f: &mut dyn FnMut(&[usize], &Feature)) {
        fn rec(feat: &Feature, path: &mut Vec<usize>, f: &mut dyn FnMut(&[usize], &Feature)) {
            f(path, feat);
            for (i, c) in feat.children().iter().enumerate() {
                path.push(i);
                rec(c, path, f);
                path.pop();
            }
        }
        rec(self, &mut Vec::new(), f);
    }

    /// Visit every style defined on this feature or below it, including inline StyleMap pairs.
    pub fn for_each_style_mut(&mut self, f: &mut dyn FnMut(&mut Style)) {
        for s in self.common_mut().styles.iter_mut() {
            match s {
                StyleSelector::Style(st) => f(st),
                StyleSelector::StyleMap(m) => {
                    for (_, r) in m.pairs.iter_mut() {
                        if let StyleRef::Inline(st) = r {
                            f(st);
                        }
                    }
                }
            }
        }
        if let Feature::Container(c) = self {
            for ch in c.children.iter_mut() {
                ch.for_each_style_mut(f);
            }
        }
    }

    /// Visit every coordinate of every geometry below this feature.
    pub fn for_each_coord(&self, f: &mut dyn FnMut(&Coord)) {
        match self {
            Feature::Container(c) => c.children.iter().for_each(|ch| ch.for_each_coord(f)),
            Feature::Placemark(p) => {
                if let Some(g) = &p.geometry {
                    g.for_each_coord(f)
                }
            }
            Feature::GroundOverlay(g) => {
                if let Some(b) = &g.lat_lon_box {
                    f(&Coord::new(b.west, b.south, 0.0));
                    f(&Coord::new(b.east, b.north, 0.0));
                }
            }
            Feature::Raw { .. } => {}
        }
    }

    /// Bounding box (west, south, east, north) of all coordinates.
    pub fn bbox(&self) -> Option<[f64; 4]> {
        let mut bb: Option<[f64; 4]> = None;
        self.for_each_coord(&mut |c| {
            let b = bb.get_or_insert([c.lon, c.lat, c.lon, c.lat]);
            b[0] = b[0].min(c.lon);
            b[1] = b[1].min(c.lat);
            b[2] = b[2].max(c.lon);
            b[3] = b[3].max(c.lat);
        });
        bb
    }
}

/// A parsed `.kml` document.
#[derive(Clone, Debug, PartialEq)]
pub struct Kml {
    /// Root feature (normally a Document).
    pub root: Feature,
    /// Attributes of the `<kml>` element (namespace declarations).
    pub root_attrs: Vec<(String, String)>,
    /// Other children of `<kml>` such as `NetworkLinkControl`.
    pub extra: Vec<Element>,
}

impl Default for Kml {
    fn default() -> Self {
        Self::new("Untitled")
    }
}

impl Kml {
    pub fn new(name: &str) -> Self {
        Self {
            root: Feature::Container(Container {
                kind: ContainerKind::Document,
                common: Common::named(name),
                children: Vec::new(),
            }),
            root_attrs: Vec::new(),
            extra: Vec::new(),
        }
    }

    /// Wrap a feature as a standalone document (used to export a single place).
    pub fn from_feature(feature: Feature) -> Self {
        let mut k = Self::new("");
        k.root = match feature {
            Feature::Container(c) if c.kind == ContainerKind::Document => Feature::Container(c),
            other => {
                let name = other.name().to_string();
                Feature::Container(Container {
                    kind: ContainerKind::Document,
                    common: Common::named(name),
                    children: vec![other],
                })
            }
        };
        k
    }
}
