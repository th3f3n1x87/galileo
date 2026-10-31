//! Conversion of KML features into renderable geometry, point marks and pick shapes.

use std::collections::HashMap;
use std::sync::Arc;

use galileo_core::ellipsoid::lla_to_ecef;
use galileo_core::geodesy;
use galileo_core::{DVec3, LatLon, TileId};
use galileo_kml::{AltitudeMode, Color, Coord, Feature, Geometry, GroundOverlay, ResolvedStyle};
use galileo_render::{GlobeVertex, OverlayBuilder, OverlayMesh, triangulate_polygon};

use crate::places::{FeatureRef, Layer};

pub fn rgba(c: Color) -> [u8; 4] {
    [c.r, c.g, c.b, c.a]
}

/// A placemark point drawn as icon + label with egui.
pub struct PointMark {
    pub fref: FeatureRef,
    pub world: DVec3,
    pub name: String,
    pub style: ResolvedStyle,
}

pub enum PickShape {
    Line(Vec<DVec3>),
    Polygon {
        outer: Vec<LatLon>,
        holes: Vec<Vec<LatLon>>,
    },
}

pub struct Pickable {
    pub fref: FeatureRef,
    pub shape: PickShape,
}

pub struct GroundSpec {
    pub fref: FeatureRef,
    pub overlay: GroundOverlay,
}

#[derive(Default)]
pub struct LayerGeometry {
    pub batches: Vec<Arc<OverlayMesh>>,
    pub points: Vec<PointMark>,
    pub picks: Vec<Pickable>,
    pub ground: Vec<GroundSpec>,
}

pub type HeightFn<'a> = &'a dyn Fn(LatLon) -> f64;

pub fn altitude(mode: AltitudeMode, alt: f64, ll: LatLon, height: HeightFn) -> f64 {
    match mode {
        AltitudeMode::ClampToGround | AltitudeMode::ClampToSeaFloor => height(ll),
        AltitudeMode::RelativeToGround | AltitudeMode::RelativeToSeaFloor => height(ll) + alt,
        AltitudeMode::Absolute => alt,
    }
}

fn ll(c: &Coord) -> LatLon {
    LatLon::new(c.lat, c.lon)
}

/// Densified world-space polyline following the altitude mode.
pub fn line_points(coords: &[Coord], mode: AltitudeMode, height: HeightFn) -> Vec<DVec3> {
    if coords.len() < 2 {
        return coords
            .iter()
            .map(|c| lla_to_ecef(c.lat, c.lon, altitude(mode, c.alt, ll(c), height)))
            .collect();
    }
    let total: f64 = coords
        .windows(2)
        .map(|w| geodesy::distance(ll(&w[0]), ll(&w[1])))
        .sum();
    let step = if mode.is_clamped() || mode == AltitudeMode::RelativeToGround {
        (total / 3000.0).clamp(30.0, 50_000.0)
    } else {
        50_000.0
    };
    let mut out = Vec::new();
    let mut tmp = Vec::new();
    for w in coords.windows(2) {
        tmp.clear();
        geodesy::densify_segment(ll(&w[0]), ll(&w[1]), step, &mut tmp);
        let n = tmp.len().max(1) as f64;
        for (i, p) in tmp.iter().enumerate() {
            let a = w[0].alt + (w[1].alt - w[0].alt) * (i as f64 / n);
            out.push(lla_to_ecef(p.lat, p.lon, altitude(mode, a, *p, height)));
        }
    }
    let last = coords.last().unwrap();
    out.push(lla_to_ecef(
        last.lat,
        last.lon,
        altitude(mode, last.alt, ll(last), height),
    ));
    out
}

struct Ctx<'a> {
    layer: &'a Layer,
    height: HeightFn<'a>,
    chunks: HashMap<TileId, OverlayBuilder>,
    out: LayerGeometry,
}

impl Ctx<'_> {
    fn builder(&mut self, at: LatLon) -> &mut OverlayBuilder {
        let key = TileId::from_latlon(at, 5);
        self.chunks.entry(key).or_default()
    }
}

