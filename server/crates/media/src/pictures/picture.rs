//! A photo as it is looked at: decoded within limits and turned upright.
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use muselens_core::{Error, Result};
use std::io::Cursor;

/// The longest side, and the memory for one photo. Enough for 200 megapixels.
const LONGEST: u32 = 65_535;
const MEMORY: u64 = 1024 * 1024 * 1024;

fn invalid() -> Error {
    Error::conflict("Image could not be decoded.")
}
fn raster(payload: &[u8], format: ImageFormat) -> Result<DynamicImage> {
    let mut reader = ImageReader::with_format(Cursor::new(payload), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(LONGEST);
    limits.max_image_height = Some(LONGEST);
    limits.max_alloc = Some(MEMORY);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| invalid())?;
    let orientation = decoder.orientation().map_err(|_| invalid())?;
    let mut picture = DynamicImage::from_decoder(decoder).map_err(|_| invalid())?;
    picture.apply_orientation(orientation);
    Ok(picture)
}
#[cfg(feature = "decoders")]
fn heif(payload: &[u8]) -> Result<DynamicImage> {
    use libheif_rs::{ColorSpace, HeifContext, LibHeif, RgbChroma};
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
#[cfg(not(feature = "decoders"))]
fn heif(_: &[u8]) -> Result<DynamicImage> {
    Err(invalid())
}

/// By what the bytes are, not by the name of the file.
pub fn upright(payload: &[u8]) -> Result<DynamicImage> {
    if payload.starts_with(&[0xff, 0xd8]) {
        raster(payload, ImageFormat::Jpeg)
    } else if payload.starts_with(b"\x89PNG") {
        raster(payload, ImageFormat::Png)
    } else if payload.starts_with(b"RIFF") {
        raster(payload, ImageFormat::WebP)
    } else {
        heif(payload)
    }
}
