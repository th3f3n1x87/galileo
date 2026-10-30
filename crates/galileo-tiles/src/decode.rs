//! Off-thread decoding of imagery (RGBA + mip chain) and terrain-RGB heightmaps.

use crate::source::TerrainEncoding;

/// RGBA8 image with a full mip chain (level 0 first).
#[derive(Clone, Debug)]
pub struct ImageTile {
    pub size: u32,
    pub mips: Vec<Vec<u8>>,
}

/// Square grid of elevations in meters, row 0 = north edge.
#[derive(Clone, Debug)]
pub struct Heightmap {
    pub size: u32,
    pub data: Vec<f32>,
    pub min: f32,
    pub max: f32,
}

impl Heightmap {
    pub fn flat(size: u32) -> Self {
        Self {
            size,
            data: vec![0.0; (size * size) as usize],
            min: 0.0,
            max: 0.0,
        }
    }

    /// Bilinear sample at tile-local normalized coordinates (u east, v south) in [0,1].
    pub fn sample(&self, u: f64, v: f64) -> f32 {
        let n = self.size as f64;
        // Pixel centers are at (i + 0.5) / n.
        let fx = (u * n - 0.5).clamp(0.0, n - 1.0);
        let fy = (v * n - 0.5).clamp(0.0, n - 1.0);
        let x0 = fx.floor() as usize;
        let y0 = fy.floor() as usize;
        let x1 = (x0 + 1).min(self.size as usize - 1);
        let y1 = (y0 + 1).min(self.size as usize - 1);
        let tx = (fx - x0 as f64) as f32;
        let ty = (fy - y0 as f64) as f32;
        let s = self.size as usize;
        let h = |x: usize, y: usize| self.data[y * s + x];
        let a = h(x0, y0) + (h(x1, y0) - h(x0, y0)) * tx;
        let b = h(x0, y1) + (h(x1, y1) - h(x0, y1)) * tx;
        a + (b - a) * ty
    }
}

pub fn decode_image(bytes: &[u8]) -> Result<ImageTile, String> {
    let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    let mut rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let size = if w == h && w.is_power_of_two() && (64..=512).contains(&w) {
        w
    } else {
        256
    };
    if w != size || h != size {
        rgba = image::imageops::resize(&rgba, size, size, image::imageops::FilterType::Triangle);
    }
    let mut mips = vec![rgba.into_raw()];
    let mut s = size;
    while s > 1 {
        let prev = mips.last().unwrap();
        mips.push(downsample(prev, s));
        s /= 2;
    }
    Ok(ImageTile { size, mips })
}

/// 2x2 box filter of a square RGBA image of side `s`.
fn downsample(src: &[u8], s: u32) -> Vec<u8> {
    let s = s as usize;
    let d = s / 2;
    let mut out = vec![0u8; d * d * 4];
    for y in 0..d {
        let r0 = (2 * y) * s * 4;
        let r1 = (2 * y + 1) * s * 4;
        for x in 0..d {
            let c0 = 2 * x * 4;
            let c1 = c0 + 4;
            for ch in 0..4 {
                let sum = src[r0 + c0 + ch] as u32
                    + src[r0 + c1 + ch] as u32
                    + src[r1 + c0 + ch] as u32
                    + src[r1 + c1 + ch] as u32;
                out[(y * d + x) * 4 + ch] = ((sum + 2) / 4) as u8;
            }
        }
    }
    out
}

pub fn decode_heightmap(bytes: &[u8], enc: TerrainEncoding) -> Result<Heightmap, String> {
    let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();
    if w != h || w == 0 {
        return Err(format!("terrain tile is not square: {w}x{h}"));
    }
    let mut data = Vec::with_capacity((w * h) as usize);
    let mut min = f32::MAX;
    let mut max = f32::MIN;
    for p in rgb.pixels() {
        let [r, g, b] = p.0;
        let v = match enc {
            TerrainEncoding::Terrarium => {
                (r as f32 * 256.0 + g as f32 + b as f32 / 256.0) - 32768.0
            }
            TerrainEncoding::MapboxRgb => {
                -10000.0 + ((r as u32) * 65536 + (g as u32) * 256 + b as u32) as f32 * 0.1
            }
        };
        // Clamp bathymetry: the globe surface is drawn at sea level.
        let v = v.max(0.0);
        min = min.min(v);
        max = max.max(v);
        data.push(v);
    }
    Ok(Heightmap {
        size: w,
        data,
        min,
        max,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heightmap_sampling() {
        let mut hm = Heightmap::flat(2);
        hm.data = vec![0.0, 10.0, 20.0, 30.0];
        assert_eq!(hm.sample(0.0, 0.0), 0.0);
        assert_eq!(hm.sample(1.0, 1.0), 30.0);
        assert!((hm.sample(0.5, 0.5) - 15.0).abs() < 1e-4);
    }

    #[test]
    fn terrarium_decoding() {
        // 1000 m => 33768 = 131*256 + 232
        let mut img = image::RgbImage::new(4, 4);
        for p in img.pixels_mut() {
            p.0 = [131, 232, 0];
        }
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let hm = decode_heightmap(&png, TerrainEncoding::Terrarium).unwrap();
        assert_eq!(hm.data[0], 1000.0);
        let t = decode_image(&png).unwrap();
        assert_eq!(t.size, 256);
        assert_eq!(t.mips.len(), 9);
    }
}
