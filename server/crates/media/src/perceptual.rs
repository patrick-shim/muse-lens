//! Similarity hashes. They never prove identity and never replace byte hashes.
//! Bit layout and thresholds follow the common 8x8 pHash, dHash and aHash:
//! row-major, most significant bit first.
use image::{DynamicImage, GrayImage, ImageDecoder, ImageFormat, ImageReader};
use libheif_rs::{ColorSpace, HeifContext, LibHeif, RgbChroma};
use muselens_core::{Error, Result};
use std::{f64::consts::PI, io::Cursor};

/// Change this whenever decoding, orientation, grayscale, scaling or bits change.
pub const PROFILE: &str = "upright-luma601-lanczos3-64/1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PerceptualHashes {
    pub phash: u64,
    pub dhash: u64,
    pub ahash: u64,
}

fn invalid() -> Error {
    Error::conflict("Image could not be decoded for similarity hashing.")
}
fn raster(payload: &[u8], format: ImageFormat) -> Result<DynamicImage> {
    let mut decoder = ImageReader::with_format(Cursor::new(payload), format)
        .into_decoder()
        .map_err(|_| invalid())?;
    let orientation = decoder.orientation().map_err(|_| invalid())?;
    let mut picture = DynamicImage::from_decoder(decoder).map_err(|_| invalid())?;
    picture.apply_orientation(orientation);
    Ok(picture)
}
fn heif(payload: &[u8]) -> Result<DynamicImage> {
    let library = LibHeif::new_checked().map_err(|_| invalid())?;
    let context = HeifContext::read_from_bytes(payload).map_err(|_| invalid())?;
    let handle = context.primary_image_handle().map_err(|_| invalid())?;
    // libheif applies the container rotation while decoding.
    let pixels = library
        .decode(&handle, ColorSpace::Rgb(RgbChroma::Rgb), None)
        .map_err(|_| invalid())?;
    let plane = pixels.planes().interleaved.ok_or_else(invalid)?;
    let row = plane.width as usize * 3;
    let mut bytes = Vec::with_capacity(row * plane.height as usize);
    for line in plane.data.chunks(plane.stride).take(plane.height as usize) {
        bytes.extend_from_slice(line.get(..row).ok_or_else(invalid)?);
    }
    image::RgbImage::from_raw(plane.width, plane.height, bytes)
        .map(DynamicImage::ImageRgb8)
        .ok_or_else(invalid)
}
fn luma(picture: &DynamicImage) -> GrayImage {
    let rgb = picture.to_rgb8();
    let gray = rgb
        .pixels()
        .map(|p| {
            let [r, g, b] = p.0.map(u32::from);
            ((r * 19595 + g * 38470 + b * 7471 + 0x8000) >> 16) as u8
        })
        .collect();
    GrayImage::from_raw(rgb.width(), rgb.height(), gray).expect("one luma byte per pixel")
}
/// Normalized Lanczos3 taps for one output position, widened when shrinking.
fn taps(source: usize, target: usize, at: usize) -> (usize, Vec<f32>) {
    let scale = source as f64 / target as f64;
    let stretch = scale.max(1.0);
    let center = (at as f64 + 0.5) * scale;
    let first = (center - 3.0 * stretch).round().max(0.0) as usize;
    let last = ((center + 3.0 * stretch).round() as usize).min(source);
    let sinc = |x: f64| {
        if x == 0.0 {
            1.0
        } else {
            (PI * x).sin() / (PI * x)
        }
    };
    let mut weights = (first..last)
        .map(|i| {
            let x = (i as f64 + 0.5 - center) / stretch;
            if x.abs() < 3.0 {
                sinc(x) * sinc(x / 3.0)
            } else {
                0.0
            }
        })
        .collect::<Vec<_>>();
    let total = weights.iter().sum::<f64>();
    weights.iter_mut().for_each(|w| *w /= total);
    (first, weights.into_iter().map(|w| w as f32).collect())
}
/// Whole gray levels keep flat areas free of rounding noise.
fn scaled(gray: &GrayImage, width: usize, height: usize) -> Vec<f64> {
    let (from_width, from_height) = (gray.width() as usize, gray.height() as usize);
    let columns = (0..width)
        .map(|x| taps(from_width, width, x))
        .collect::<Vec<_>>();
    let mut out = Vec::with_capacity(width * height);
    let mut line = vec![0_f32; from_width];
    for y in 0..height {
        line.fill(0.0);
        let (first, weights) = taps(from_height, height, y);
        let rows = gray.as_raw().chunks_exact(from_width).skip(first);
        for (row, weight) in rows.zip(&weights) {
            for (sum, pixel) in line.iter_mut().zip(row) {
                *sum += f32::from(*pixel) * weight;
            }
        }
        for (first, weights) in &columns {
            let sum: f32 = line[*first..].iter().zip(weights).map(|(p, w)| p * w).sum();
            out.push(f64::from(sum.round().clamp(0.0, 255.0)));
        }
    }
    out
}
fn pack(bits: impl Iterator<Item = bool>) -> u64 {
    bits.fold(0, |value, bit| (value << 1) | u64::from(bit))
}
fn phash(gray: &GrayImage) -> u64 {
    const N: usize = 32;
    let pixels = scaled(gray, N, N);
    let wave = |k: usize, n: usize| (PI * k as f64 * (2 * n + 1) as f64 / (2 * N) as f64).cos();
    let mut low = Vec::with_capacity(64);
    for v in 0..8 {
        for u in 0..8 {
            let mut sum = 0.0;
            for y in 0..N {
                let line: f64 = (0..N).map(|x| pixels[y * N + x] * wave(u, x)).sum();
                sum += line * wave(v, y);
            }
            low.push(sum);
        }
    }
    let mut order = low.clone();
    order.sort_by(f64::total_cmp);
    let median = (order[31] + order[32]) / 2.0;
    pack(low.into_iter().map(|value| value > median))
}
pub fn hashes(payload: &[u8]) -> Result<PerceptualHashes> {
    let picture = if payload.starts_with(&[0xff, 0xd8]) {
        raster(payload, ImageFormat::Jpeg)?
    } else if payload.starts_with(b"\x89PNG") {
        raster(payload, ImageFormat::Png)?
    } else if payload.starts_with(b"RIFF") {
        raster(payload, ImageFormat::WebP)?
    } else {
        heif(payload)?
    };
    let gray = luma(&picture);
    let small = scaled(&gray, 8, 8);
    let mean = small.iter().sum::<f64>() / 64.0;
    let wide = scaled(&gray, 9, 8);
    Ok(PerceptualHashes {
        phash: phash(&gray),
        dhash: pack((0..64).map(|i| wide[i / 8 * 9 + i % 8 + 1] > wide[i / 8 * 9 + i % 8])),
        ahash: pack(small.into_iter().map(|value| value > mean)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn encoded(picture: &GrayImage) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        picture.write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    }
    fn scene(width: u32, height: u32) -> GrayImage {
        GrayImage::from_fn(width, height, |x, y| {
            let (x, y) = (
                f64::from(x) / f64::from(width),
                f64::from(y) / f64::from(height),
            );
            image::Luma([(128.0 + 60.0 * (7.0 * x).sin() + 60.0 * (5.0 * y * y + x).cos()) as u8])
        })
    }
    #[test]
    fn gradient_bits_follow_layout() {
        let rising = GrayImage::from_fn(90, 80, |x, _| image::Luma([(x * 2) as u8]));
        let found = hashes(&encoded(&rising)).unwrap();
        assert_eq!(found.dhash, u64::MAX);
        assert_eq!(found.ahash, 0x0f0f_0f0f_0f0f_0f0f);
    }
    #[test]
    fn resized_copy_is_near_and_other_picture_is_far() {
        let base = hashes(&encoded(&scene(640, 800))).unwrap();
        let copy = hashes(&encoded(&scene(320, 400))).unwrap();
        let other = hashes(&encoded(&image::imageops::rotate90(&scene(640, 800)))).unwrap();
        assert!((base.phash ^ copy.phash).count_ones() <= 4);
        assert!((base.phash ^ other.phash).count_ones() > 12);
        assert_eq!(base.phash.count_ones(), 32);
    }
    #[test]
    fn broken_bytes_are_refused() {
        assert!(hashes(b"\xff\xd8broken").is_err());
    }
}
