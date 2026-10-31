//! CPU-side geometry: terrain tile meshes and vector overlay batches.

use bytemuck::{Pod, Zeroable};
use galileo_core::ellipsoid::lla_to_ecef;
use galileo_core::{DVec3, LatLon, TileId};
use galileo_tiles::Heightmap;

/// Grid resolution of a terrain tile (vertices per side).
pub const GRID: u32 = 33;
pub const GRID_VERTS: u32 = GRID * GRID;
pub const SKIRT_VERTS: u32 = 4 * GRID;
pub const TILE_VERTS: u32 = GRID_VERTS + SKIRT_VERTS;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct GlobeVertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct ColorVertex {
    pub pos: [f32; 3],
    pub color: [u8; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct LineVertex {
    pub pos: [f32; 3],
    pub other: [f32; 3],
    /// (side, width in points)
    pub side_width: [f32; 2],
    pub color: [u8; 4],
}

/// Terrain tile geometry, positions relative to `center`.
#[derive(Clone, Debug)]
pub struct TileMesh {
    pub center: DVec3,
    pub vertices: Vec<GlobeVertex>,
    pub min_h: f32,
    pub max_h: f32,
}

/// Terrain source for a mesh: a heightmap covering an ancestor (or the tile itself).
pub struct TerrainSample<'a> {
    pub tile: TileId,
    pub heights: &'a Heightmap,
}

pub fn build_tile_mesh(
    tile: TileId,
    terrain: Option<TerrainSample>,
    exaggeration: f32,
) -> TileMesh {
    let rect = terrain.as_ref().map(|t| tile.rect_in_ancestor(t.tile));
    let n = GRID as usize;
    let mut lls = Vec::with_capacity(n * n);
    let mut hs = Vec::with_capacity(n * n);
    let mut min_h = f32::MAX;
    let mut max_h = f32::MIN;
    for j in 0..n {
        let v = j as f64 / (n - 1) as f64;
        for i in 0..n {
            let u = i as f64 / (n - 1) as f64;
            let ll = tile.local_to_latlon(u, v);
            let h = match (&terrain, rect) {
                (Some(t), Some(r)) => {
                    let su = r[0] as f64 + u * r[2] as f64;
                    let sv = r[1] as f64 + v * r[2] as f64;
                    t.heights.sample(su, sv) * exaggeration
                }
                _ => 0.0,
            };
            min_h = min_h.min(h);
            max_h = max_h.max(h);
            lls.push(ll);
            hs.push(h);
        }
    }
    let c = tile.local_to_latlon(0.5, 0.5);
    let center = lla_to_ecef(c.lat, c.lon, hs[n * n / 2] as f64);
    let mut vertices = Vec::with_capacity(TILE_VERTS as usize);
    for j in 0..n {
        for i in 0..n {
            let k = j * n + i;
            let p = lla_to_ecef(lls[k].lat, lls[k].lon, hs[k] as f64) - center;
            vertices.push(GlobeVertex {
                pos: p.as_vec3().to_array(),
                uv: [i as f32 / (n - 1) as f32, j as f32 / (n - 1) as f32],
            });
        }
    }
    // Skirts hide cracks between tiles of different LOD.
    let skirt = (tile.width_meters() * 0.02).clamp(5.0, 50_000.0);
    let push_skirt = |i: usize, j: usize, vertices: &mut Vec<GlobeVertex>| {
        let k = j * n + i;
        let p = lla_to_ecef(lls[k].lat, lls[k].lon, hs[k] as f64 - skirt) - center;
        vertices.push(GlobeVertex {
            pos: p.as_vec3().to_array(),
            uv: vertices[k].uv,
        });
    };
    for i in 0..n {
        push_skirt(i, 0, &mut vertices);
    }
    for i in 0..n {
        push_skirt(i, n - 1, &mut vertices);
    }
    for j in 0..n {
        push_skirt(0, j, &mut vertices);
    }
    for j in 0..n {
        push_skirt(n - 1, j, &mut vertices);
    }
    TileMesh {
        center,
        vertices,
        min_h,
        max_h,
    }
}

/// Index buffer shared by every tile mesh (same topology).
pub fn tile_indices() -> Vec<u16> {
    let n = GRID as u16;
    let mut idx = Vec::new();
    let quad = |idx: &mut Vec<u16>, a: u16, b: u16, c: u16, d: u16| {
        // a b
        // c d
        idx.extend_from_slice(&[a, c, b, b, c, d]);
    };
    for j in 0..n - 1 {
        for i in 0..n - 1 {
            let a = j * n + i;
            quad(&mut idx, a, a + 1, a + n, a + n + 1);
        }
    }
    let g = (GRID_VERTS) as u16;
    let (top, bottom, left, right) = (g, g + n, g + 2 * n, g + 3 * n);
    for i in 0..n - 1 {
        // top edge: skirt below grid row 0
        quad(&mut idx, top + i, top + i + 1, i, i + 1);
        // bottom edge
        let r = (n - 1) * n;
        quad(&mut idx, r + i, r + i + 1, bottom + i, bottom + i + 1);
    }
    for j in 0..n - 1 {
        // left edge
        quad(&mut idx, left + j, j * n, left + j + 1, (j + 1) * n);
        // right edge
        quad(
            &mut idx,
            j * n + n - 1,
            right + j,
            (j + 1) * n + n - 1,
            right + j + 1,
        );
    }
    idx
}

/// A batch of vector overlay geometry sharing one origin.
#[derive(Clone, Debug, Default)]
pub struct OverlayMesh {
    pub origin: DVec3,
    pub tris: Vec<ColorVertex>,
    pub lines: Vec<LineVertex>,
    /// Closed volumes of ground-clamped polygons, colored where they contain the terrain.
    pub volumes: Vec<ColorVertex>,
    /// Vertex range `[start, end)` of each volume group in `volumes`.
    pub volume_ranges: Vec<[u32; 2]>,
}

/// Accumulates overlay geometry given in ECEF and converts it to origin-relative `f32`.
#[derive(Default)]
pub struct OverlayBuilder {
    origin: Option<DVec3>,
    pub mesh: OverlayMesh,
}

impl OverlayBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    fn rel(&mut self, p: DVec3) -> [f32; 3] {
        let o = *self.origin.get_or_insert(p);
        (p - o).as_vec3().to_array()
    }

    pub fn is_empty(&self) -> bool {
        self.mesh.tris.is_empty() && self.mesh.lines.is_empty() && self.mesh.volumes.is_empty()
    }

    /// Polyline with a constant width in points.
    pub fn add_line(&mut self, pts: &[DVec3], color: [u8; 4], width: f32) {
        for w in pts.windows(2) {
            let a = self.rel(w[0]);
            let b = self.rel(w[1]);
            let v = |pos, other, side: f32| LineVertex {
                pos,
                other,
                side_width: [side, width],
                color,
            };
            let (a0, a1) = (v(a, b, 1.0), v(a, b, -1.0));
            let (b0, b1) = (v(b, a, -1.0), v(b, a, 1.0));
            self.mesh.lines.extend_from_slice(&[a0, a1, b0, a1, b1, b0]);
        }
    }

    pub fn add_triangles(&mut self, pts: &[DVec3], indices: &[u32], color: [u8; 4]) {
        for &i in indices {
            let pos = self.rel(pts[i as usize]);
            self.mesh.tris.push(ColorVertex { pos, color });
        }
    }

    /// Polygon draped on the terrain: a prism from `bottom` to `top` (heights in meters) over the
    /// triangulation `pts`/`indices`. The renderer colors the terrain inside it via the stencil
    /// buffer, so the fill follows any terrain level of detail without z-fighting.
    pub fn add_ground_volume(
        &mut self,
        pts: &[LatLon],
        indices: &[u32],
        bottom: f64,
        top: f64,
        color: [u8; 4],
    ) {
        if indices.len() < 3 {
            return;
        }
        let start = self.mesh.volumes.len() as u32;
        let lo: Vec<DVec3> = pts
            .iter()
            .map(|p| lla_to_ecef(p.lat, p.lon, bottom))
            .collect();
        let hi: Vec<DVec3> = pts.iter().map(|p| lla_to_ecef(p.lat, p.lon, top)).collect();
        // Outward-facing (counter-clockwise seen from outside) triangles.
        let push = |b: &mut Self, t: [DVec3; 3], outward: DVec3| {
            let n = (t[1] - t[0]).cross(t[2] - t[0]);
            let t = if n.dot(outward) < 0.0 {
                [t[0], t[2], t[1]]
            } else {
                t
            };
            for p in t {
                let pos = b.rel(p);
                b.mesh.volumes.push(ColorVertex { pos, color });
            }
        };
        let mut edges: std::collections::HashMap<(u32, u32), (u32, u32)> =
            std::collections::HashMap::new();
        for t in indices.as_chunks::<3>().0 {
            let [a, b, c] = *t;
            let (ia, ib, ic) = (a as usize, b as usize, c as usize);
            let up = hi[ia].normalize();
            push(self, [hi[ia], hi[ib], hi[ic]], up);
            push(self, [lo[ia], lo[ib], lo[ic]], -up);
            for (p, q, r) in [(a, b, c), (b, c, a), (c, a, b)] {
                let e = edges.entry((p.min(q), p.max(q))).or_insert((r, 0));
                e.1 += 1;
            }
        }
        // Walls on the boundary edges (used by a single triangle).
        let mut walls: Vec<_> = edges
            .into_iter()
            .filter(|(_, (_, n))| *n == 1)
            .map(|((p, q), (r, _))| (p as usize, q as usize, r as usize))
            .collect();
        walls.sort_unstable();
        for (p, q, r) in walls {
            let out = (hi[p] + hi[q]) * 0.5 - hi[r];
            push(self, [lo[p], lo[q], hi[q]], out);
            push(self, [lo[p], hi[q], hi[p]], out);
        }
        let end = self.mesh.volumes.len() as u32;
        self.mesh.volume_ranges.push([start, end]);
    }

    pub fn finish(mut self) -> Option<OverlayMesh> {
        if self.is_empty() {
            return None;
        }
        self.mesh.origin = self.origin.unwrap_or_default();
        Some(self.mesh)
    }
}

