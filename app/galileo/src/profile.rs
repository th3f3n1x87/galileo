//! Elevation profile of paths: terrain sampled from DEM tiles, statistics and the chart panel.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use galileo_core::coords::{Units, format_altitude, format_distance};
use galileo_core::{LatLon, TileId, geodesy};
use galileo_kml::{AltitudeMode, Coord};
use galileo_tiles::{Heightmap, Http, TileSource, decode::decode_heightmap};

/// Samples along the path.
const SAMPLES: usize = 800;
/// Most DEM tiles downloaded for one profile (the zoom level is lowered to fit).
const MAX_TILES: usize = 96;
const MAX_ZOOM: u8 = 15;

pub struct Profile {
    pub name: String,
    pub points: Vec<LatLon>,
    /// Distance from the start (m) of each sample.
    pub dist: Vec<f64>,
    /// Terrain elevation (m).
    pub ground: Vec<f64>,
    /// Altitude of the path itself when it is not clamped to the ground.
    pub path: Option<Vec<f64>>,
    /// DEM zoom level used (for the "accuracy" hint).
    pub zoom: u8,
}

/// Evenly spaced samples along a polyline: positions and cumulative distances.
fn resample(coords: &[LatLon], n: usize) -> (Vec<LatLon>, Vec<f64>, Vec<(usize, f64)>) {
    let seg: Vec<f64> = coords
        .windows(2)
        .map(|w| geodesy::distance(w[0], w[1]))
        .collect();
    let total: f64 = seg.iter().sum();
    let mut pts = Vec::with_capacity(n);
    let mut dist = Vec::with_capacity(n);
    // (segment index, fraction) of each sample, to interpolate vertex altitudes.
    let mut at = Vec::with_capacity(n);
    let mut i = 0;
    let mut start = 0.0;
    for k in 0..n {
        let d = total * k as f64 / (n - 1) as f64;
        while i + 1 < seg.len() && start + seg[i] < d {
            start += seg[i];
            i += 1;
        }
        let along = (d - start).clamp(0.0, seg[i]);
        let (_, az, _) = geodesy::inverse(coords[i], coords[i + 1]);
        let p = if seg[i] > 0.0 {
            geodesy::direct(coords[i], az, along)
        } else {
            coords[i]
        };
        pts.push(p);
        dist.push(d);
        at.push((i, if seg[i] > 0.0 { along / seg[i] } else { 0.0 }));
    }
    (pts, dist, at)
}

/// Download the DEM tiles under the path and sample the terrain. Runs on a worker thread.
pub fn compute(
    http: &Http,
    src: &TileSource,
    name: String,
    coords: &[Coord],
    mode: AltitudeMode,
) -> Result<Profile, String> {
    let ll: Vec<LatLon> = coords.iter().map(|c| LatLon::new(c.lat, c.lon)).collect();
    if ll.len() < 2 {
        return Err("servono almeno due punti".into());
    }
    let (points, dist, at) = resample(&ll, SAMPLES);
    let total = *dist.last().unwrap();
    if total <= 0.0 {
        return Err("il percorso ha lunghezza zero".into());
    }
    // Zoom whose pixel size is about the sample spacing, lowered until the tile count fits.
    let spacing = (total / SAMPLES as f64).max(1.0);
    let lat = points[points.len() / 2].lat.to_radians().cos().max(0.1);
    // One level finer than the spacing: peaks and ridges fall between samples otherwise.
    let ideal = (40_075_016.0 * lat / (256.0 * spacing)).log2().floor() + 1.0;
    let mut z = (ideal.max(0.0) as u8).min(MAX_ZOOM).min(src.max_zoom);
    let tiles = loop {
        let mut set: Vec<TileId> = points.iter().map(|p| TileId::from_latlon(*p, z)).collect();
        set.sort_unstable_by_key(|t| (t.x, t.y));
        set.dedup();
        if set.len() <= MAX_TILES || z == 0 {
            break set;
        }
        z -= 1;
    };
    let mut maps: HashMap<TileId, Arc<Heightmap>> = HashMap::new();
    for t in tiles {
        let bytes = http
            .get_cached(&src.url_for(t))
            .map_err(|e| format!("terreno non disponibile: {e:?}"))?;
        let h = decode_heightmap(&bytes, src.terrain_encoding)?;
        maps.insert(t, Arc::new(h));
    }
    let ground: Vec<f64> = points
        .iter()
        .map(|p| {
            let t = TileId::from_latlon(*p, z);
            let (u, v) = t.latlon_to_local(*p);
            maps.get(&t).map_or(0.0, |h| h.sample(u, v) as f64)
        })
        .collect();
    let path = (!mode.is_clamped()).then(|| {
        at.iter()
            .zip(&ground)
            .map(|(&(i, f), g)| {
                let a = coords[i].alt + (coords[i + 1].alt - coords[i].alt) * f;
                match mode {
                    AltitudeMode::Absolute => a,
                    _ => g + a,
                }
            })
            .collect()
    });
    Ok(Profile {
        name,
        points,
        dist,
        ground,
        path,
        zoom: z,
    })
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub length: f64,
    pub min: f64,
    pub max: f64,
    pub avg: f64,
    pub gain: f64,
    pub loss: f64,
    /// Steepest climb and descent (%), over at least ~1/100 of the range.
    pub max_up: f64,
    pub max_down: f64,
    /// Mean absolute slope (%).
    pub avg_slope: f64,
}