/// Add a geometry (recursively) to `b`, plus pick shapes and point marks.
#[allow(clippy::too_many_arguments)]
pub fn add_geometry(
    g: &Geometry,
    style: &ResolvedStyle,
    name: &str,
    fref: &FeatureRef,
    height: HeightFn,
    b: &mut OverlayBuilder,
    points: &mut Vec<PointMark>,
    picks: &mut Vec<Pickable>,
    line_override: Option<([u8; 4], f32)>,
) {
    let (lcol, lw) = line_override.unwrap_or((rgba(style.line_color), style.line_width));
    match g {
        Geometry::Point(p) => {
            let llp = ll(&p.coord);
            let alt = altitude(p.altitude_mode, p.coord.alt, llp, height);
            let world = lla_to_ecef(llp.lat, llp.lon, alt);
            if p.extrude && !p.altitude_mode.is_clamped() {
                let ground = lla_to_ecef(llp.lat, llp.lon, height(llp));
                b.add_line(&[ground, world], lcol, lw.max(1.0));
            }
            if line_override.is_none() {
                points.push(PointMark {
                    fref: fref.clone(),
                    world,
                    name: name.to_string(),
                    style: style.clone(),
                });
            }
        }
        Geometry::LineString(l) | Geometry::LinearRing(l) => {
            let pts = line_points(&l.coords, l.altitude_mode, height);
            if line_override.is_some() || style.line_width > 0.0 {
                b.add_line(&pts, lcol, lw);
            }
            if l.extrude && !l.altitude_mode.is_clamped() && line_override.is_none() {
                add_walls(
                    &l.coords,
                    l.altitude_mode,
                    height,
                    rgba(style.poly_color),
                    b,
                );
            }
            if line_override.is_none() {
                picks.push(Pickable {
                    fref: fref.clone(),
                    shape: PickShape::Line(pts),
                });
            }
        }
        Geometry::Track {
            coords,
            altitude_mode,
            ..
        } => {
            let pts = line_points(coords, *altitude_mode, height);
            b.add_line(&pts, lcol, lw.max(2.0));
            if line_override.is_none() {
                picks.push(Pickable {
                    fref: fref.clone(),
                    shape: PickShape::Line(pts),
                });
            }
        }
        Geometry::Polygon(poly) => {
            if poly.outer.len() < 3 {
                return;
            }
            let mode = poly.altitude_mode;
            if line_override.is_none() && style.fill && style.poly_color.a > 0 {
                let outer: Vec<LatLon> = poly.outer.iter().map(ll).collect();
                let holes: Vec<Vec<LatLon>> = poly
                    .inner
                    .iter()
                    .map(|r| r.iter().map(ll).collect())
                    .collect();
                let (w, s, e, n) =
                    outer
                        .iter()
                        .fold((180.0f64, 90.0f64, -180.0f64, -90.0f64), |a, p| {
                            (
                                a.0.min(p.lon),
                                a.1.min(p.lat),
                                a.2.max(p.lon),
                                a.3.max(p.lat),
                            )
                        });
                let size = (e - w).max(n - s);
                let max_edge = if mode.is_clamped() || mode == AltitudeMode::RelativeToGround {
                    (size / 24.0).clamp(0.004, 2.0)
                } else {
                    2.0
                };
                let (verts, idx) = triangulate_polygon(&outer, &holes, max_edge);
                if mode.is_clamped() {
                    // Draped through the stencil buffer: the prism only has to enclose the
                    // terrain, including finer levels of detail that load later.
                    let (lo, hi) = verts.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
                        let h = height(*p);
                        (lo.min(h), hi.max(h))
                    });
                    let edge_m = max_edge * 111_000.0;
                    let margin = 3000.0 + edge_m * edge_m / (8.0 * 6_371_000.0) * 1.5;
                    b.add_ground_volume(
                        &verts,
                        &idx,
                        lo - margin,
                        hi + margin,
                        rgba(style.poly_color),
                    );
                } else {
                    let mean_alt =
                        poly.outer.iter().map(|c| c.alt).sum::<f64>() / poly.outer.len() as f64;
                    let pts: Vec<DVec3> = verts
                        .iter()
                        .map(|p| lla_to_ecef(p.lat, p.lon, altitude(mode, mean_alt, *p, height)))
                        .collect();
                    b.add_triangles(&pts, &idx, rgba(style.poly_color));
                }
                if poly.extrude && !mode.is_clamped() {
                    add_walls(&poly.outer, mode, height, rgba(style.poly_color), b);
                    for r in &poly.inner {
                        add_walls(r, mode, height, rgba(style.poly_color), b);
                    }
                }
            }
            if line_override.is_some() || style.outline {
                for ring in std::iter::once(&poly.outer).chain(poly.inner.iter()) {
                    let pts = line_points(ring, mode, height);
                    b.add_line(&pts, lcol, lw);
                }
            }
            if line_override.is_none() {
                picks.push(Pickable {
                    fref: fref.clone(),
                    shape: PickShape::Polygon {
                        outer: poly.outer.iter().map(ll).collect(),
                        holes: poly
                            .inner
                            .iter()
                            .map(|r| r.iter().map(ll).collect())
                            .collect(),
                    },
                });
            }
        }
        Geometry::MultiGeometry(gs) => {
            for g in gs {
                add_geometry(
                    g,
                    style,
                    name,
                    fref,
                    height,
                    b,
                    points,
                    picks,
                    line_override,
                );
            }
        }
        Geometry::Raw(_) => {}
    }
}