/// Triangulate a polygon given in lat/lon (outer ring + holes), subdividing triangles so no edge
/// is longer than `max_edge_deg` (keeps large polygons following the ellipsoid curvature).
pub fn triangulate_polygon(
    outer: &[LatLon],
    holes: &[Vec<LatLon>],
    max_edge_deg: f64,
) -> (Vec<LatLon>, Vec<u32>) {
    let strip = |r: &[LatLon]| -> Vec<LatLon> {
        let mut v = r.to_vec();
        if v.len() > 1 && v.first() == v.last() {
            v.pop();
        }
        v
    };
    let outer = strip(outer);
    if outer.len() < 3 {
        return (Vec::new(), Vec::new());
    }
    let mut pts = outer.clone();
    let mut hole_idx = Vec::new();
    for h in holes {
        let h = strip(h);
        if h.len() >= 3 {
            hole_idx.push(pts.len());
            pts.extend(h);
        }
    }
    // Project around the centroid longitude to avoid the antimeridian seam.
    let lon0 = outer[0].lon;
    let unwrap = |lon: f64| {
        let mut d = lon - lon0;
        if d > 180.0 {
            d -= 360.0;
        } else if d < -180.0 {
            d += 360.0;
        }
        lon0 + d
    };
    let flat: Vec<f64> = pts
        .iter()
        .flat_map(|p| {
            let lon = unwrap(p.lon);
            [lon * p.lat.to_radians().cos().max(0.05), p.lat]
        })
        .collect();
    let Ok(tris) = earcutr::earcut(&flat, &hole_idx, 2) else {
        return (Vec::new(), Vec::new());
    };
    let mut verts: Vec<LatLon> = pts
        .iter()
        .map(|p| LatLon::new(p.lat, unwrap(p.lon)))
        .collect();
    let mut out = Vec::with_capacity(tris.len());
    let mut midpoint_cache = std::collections::HashMap::new();
    let mut stack: Vec<([u32; 3], u8)> = tris
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| ([t[0] as u32, t[1] as u32, t[2] as u32], 0))
        .collect();
    let budget = 200_000usize;
    while let Some((t, depth)) = stack.pop() {
        let p = |i: u32, verts: &Vec<LatLon>| verts[i as usize];
        let len = |a: LatLon, b: LatLon| ((a.lat - b.lat).powi(2) + (a.lon - b.lon).powi(2)).sqrt();
        let e = [
            len(p(t[0], &verts), p(t[1], &verts)),
            len(p(t[1], &verts), p(t[2], &verts)),
            len(p(t[2], &verts), p(t[0], &verts)),
        ];
        let (k, &m) = e
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap();
        if m <= max_edge_deg || depth > 16 || out.len() + stack.len() * 3 > budget {
            out.extend_from_slice(&t);
            continue;
        }
        let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
        let key = (a.min(b), a.max(b));
        let mid = *midpoint_cache.entry(key).or_insert_with(|| {
            let pa = verts[a as usize];
            let pb = verts[b as usize];
            verts.push(LatLon::new(
                (pa.lat + pb.lat) * 0.5,
                (pa.lon + pb.lon) * 0.5,
            ));
            (verts.len() - 1) as u32
        });
        stack.push(([a, mid, c], depth + 1));
        stack.push(([mid, b, c], depth + 1));
    }
    (verts, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indices_in_range() {
        let idx = tile_indices();
        assert!(idx.iter().all(|&i| (i as u32) < TILE_VERTS));
        assert_eq!(idx.len() % 3, 0);
        let m = build_tile_mesh(TileId::new(3, 4, 2), None, 1.0);
        assert_eq!(m.vertices.len() as u32, TILE_VERTS);
    }

    #[test]
    fn polygon_with_hole() {
        let sq = |a: f64, b: f64| {
            vec![
                LatLon::new(a, a),
                LatLon::new(a, b),
                LatLon::new(b, b),
                LatLon::new(b, a),
            ]
        };
        let (v, i) = triangulate_polygon(&sq(0.0, 10.0), &[sq(4.0, 6.0)], 100.0);
        assert_eq!(v.len(), 8);
        assert_eq!(i.len(), 8 * 3);
        let (_, fine) = triangulate_polygon(&sq(0.0, 10.0), &[], 1.0);
        assert!(fine.len() > 100 * 3);
    }
}

