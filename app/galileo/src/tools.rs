//! Interactive tools: drawing new geometry and the ruler.

use galileo_core::LatLon;
use galileo_core::coords::{Units, format_area, format_distance};
use galileo_core::geodesy;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RulerMode {
    Line,
    Path,
    Polygon,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tool {
    None,
    Placemark,
    Path(Vec<LatLon>),
    Polygon(Vec<LatLon>),
    Ruler {
        mode: RulerMode,
        points: Vec<LatLon>,
    },
}

impl Tool {
    pub fn is_active(&self) -> bool {
        !matches!(self, Tool::None)
    }

    pub fn points(&self) -> &[LatLon] {
        match self {
            Tool::Path(p) | Tool::Polygon(p) | Tool::Ruler { points: p, .. } => p,
            _ => &[],
        }
    }

    pub fn points_mut(&mut self) -> Option<&mut Vec<LatLon>> {
        match self {
            Tool::Path(p) | Tool::Polygon(p) | Tool::Ruler { points: p, .. } => Some(p),
            _ => None,
        }
    }

    pub fn closed(&self) -> bool {
        matches!(
            self,
            Tool::Polygon(_)
                | Tool::Ruler {
                    mode: RulerMode::Polygon,
                    ..
                }
        )
    }

    /// Add a clicked point. Returns true when the tool completed (ruler line with two points).
    pub fn click(&mut self, p: LatLon) -> bool {
        match self {
            Tool::Ruler {
                mode: RulerMode::Line,
                points,
            } => {
                if points.len() >= 2 {
                    points.clear();
                }
                points.push(p);
                false
            }
            Tool::Path(v) | Tool::Polygon(v) | Tool::Ruler { points: v, .. } => {
                v.push(p);
                false
            }
            _ => false,
        }
    }

    pub fn title(&self) -> &'static str {
        match self {
            Tool::None => "",
            Tool::Placemark => "Nuovo segnaposto",
            Tool::Path(_) => "Nuovo percorso",
            Tool::Polygon(_) => "Nuovo poligono",
            Tool::Ruler { .. } => "Righello",
        }
    }
}

/// Human readable measurement of a set of points (with optional live cursor point).
pub fn measure(
    points: &[LatLon],
    cursor: Option<LatLon>,
    closed: bool,
    units: Units,
) -> Vec<(String, String)> {
    let mut pts = points.to_vec();
    if let Some(c) = cursor {
        pts.push(c);
    }
    let mut out = Vec::new();
    if pts.len() >= 2 {
        let len = geodesy::path_length(&pts);
        out.push(("Lunghezza".into(), format_distance(len, units)));
        if pts.len() == 2 {
            let (_, az, _) = geodesy::inverse(pts[0], pts[1]);
            out.push(("Direzione".into(), format!("{:.2}°", az.rem_euclid(360.0))));
        }
    }
    if closed && pts.len() >= 3 {
        let (area, perim) = geodesy::polygon_area(&pts);
        out.push(("Perimetro".into(), format_distance(perim, units)));
        out.push(("Area".into(), format_area(area, units)));
    }
    out
}
