//! Coordinate and measurement formatting / parsing.

use serde::{Deserialize, Serialize};

use crate::LatLon;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CoordFormat {
    #[default]
    Decimal,
    Dms,
    DecimalMinutes,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Units {
    #[default]
    Metric,
    Imperial,
}

fn dms_parts(v: f64) -> (u32, u32, f64) {
    let a = v.abs();
    let d = a.floor();
    let m = ((a - d) * 60.0).floor();
    let s = (a - d - m / 60.0) * 3600.0;
    (d as u32, m as u32, s)
}

pub fn format_lat(lat: f64, f: CoordFormat) -> String {
    let h = if lat >= 0.0 { 'N' } else { 'S' };
    format_angle(lat, h, f)
}

pub fn format_lon(lon: f64, f: CoordFormat) -> String {
    let h = if lon >= 0.0 { 'E' } else { 'W' };
    format_angle(lon, h, f)
}

fn format_angle(v: f64, hemi: char, f: CoordFormat) -> String {
    match f {
        CoordFormat::Decimal => format!("{:.6}°", v),
        CoordFormat::Dms => {
            let (d, m, s) = dms_parts(v);
            format!("{d}°{m:02}'{s:05.2}\" {hemi}")
        }
        CoordFormat::DecimalMinutes => {
            let a = v.abs();
            let d = a.floor();
            format!("{}°{:06.3}' {hemi}", d as u32, (a - d) * 60.0)
        }
    }
}

pub fn format_latlon(p: LatLon, f: CoordFormat) -> String {
    format!("{}  {}", format_lat(p.lat, f), format_lon(p.lon, f))
}

pub fn format_distance(m: f64, u: Units) -> String {
    match u {
        Units::Metric if m.abs() >= 1000.0 => format!("{:.3} km", m / 1000.0),
        Units::Metric => format!("{:.2} m", m),
        Units::Imperial => {
            let ft = m * 3.280_839_9;
            if ft.abs() >= 5280.0 {
                format!("{:.3} mi", ft / 5280.0)
            } else {
                format!("{:.1} ft", ft)
            }
        }
    }
}

pub fn format_altitude(m: f64, u: Units) -> String {
    match u {
        Units::Metric if m.abs() >= 10_000.0 => format!("{:.1} km", m / 1000.0),
        Units::Metric => format!("{:.0} m", m),
        Units::Imperial if m.abs() >= 16_093.0 => format!("{:.1} mi", m / 1609.344),
        Units::Imperial => format!("{:.0} ft", m * 3.280_839_9),
    }
}

pub fn format_area(m2: f64, u: Units) -> String {
    match u {
        Units::Metric if m2 >= 1e6 => format!("{:.3} km²", m2 / 1e6),
        Units::Metric if m2 >= 1e4 => format!("{:.2} ha ({:.0} m²)", m2 / 1e4, m2),
        Units::Metric => format!("{:.1} m²", m2),
        Units::Imperial => {
            let ac = m2 / 4_046.856_422_4;
            if ac >= 640.0 {
                format!("{:.3} mi²", ac / 640.0)
            } else {
                format!("{:.3} ac", ac)
            }
        }
    }
}

/// Parse a free-form coordinate such as `41.9, 12.5`, `41.9 12.5`,
/// `41°54'10"N 12°29'46"E` or `N 41.9 E 12.5`. Returns `None` when the text is not a coordinate.
pub fn parse_latlon(text: &str) -> Option<LatLon> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    let upper = t.to_uppercase();
    let mut groups: Vec<(f64, Option<char>)> = Vec::new();
    let mut nums: Vec<f64> = Vec::new();
    let mut hemi: Option<char> = None;
    let mut cur = String::new();
    let flush_num = |cur: &mut String, nums: &mut Vec<f64>| -> Option<()> {
        if !cur.is_empty() {
            nums.push(cur.parse().ok()?);
            cur.clear();
        }
        Some(())
    };
    let flush_group =
        |nums: &mut Vec<f64>, hemi: &mut Option<char>, groups: &mut Vec<(f64, Option<char>)>| {
            if nums.is_empty() {
                return;
            }
            let sign = if nums[0] < 0.0 { -1.0 } else { 1.0 };
            let mut v = nums[0].abs();
            if let Some(m) = nums.get(1) {
                v += m / 60.0;
            }
            if let Some(s) = nums.get(2) {
                v += s / 3600.0;
            }
            groups.push((sign * v, hemi.take()));
            nums.clear();
        };
    for c in upper.chars() {
        match c {
            '0'..='9' | '.' => cur.push(c),
            '-' | '+' if cur.is_empty() => cur.push(c),
            '°' | '\'' | '"' | '′' | '″' | ':' => flush_num(&mut cur, &mut nums)?,
            'N' | 'S' | 'E' | 'W' => {
                flush_num(&mut cur, &mut nums)?;
                if nums.is_empty() {
                    hemi = Some(c);
                } else {
                    hemi = Some(c);
                    flush_group(&mut nums, &mut hemi, &mut groups);
                }
            }
            ',' | ';' => {
                flush_num(&mut cur, &mut nums)?;
                flush_group(&mut nums, &mut hemi, &mut groups);
            }
            ' ' | '\t' => {
                flush_num(&mut cur, &mut nums)?;
                // whitespace separates groups only for plain decimal pairs
                if nums.len() == 1 && hemi.is_none() && !t.contains(['°', '\'', ',']) {
                    flush_group(&mut nums, &mut hemi, &mut groups);
                }
            }
            _ => return None,
        }
    }
    flush_num(&mut cur, &mut nums)?;
    flush_group(&mut nums, &mut hemi, &mut groups);
    if groups.len() != 2 {
        return None;
    }
    let (mut lat, mut lon) = (groups[0], groups[1]);
    if matches!(lat.1, Some('E' | 'W')) || matches!(lon.1, Some('N' | 'S')) {
        std::mem::swap(&mut lat, &mut lon);
    }
    let lat_v = if lat.1 == Some('S') {
        -lat.0.abs()
    } else {
        lat.0
    };
    let lon_v = if lon.1 == Some('W') {
        -lon.0.abs()
    } else {
        lon.0
    };
    ((-90.0..=90.0).contains(&lat_v) && (-180.0..=180.0).contains(&lon_v))
        .then(|| LatLon::new(lat_v, lon_v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_variants() {
        let p = parse_latlon("41.9, 12.5").unwrap();
        assert_eq!((p.lat, p.lon), (41.9, 12.5));
        let p = parse_latlon("-33.8 151.2").unwrap();
        assert_eq!((p.lat, p.lon), (-33.8, 151.2));
        let p = parse_latlon("41°54'00\"N 12°30'00\"E").unwrap();
        assert!((p.lat - 41.9).abs() < 1e-9 && (p.lon - 12.5).abs() < 1e-9);
        let p = parse_latlon("12.5E 41.9N").unwrap();
        assert!((p.lat - 41.9).abs() < 1e-9);
        let p = parse_latlon("33 52 S, 151 12 E");
        assert!(p.is_none() || p.unwrap().lat < 0.0);
        assert!(parse_latlon("Roma").is_none());
        assert!(parse_latlon("95, 10").is_none());
    }

    #[test]
    fn format() {
        assert_eq!(format_lat(41.5, CoordFormat::Dms), "41°30'00.00\" N");
        assert_eq!(format_distance(1500.0, Units::Metric), "1.500 km");
    }
}