/// Vertical walls from the ground to the coordinates (KML `extrude`).
fn add_walls(
    coords: &[Coord],
    mode: AltitudeMode,
    height: HeightFn,
    color: [u8; 4],
    b: &mut OverlayBuilder,
) {
    let mut pts = Vec::with_capacity(coords.len() * 2);
    for c in coords {
        let p = ll(c);
        pts.push(lla_to_ecef(c.lat, c.lon, height(p)));
        pts.push(lla_to_ecef(c.lat, c.lon, altitude(mode, c.alt, p, height)));
    }
    let mut idx = Vec::new();
    for i in 0..coords.len().saturating_sub(1) as u32 {
        let (a, a2, c, c2) = (2 * i, 2 * i + 1, 2 * i + 2, 2 * i + 3);
        idx.extend_from_slice(&[a, c, a2, a2, c, c2]);
    }
    let mut wall = color;
    wall[3] = wall[3].max(60);
    b.add_triangles(&pts, &idx, wall);
}

fn first_coord(g: &Geometry) -> Option<LatLon> {
    let mut r = None;
    g.for_each_coord(&mut |c| {
        if r.is_none() {
            r = Some(ll(c));
        }
    });
    r
}

fn walk(ctx: &mut Ctx, f: &Feature, fref: FeatureRef) {
    if !f.common().visibility {
        return;
    }
    match f {
        Feature::Container(c) => {
            for (i, ch) in c.children.iter().enumerate() {
                walk(ctx, ch, fref.child(i));
            }
        }
        Feature::Placemark(p) => {
            let Some(g) = &p.geometry else { return };
            let Some(at) = first_coord(g) else { return };
            let style = ctx.layer.styles.resolve(&p.common, false);
            let height = ctx.height;
            let mut points = std::mem::take(&mut ctx.out.points);
            let mut picks = std::mem::take(&mut ctx.out.picks);
            let b = ctx.builder(at);
            add_geometry(
                g,
                &style,
                &p.common.name,
                &fref,
                height,
                b,
                &mut points,
                &mut picks,
                None,
            );
            ctx.out.points = points;
            ctx.out.picks = picks;
        }
        Feature::GroundOverlay(g) => {
            if g.href.is_some() && g.lat_lon_box.is_some() {
                ctx.out.ground.push(GroundSpec {
                    fref,
                    overlay: g.clone(),
                });
            }
        }
        Feature::Raw { .. } => {}
    }
}

pub fn build_layer(layer: &Layer, height: HeightFn) -> LayerGeometry {
    let mut ctx = Ctx {
        layer,
        height,
        chunks: HashMap::new(),
        out: LayerGeometry::default(),
    };
    walk(&mut ctx, &layer.file.kml.root, FeatureRef::root(layer.id));
    let chunks = std::mem::take(&mut ctx.chunks);
    let mut out = ctx.out;
    for (_, b) in chunks {
        if let Some(m) = b.finish() {
            out.batches.push(Arc::new(m));
        }
    }
    out
}