/// Statistics of the samples `a..=b` of a series.
pub fn stats(dist: &[f64], h: &[f64], a: usize, b: usize) -> Stats {
    let (a, b) = (a.min(b), a.max(b).min(h.len() - 1));
    let hs = &h[a..=b];
    let ds = &dist[a..=b];
    let n = hs.len();
    // Light smoothing against DEM noise for gain/loss and slopes.
    let sm: Vec<f64> = (0..n)
        .map(|i| {
            let lo = i.saturating_sub(2);
            let hi = (i + 2).min(n - 1);
            hs[lo..=hi].iter().sum::<f64>() / (hi - lo + 1) as f64
        })
        .collect();
    let mut s = Stats {
        length: ds[n - 1] - ds[0],
        min: hs.iter().copied().fold(f64::MAX, f64::min),
        max: hs.iter().copied().fold(f64::MIN, f64::max),
        avg: hs.iter().sum::<f64>() / n as f64,
        ..Default::default()
    };
    // Gain/loss with a small hysteresis: DEM noise below it is not counted as climbing.
    const HYST: f64 = 1.0;
    let mut reference = hs[0];
    for &h in &hs[1..] {
        let d = h - reference;
        if d >= HYST {
            s.gain += d;
            reference = h;
        } else if d <= -HYST {
            s.loss -= d;
            reference = h;
        }
    }
    let step = (n / 100).max(1);
    let mut slope_sum = 0.0;
    let mut slope_len = 0.0;
    let mut i = 0;
    while i + step < n {
        let run = ds[i + step] - ds[i];
        if run > 0.0 {
            let g = (sm[i + step] - sm[i]) / run * 100.0;
            s.max_up = s.max_up.max(g);
            s.max_down = s.max_down.min(g);
            slope_sum += g.abs() * run;
            slope_len += run;
        }
        i += step;
    }
    s.avg_slope = if slope_len > 0.0 {
        slope_sum / slope_len
    } else {
        0.0
    };
    s
}

/// Profile shown in the bottom panel, with the hover point and the selected range.
pub struct ProfileView {
    pub profile: Profile,
    pub hover: Option<usize>,
    pub selection: Option<(usize, usize)>,
    drag_from: Option<usize>,
}

impl ProfileView {
    pub fn new(profile: Profile) -> Self {
        Self {
            profile,
            hover: None,
            selection: None,
            drag_from: None,
        }
    }

    /// Point under the mouse in the chart, to be marked on the globe.
    pub fn hover_point(&self) -> Option<LatLon> {
        self.hover.map(|i| self.profile.points[i])
    }
}