#[cfg(test)]
mod volume_tests {
    use super::*;

    #[test]
    fn ground_volume_is_closed() {
        let outer = [
            LatLon::new(45.0, 7.0),
            LatLon::new(45.0, 7.2),
            LatLon::new(45.2, 7.2),
            LatLon::new(45.2, 7.0),
        ];
        let concave = [
            LatLon::new(45.0, 7.0),
            LatLon::new(45.05, 7.31),
            LatLon::new(45.4, 7.37),
            LatLon::new(45.13, 7.17),
            LatLon::new(45.31, 6.93),
        ];
        let hole = vec![
            LatLon::new(45.05, 7.1),
            LatLon::new(45.07, 7.2),
            LatLon::new(45.1, 7.12),
        ];
        let mut b = OverlayBuilder::new();
        let (pts, idx) = triangulate_polygon(&outer, &[], 0.05);
        b.add_ground_volume(&pts, &idx, -1000.0, 5000.0, [255, 0, 0, 128]);
        let (pts, idx) = triangulate_polygon(&concave, &[hole], 0.023);
        b.add_ground_volume(&pts, &idx, -1000.0, 5000.0, [255, 0, 0, 128]);
        let m = b.finish().unwrap();
        assert_eq!(m.volume_ranges.len(), 2);
        assert_eq!(m.volume_ranges[1][1] as usize, m.volumes.len());
        // Closed and consistently oriented: every directed edge has its reverse.
        let key = |v: &ColorVertex| v.pos.map(|c| (c * 16.0).round() as i64);
        for r in &m.volume_ranges {
            let mut directed = std::collections::HashMap::new();
            let vs = &m.volumes[r[0] as usize..r[1] as usize];
            for t in vs.as_chunks::<3>().0 {
                for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                    *directed.entry((key(&t[a]), key(&t[b]))).or_insert(0i32) += 1;
                }
            }
            for ((a, b), n) in &directed {
                assert_eq!(directed.get(&(*b, *a)), Some(n), "open or flipped edge");
            }
        }
    }
}