/// Highlight geometry (yellow outline) for the selected feature.
pub fn build_highlight(layer: &Layer, fref: &FeatureRef, height: HeightFn) -> Option<OverlayMesh> {
    let f = layer.file.kml.root.at_path(&fref.path)?;
    fn rec(
        f: &Feature,
        layer: &Layer,
        fref: &FeatureRef,
        height: HeightFn,
        b: &mut OverlayBuilder,
    ) {
        if let Feature::Placemark(p) = f
            && let Some(g) = &p.geometry
        {
            let style = layer.styles.resolve(&p.common, true);
            let w = style.line_width.max(1.0) + 3.0;
            let (mut pts, mut picks) = (Vec::new(), Vec::new());
            let hl = Some(([255, 220, 0, 230], w));
            add_geometry(g, &style, "", fref, height, b, &mut pts, &mut picks, hl);
        }
        for c in f.children() {
            rec(c, layer, fref, height, b);
        }
    }
    let mut b = OverlayBuilder::new();
    rec(f, layer, fref, height, &mut b);
    b.finish()
}

/// Draped mesh for a GroundOverlay's LatLonBox (rotation supported).
pub fn ground_overlay_mesh(
    g: &GroundOverlay,
    height: HeightFn,
) -> Option<(DVec3, Vec<GlobeVertex>, Vec<u32>)> {
    let bx = g.lat_lon_box?;
    let n = 24usize;
    let (cx, cy) = ((bx.east + bx.west) * 0.5, (bx.north + bx.south) * 0.5);
    let (sr, cr) = bx.rotation.to_radians().sin_cos();
    let mut pts = Vec::with_capacity((n + 1) * (n + 1));
    let mut uvs = Vec::with_capacity(pts.capacity());
    for j in 0..=n {
        let v = j as f64 / n as f64;
        for i in 0..=n {
            let u = i as f64 / n as f64;
            let lon = bx.west + (bx.east - bx.west) * u;
            let lat = bx.north + (bx.south - bx.north) * v;
            // Rotate counter-clockwise around the box center (in a locally scaled plane).
            let k = cy.to_radians().cos().max(0.05);
            let dx = (lon - cx) * k;
            let dy = lat - cy;
            let rlon = cx + (dx * cr - dy * sr) / k;
            let rlat = cy + dx * sr + dy * cr;
            let p = LatLon::new(rlat, rlon);
            let alt = match g.altitude_mode {
                AltitudeMode::Absolute => g.altitude,
                _ => {
                    height(p)
                        + if g.altitude_mode.is_clamped() {
                            0.0
                        } else {
                            g.altitude
                        }
                }
            };
            pts.push(lla_to_ecef(p.lat, p.lon, alt));
            uvs.push([u as f32, v as f32]);
        }
    }
    let origin = pts[pts.len() / 2];
    let verts = pts
        .iter()
        .zip(uvs)
        .map(|(p, uv)| GlobeVertex {
            pos: (*p - origin).as_vec3().to_array(),
            uv,
        })
        .collect();
    let mut idx = Vec::new();
    let row = (n + 1) as u32;
    for j in 0..n as u32 {
        for i in 0..n as u32 {
            let a = j * row + i;
            idx.extend_from_slice(&[a, a + row, a + 1, a + 1, a + row, a + row + 1]);
        }
    }
    Some((origin, verts, idx))
}

/// Point-in-polygon test in lat/lon (even-odd, with holes).
pub fn point_in_polygon(p: LatLon, outer: &[LatLon], holes: &[Vec<LatLon>]) -> bool {
    fn inside(p: LatLon, ring: &[LatLon]) -> bool {
        let mut c = false;
        let n = ring.len();
        let mut j = n.wrapping_sub(1);
        for i in 0..n {
            let (a, b) = (ring[i], ring[j]);
            if (a.lat > p.lat) != (b.lat > p.lat)
                && p.lon < (b.lon - a.lon) * (p.lat - a.lat) / (b.lat - a.lat) + a.lon
            {
                c = !c;
            }
            j = i;
        }
        c
    }
    inside(p, outer) && !holes.iter().any(|h| inside(p, h))
}