/// "2.000 km" -> "2 km", "1.500 km" -> "1.5 km".
fn tick_label(s: String) -> String {
    match s.split_once(' ') {
        Some((num, unit)) if num.contains('.') => {
            format!("{} {unit}", num.trim_end_matches('0').trim_end_matches('.'))
        }
        _ => s,
    }
}

fn nice_step(range: f64, target: usize) -> f64 {
    let raw = range / target.max(1) as f64;
    let mag = 10f64.powf(raw.log10().floor());
    let r = raw / mag;
    let m = if r < 1.5 {
        1.0
    } else if r < 3.5 {
        2.0
    } else if r < 7.5 {
        5.0
    } else {
        10.0
    };
    m * mag
}

/// Draw the panel content. Returns true when the user closed it.
pub fn show(ui: &mut egui::Ui, view: &mut ProfileView, units: Units) -> bool {
    let mut close = false;
    let p = &view.profile;
    let n = p.ground.len();
    let (a, b) = view.selection.unwrap_or((0, n - 1));
    let st = stats(&p.dist, &p.ground, a, b);
    ui.horizontal_wrapped(|ui| {
        ui.strong(format!("📈 Profilo altimetrico: {}", p.name));
        ui.separator();
        if view.selection.is_some() {
            ui.label(egui::RichText::new("Selezione").color(Color32::from_rgb(255, 200, 0)));
        }
        let row = |ui: &mut egui::Ui, k: &str, v: String| {
            ui.label(egui::RichText::new(k).weak());
            ui.monospace(v);
        };
        row(ui, "Distanza", format_distance(st.length, units));
        row(
            ui,
            "Quota min/media/max",
            format!(
                "{} / {} / {}",
                format_altitude(st.min, units),
                format_altitude(st.avg, units),
                format_altitude(st.max, units)
            ),
        );
        row(
            ui,
            "Dislivello",
            format!(
                "+{} −{}",
                format_altitude(st.gain, units),
                format_altitude(st.loss, units)
            ),
        );
        row(
            ui,
            "Pendenza max",
            format!("+{:.1}% {:.1}%", st.max_up, st.max_down),
        );
        row(ui, "Pendenza media", format!("{:.1}%", st.avg_slope));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("✖").on_hover_text("Chiudi il profilo").clicked() {
                close = true;
            }
            if view.selection.is_some() && ui.button("Tutto").clicked() {
                view.selection = None;
            }
            ui.label(
                egui::RichText::new("Trascina sul grafico per selezionare un tratto")
                    .small()
                    .weak(),
            );
        });
    });

    let avail = ui.available_size();
    let (resp, painter) = ui.allocate_painter(
        Vec2::new(avail.x, avail.y.max(80.0)),
        Sense::click_and_drag(),
    );
    let full = resp.rect;
    let plot = Rect::from_min_max(
        full.min + Vec2::new(64.0, 6.0),
        full.max - Vec2::new(12.0, 20.0),
    );
    let total = p.dist[n - 1].max(1.0);
    let series_max = p
        .path
        .iter()
        .flatten()
        .chain(&p.ground)
        .copied()
        .fold(f64::MIN, f64::max);
    let series_min = p
        .path
        .iter()
        .flatten()
        .chain(&p.ground)
        .copied()
        .fold(f64::MAX, f64::min);
    let pad = ((series_max - series_min) * 0.08).max(5.0);
    let (lo, hi) = (series_min - pad, series_max + pad);
    let x_of = |d: f64| plot.min.x + (d / total) as f32 * plot.width();
    let y_of = |h: f64| plot.max.y - ((h - lo) / (hi - lo)) as f32 * plot.height();
    let idx_of = |x: f32| {
        let d = ((x - plot.min.x) / plot.width()).clamp(0.0, 1.0) as f64 * total;
        p.dist.partition_point(|&v| v < d).min(n - 1)
    };

    let visuals = ui.visuals();
    let grid = visuals.widgets.noninteractive.bg_stroke.color;
    let text = visuals.text_color();
    let font = egui::FontId::proportional(11.0);
    painter.rect_filled(plot, 2.0, visuals.extreme_bg_color);
    // Horizontal grid with altitude labels.
    let ystep = nice_step(hi - lo, 4);
    let mut h = (lo / ystep).ceil() * ystep;
    while h <= hi {
        let y = y_of(h);
        painter.line_segment(
            [Pos2::new(plot.min.x, y), Pos2::new(plot.max.x, y)],
            Stroke::new(0.5, grid),
        );
        painter.text(
            Pos2::new(plot.min.x - 6.0, y),
            egui::Align2::RIGHT_CENTER,
            format_altitude(h, units),
            font.clone(),
            text,
        );
        h += ystep;
    }
    // Distance labels.
    let xstep = nice_step(total, 8);
    let mut d = 0.0;
    while d <= total + 1e-6 {
        let x = x_of(d);
        painter.line_segment(
            [Pos2::new(x, plot.min.y), Pos2::new(x, plot.max.y)],
            Stroke::new(0.5, grid),
        );
        painter.text(
            Pos2::new(x, plot.max.y + 3.0),
            egui::Align2::CENTER_TOP,
            tick_label(format_distance(d, units)),
            font.clone(),
            text,
        );
        d += xstep;
    }
    // Selection band.
    if let Some((sa, sb)) = view.selection {
        let (x0, x1) = (x_of(p.dist[sa.min(sb)]), x_of(p.dist[sa.max(sb)]));
        painter.rect_filled(
            Rect::from_x_y_ranges(x0..=x1, plot.y_range()),
            0.0,
            Color32::from_rgba_unmultiplied(255, 200, 0, 40),
        );
    }
    // Terrain area (a triangle strip: the shape is not convex).
    let fill = Color32::from_rgba_unmultiplied(70, 140, 230, 110);
    let mut mesh = egui::Mesh::default();
    for (dd, gg) in p.dist.iter().zip(&p.ground) {
        let x = x_of(*dd);
        mesh.colored_vertex(Pos2::new(x, y_of(*gg)), fill);
        mesh.colored_vertex(Pos2::new(x, plot.max.y), fill);
    }
    for i in 0..n as u32 - 1 {
        let k = i * 2;
        mesh.add_triangle(k, k + 1, k + 2);
        mesh.add_triangle(k + 1, k + 3, k + 2);
    }
    painter.add(egui::Shape::mesh(mesh));
    let line = |hs: &[f64]| -> Vec<Pos2> {
        p.dist
            .iter()
            .zip(hs)
            .map(|(dd, hh)| Pos2::new(x_of(*dd), y_of(*hh)))
            .collect()
    };
    painter.add(egui::Shape::line(
        line(&p.ground),
        Stroke::new(1.5, Color32::from_rgb(110, 180, 255)),
    ));
    if let Some(path) = &p.path {
        painter.add(egui::Shape::line(
            line(path),
            Stroke::new(1.5, Color32::from_rgb(255, 120, 60)),
        ));
    }

    // Interaction: hover readout, drag to select a range, click to clear it.
    view.hover = resp
        .hover_pos()
        .filter(|q| plot.x_range().contains(q.x))
        .map(|q| idx_of(q.x));
    if resp.drag_started()
        && let Some(q) = resp.interact_pointer_pos()
    {
        view.drag_from = Some(idx_of(q.x));
    }
    if resp.dragged()
        && let (Some(from), Some(q)) = (view.drag_from, resp.interact_pointer_pos())
    {
        let to = idx_of(q.x);
        view.selection = (to != from).then_some((from.min(to), from.max(to)));
    }
    if resp.drag_stopped() {
        view.drag_from = None;
    }
    if resp.clicked() {
        view.selection = None;
    }
    if let Some(i) = view.hover {
        let x = x_of(p.dist[i]);
        painter.line_segment(
            [Pos2::new(x, plot.min.y), Pos2::new(x, plot.max.y)],
            Stroke::new(1.0, text),
        );
        let g = p.ground[i];
        painter.circle_filled(Pos2::new(x, y_of(g)), 4.0, Color32::WHITE);
        let lo_i = i.saturating_sub(3);
        let hi_i = (i + 3).min(n - 1);
        let run = p.dist[hi_i] - p.dist[lo_i];
        let slope = if run > 0.0 {
            (p.ground[hi_i] - p.ground[lo_i]) / run * 100.0
        } else {
            0.0
        };
        let mut label = format!(
            "{}  ·  {}  ·  {:+.1}%",
            format_distance(p.dist[i], units),
            format_altitude(g, units),
            slope
        );
        if let Some(path) = &p.path {
            label += &format!("  ·  percorso {}", format_altitude(path[i], units));
        }
        let anchor = if x > plot.center().x {
            egui::Align2::RIGHT_TOP
        } else {
            egui::Align2::LEFT_TOP
        };
        let off = if x > plot.center().x { -8.0 } else { 8.0 };
        let galley = painter.layout_no_wrap(label, font.clone(), text);
        let r = anchor.anchor_size(Pos2::new(x + off, plot.min.y + 4.0), galley.size());
        painter.rect_filled(r.expand(3.0), 3.0, visuals.window_fill);
        painter.galley(r.min, galley, text);
    }
    painter.text(
        Pos2::new(plot.max.x, full.max.y),
        egui::Align2::RIGHT_BOTTOM,
        format!("DEM z{}", p.zoom),
        egui::FontId::proportional(9.0),
        visuals.weak_text_color(),
    );
    close
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resample_is_even() {
        let pts = [
            LatLon::new(45.0, 7.0),
            LatLon::new(45.0, 7.1),
            LatLon::new(45.1, 7.1),
        ];
        let (p, d, at) = resample(&pts, 101);
        assert_eq!(p.len(), 101);
        let total = geodesy::path_length(&pts);
        assert!((d[100] - total).abs() < 1e-6);
        assert!(geodesy::distance(p[100], pts[2]) < 0.5);
        assert!(geodesy::distance(p[0], pts[0]) < 1e-6);
        assert_eq!(at[0].0, 0);
        assert_eq!(at[100].0, 1);
    }

    /// Network: profile across the Matterhorn summit (4478 m) from Zermatt.
    #[test]
    #[ignore]
    fn matterhorn_profile() {
        let http = Http::new(galileo_tiles::DiskCache::disabled());
        let src = galileo_tiles::builtin_sources()
            .into_iter()
            .find(|s| s.id == "aws-terrarium")
            .unwrap();
        let coords = [
            Coord::new(7.7491, 46.0207, 0.0), // Zermatt
            Coord::new(7.6586, 45.9763, 0.0), // summit
            Coord::new(7.6300, 45.9330, 0.0), // Breuil-Cervinia side
        ];
        let p = compute(
            &http,
            &src,
            "test".into(),
            &coords,
            AltitudeMode::ClampToGround,
        )
        .unwrap();
        let s = stats(&p.dist, &p.ground, 0, p.ground.len() - 1);
        assert!(p.path.is_none());
        assert!((s.max - 4478.0).abs() < 250.0, "max {}", s.max);
        assert!(
            (1500.0..1800.0).contains(&p.ground[0]),
            "start {}",
            p.ground[0]
        );
        assert!(s.gain > 2500.0, "gain {}", s.gain);
    }

    #[test]
    fn stats_of_a_ramp() {
        let dist: Vec<f64> = (0..=100).map(|i| i as f64 * 10.0).collect();
        let h: Vec<f64> = (0..=100)
            .map(|i| if i <= 50 { i as f64 } else { 100.0 - i as f64 })
            .collect();
        let s = stats(&dist, &h, 0, 100);
        assert!((s.length - 1000.0).abs() < 1e-9);
        assert_eq!((s.min, s.max), (0.0, 50.0));
        assert!((s.gain - 50.0).abs() < 2.0 && (s.loss - 50.0).abs() < 2.0);
        assert!((s.max_up - 10.0).abs() < 1.0 && (s.max_down + 10.0).abs() < 1.0);
    }
}
