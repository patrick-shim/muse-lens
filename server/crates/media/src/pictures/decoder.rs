//! Strict native image adapters. Decoding never rewrites the original bytes.
use crate::base::bytes::hash_bytes;
use image::{
    AnimationDecoder, ImageDecoder, ImageFormat, ImageReader, Limits, metadata::Orientation,
};
use libheif_rs::{
    ColorSpace, CompressionFormat, DecodingOptions, HeifContext, HeifErrorCode, LibHeif, RgbChroma,
};
use muselens_core::{
    Error, Result,
    photos::media::{ByteIdentity, ImageInspector, SimilarityHashes, VerifiedImageMetadata},
};
use sha2::{Digest, Sha256};
use std::io::Cursor;

const MAX_SEQUENCE_FRAMES: u32 = 10_000;
const MAX_SEQUENCE_PIXELS: u64 = 512_000_000;
const MAX_ADDITIONAL_FRAME_PIXELS: u64 = 128_000_000;
const MAX_NATIVE_ALLOCATION: u64 = 1024 * 1024 * 1024;

#[derive(Clone, Default)]
pub struct NativeImageInspector;
struct PixelFacts {
    width: u32,
    height: u32,
    format: &'static str,
    mime: &'static str,
    suffix: &'static str,
    color: String,
    bits: u8,
    alpha: bool,
    frames: u32,
    exif: Option<Vec<u8>>,
    icc: Option<Vec<u8>>,
    version: String,
}
fn invalid() -> Error {
    Error::conflict("Image bytes are not a valid supported image.")
}
fn bounded(width: u32, height: u32, maximum: u64) -> Result<()> {
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > maximum {
        return Err(Error::conflict("Decoded image dimensions exceed policy."));
    }
    Ok(())
}
fn orientation(exif: Option<&[u8]>) -> Option<u8> {
    exif.and_then(|data| {
        Orientation::from_exif_chunk(data.strip_prefix(b"Exif\0\0").unwrap_or(data))
    })
    .map(Orientation::to_exif)
}
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0_u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ if crc & 1 != 0 { 0xedb8_8320 } else { 0 };
        }
    }
    !crc
}
fn png_container(payload: &[u8]) -> Result<u32> {
    if payload.get(..8) != Some(b"\x89PNG\r\n\x1a\n") {
        return Err(invalid());
    }
    let mut offset = 8usize;
    let mut declared = None;
    let mut observed = 0u32;
    let mut ended = false;
    while offset < payload.len() {
        let header = payload
            .get(offset..offset.checked_add(8).ok_or_else(invalid)?)
            .ok_or_else(invalid)?;
        let size = u32::from_be_bytes(header[..4].try_into().map_err(|_| invalid())?) as usize;
        let end = offset
            .checked_add(12)
            .and_then(|v| v.checked_add(size))
            .ok_or_else(invalid)?;
        let chunk = payload.get(offset + 4..end - 4).ok_or_else(invalid)?;
        let expected = u32::from_be_bytes(
            payload
                .get(end - 4..end)
                .ok_or_else(invalid)?
                .try_into()
                .map_err(|_| invalid())?,
        );
        if crc32(chunk) != expected {
            return Err(invalid());
        }
        match &header[4..8] {
            b"acTL" => {
                if size != 8 {
                    return Err(invalid());
                }
                declared = Some(u32::from_be_bytes(
                    chunk[4..8].try_into().map_err(|_| invalid())?,
                ));
            }
            b"fcTL" => observed = observed.checked_add(1).ok_or_else(invalid)?,
            b"IEND" => {
                if size != 0 || end != payload.len() {
                    return Err(invalid());
                }
                ended = true;
            }
            _ => (),
        }
        offset = end;
    }
    if !ended || declared.is_some_and(|count| count == 0 || count != observed) {
        return Err(invalid());
    }
    Ok(declared.unwrap_or(1))
}
fn webp_container(payload: &[u8]) -> Result<u32> {
    if payload.get(..4) != Some(b"RIFF") || payload.get(8..12) != Some(b"WEBP") {
        return Err(invalid());
    }
    let size = u32::from_le_bytes(
        payload
            .get(4..8)
            .ok_or_else(invalid)?
            .try_into()
            .map_err(|_| invalid())?,
    ) as usize;
    if size.checked_add(8) != Some(payload.len()) {
        return Err(invalid());
    }
    let mut offset = 12usize;
    let mut frames = 0u32;
    while offset < payload.len() {
        let header = payload
            .get(offset..offset.checked_add(8).ok_or_else(invalid)?)
            .ok_or_else(invalid)?;
        let size = u32::from_le_bytes(header[4..8].try_into().map_err(|_| invalid())?) as usize;
        let end = offset
            .checked_add(8)
            .and_then(|v| v.checked_add(size))
            .and_then(|v| v.checked_add(size % 2))
            .ok_or_else(invalid)?;
        if end > payload.len() {
            return Err(invalid());
        }
        if &header[..4] == b"ANMF" {
            frames = frames.checked_add(1).ok_or_else(invalid)?;
        }
        offset = end;
    }
    Ok(frames.max(1))
}
fn jpeg(payload: &[u8], maximum: u64) -> Result<PixelFacts> {
    use zune_core::{
        bytestream::ZCursor, colorspace::ColorSpace as ZuneColor, options::DecoderOptions,
    };
    if !payload.windows(2).any(|marker| marker == [0xff, 0xd9]) {
        return Err(invalid());
    }
    let options = DecoderOptions::default()
        .set_strict_mode(true)
        .set_max_width(maximum.min(65535) as usize)
        .set_max_height(maximum.min(65535) as usize);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(payload), options);
    decoder.decode_headers().map_err(|_| invalid())?;
    let info = decoder.info().ok_or_else(invalid)?;
    bounded(u32::from(info.width), u32::from(info.height), maximum)?;
    let wanted = decoder.output_buffer_size().ok_or_else(invalid)?;
    if wanted as u64 > maximum.saturating_mul(4) {
        return Err(invalid());
    }
    let pixels = decoder.decode().map_err(|_| invalid())?;
    if pixels.len() != wanted {
        return Err(invalid());
    }
    let color = match decoder.input_colorspace() {
        Some(ZuneColor::Luma) => "L",
        Some(ZuneColor::CMYK) => "CMYK",
        _ => "RGB",
    };
    Ok(PixelFacts {
        width: u32::from(info.width),
        height: u32::from(info.height),
        format: "JPEG",
        mime: "image/jpeg",
        suffix: ".jpg",
        color: color.into(),
        bits: 8,
        alpha: false,
        frames: 1,
        exif: decoder.exif().cloned(),
        icc: decoder.icc_profile(),
        version: "zune-jpeg/0.5.5 strict".into(),
    })
}
fn sequence_count(frames: impl Iterator<Item = image::ImageResult<image::Frame>>) -> Result<u32> {
    let mut count = 0u32;
    let mut pixels = 0u64;
    for frame in frames {
        let frame = frame.map_err(|_| invalid())?;
        let buffer = frame.buffer();
        bounded(buffer.width(), buffer.height(), MAX_ADDITIONAL_FRAME_PIXELS)?;
        count = count.checked_add(1).ok_or_else(invalid)?;
        pixels = pixels
            .checked_add(u64::from(buffer.width()) * u64::from(buffer.height()))
            .ok_or_else(invalid)?;
        if count > MAX_SEQUENCE_FRAMES || pixels > MAX_SEQUENCE_PIXELS {
            return Err(Error::conflict(
                "Image sequence exceeds the verifier resource budget.",
            ));
        }
    }
    if count == 0 {
        return Err(invalid());
    }
    Ok(count)
}
fn validate_raster_sequence(payload: &[u8], format: ImageFormat, expected: u32) -> Result<()> {
    if expected <= 1 {
        return Ok(());
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_ADDITIONAL_FRAME_PIXELS as u32);
    limits.max_image_height = limits.max_image_width;
    limits.max_alloc = Some(MAX_NATIVE_ALLOCATION);
    let count = match format {
        ImageFormat::Png => {
            let decoder = image::codecs::png::PngDecoder::with_limits(Cursor::new(payload), limits)
                .map_err(|_| invalid())?;
            let (width, height) = decoder.dimensions();
            bounded(width, height, MAX_ADDITIONAL_FRAME_PIXELS)?;
            sequence_count(decoder.apng().map_err(|_| invalid())?.into_frames())?
        }
        ImageFormat::WebP => {
            let mut decoder = image::codecs::webp::WebPDecoder::new(Cursor::new(payload))
                .map_err(|_| invalid())?;
            decoder.set_limits(limits).map_err(|_| invalid())?;
            let (width, height) = decoder.dimensions();
            bounded(width, height, MAX_ADDITIONAL_FRAME_PIXELS)?;
            sequence_count(decoder.into_frames())?
        }
        _ => return Err(invalid()),
    };
    if count != expected {
        return Err(invalid());
    }
    Ok(())
}
fn raster(payload: &[u8], format: ImageFormat, maximum: u64) -> Result<PixelFacts> {
    let frames = match format {
        ImageFormat::Png => png_container(payload)?,
        ImageFormat::WebP => webp_container(payload)?,
        _ => return Err(invalid()),
    };
    let mut reader = ImageReader::with_format(Cursor::new(payload), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(maximum.min(u64::from(u32::MAX)) as u32);
    limits.max_image_height = limits.max_image_width;
    limits.max_alloc = Some(maximum.saturating_mul(16).min(MAX_NATIVE_ALLOCATION));
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| invalid())?;
    let (width, height) = decoder.dimensions();
    bounded(width, height, maximum)?;
    let color = decoder.color_type();
    let exif = decoder.exif_metadata().map_err(|_| invalid())?;
    let icc = decoder.icc_profile().map_err(|_| invalid())?;
    let pixels = image::DynamicImage::from_decoder(decoder).map_err(|_| invalid())?;
    if pixels.width() != width || pixels.height() != height {
        return Err(invalid());
    }
    validate_raster_sequence(payload, format, frames)?;
    let (format, mime, suffix) = if format == ImageFormat::Png {
        ("PNG", "image/png", ".png")
    } else {
        ("WEBP", "image/webp", ".webp")
    };
    let color_mode = match color {
        image::ColorType::L8 => "L",
        image::ColorType::La8 => "LA",
        image::ColorType::L16 => "I;16",
        image::ColorType::Rgb8 => "RGB",
        image::ColorType::Rgba8 => "RGBA",
        image::ColorType::Rgb16 => "RGB;16",
        image::ColorType::Rgba16 => "RGBA;16",
        _ => "unknown",
    };
    Ok(PixelFacts {
        width,
        height,
        format,
        mime,
        suffix,
        color: color_mode.into(),
        bits: (color.bits_per_pixel() / u16::from(color.channel_count())) as u8,
        alpha: color.has_alpha(),
        frames,
        exif,
        icc,
        version: "image/0.25.10".into(),
    })
}
fn iso_brands(payload: &[u8]) -> Result<bool> {
    let mut offset = 0usize;
    let mut avif = false;
    let mut found = false;
    while offset < payload.len() {
        let header = payload
            .get(offset..offset.checked_add(8).ok_or_else(invalid)?)
            .ok_or_else(invalid)?;
        let small = u32::from_be_bytes(header[..4].try_into().map_err(|_| invalid())?);
        let (size, header_size) = if small == 1 {
            (
                u64::from_be_bytes(
                    payload
                        .get(offset + 8..offset + 16)
                        .ok_or_else(invalid)?
                        .try_into()
                        .map_err(|_| invalid())?,
                ),
                16usize,
            )
        } else if small == 0 {
            ((payload.len() - offset) as u64, 8)
        } else {
            (u64::from(small), 8)
        };
        let size = usize::try_from(size).map_err(|_| invalid())?;
        let end = offset.checked_add(size).ok_or_else(invalid)?;
        if size < header_size || end > payload.len() {
            return Err(invalid());
        }
        if &header[4..8] == b"ftyp" {
            let file_type = payload.get(offset + header_size..end).ok_or_else(invalid)?;
            // ISO BMFF stores major_brand, minor_version, then compatible_brands.
            // The version word is arbitrary numeric data and is never a brand.
            if file_type.len() < 8 || (file_type.len() - 8) % 4 != 0 {
                return Err(invalid());
            }
            found = true;
            for brand in std::iter::once(&file_type[..4]).chain(file_type[8..].chunks_exact(4)) {
                if brand == b"avif" || brand == b"avis" {
                    avif = true;
                }
            }
        }
        offset = end;
    }
    if !found {
        return Err(invalid());
    }
    Ok(avif)
}
fn heif(payload: &[u8], maximum: u64) -> Result<PixelFacts> {
    let avif = iso_brands(payload)?;
    let library = LibHeif::new_checked()
        .map_err(|_| Error::unavailable("Native HEIF plugins are unavailable."))?;
    let mut context = HeifContext::new().map_err(|_| invalid())?;
    let mut limits = context.security_limits();
    limits.set_max_image_size_pixels(maximum.max(MAX_ADDITIONAL_FRAME_PIXELS));
    limits.set_max_memory_block_size(MAX_NATIVE_ALLOCATION);
    context
        .set_security_limits(&limits)
        .map_err(|_| invalid())?;
    context.set_max_decoding_threads(0);
    context.read_bytes(payload).map_err(|_| invalid())?;
    let handle = context.primary_image_handle().map_err(|_| invalid())?;
    bounded(handle.width(), handle.height(), maximum)?;
    let mut options = DecodingOptions::new().ok_or_else(invalid)?;
    options.set_strict_decoding(true);
    let pixels = library
        .decode(&handle, ColorSpace::Rgb(RgbChroma::Rgb), Some(options))
        .map_err(|_| invalid())?;
    bounded(pixels.width(), pixels.height(), maximum)?;
    if pixels.width() != handle.width()
        || pixels.height() != handle.height()
        || pixels.planes().interleaved.is_none()
    {
        return Err(invalid());
    }
    let count = handle.number_of_metadata_blocks(0);
    if !(0..=4096).contains(&count) {
        return Err(invalid());
    }
    let mut ids = vec![0; count as usize];
    handle.metadata_block_ids(&mut ids, 0);
    let mut exif = None;
    for id in ids {
        if handle.metadata_type(id) == Some("Exif") {
            if handle.metadata_size(id) > 16 * 1024 * 1024 {
                return Err(invalid());
            }
            let raw = handle.metadata(id).map_err(|_| invalid())?;
            let offset = raw
                .get(..4)
                .and_then(|bytes| bytes.try_into().ok())
                .map(u32::from_be_bytes)
                .map(|v| v as usize + 4)
                .ok_or_else(invalid)?;
            exif = Some(raw.get(offset..).ok_or_else(invalid)?.to_vec());
            break;
        }
    }
    let frames = if context.has_sequence() {
        let track = context.track(0).ok_or_else(invalid)?;
        let resolution = track.image_resolution().map_err(|_| invalid())?;
        bounded(
            u32::from(resolution.width),
            u32::from(resolution.height),
            MAX_ADDITIONAL_FRAME_PIXELS,
        )?;
        let mut frame_count = 0u32;
        let mut decoded_pixels = 0u64;
        loop {
            let mut options = DecodingOptions::new().ok_or_else(invalid)?;
            options.set_strict_decoding(true);
            match track.decode_next_image(ColorSpace::Rgb(RgbChroma::Rgb), Some(options)) {
                Ok(frame) => {
                    bounded(frame.width(), frame.height(), MAX_ADDITIONAL_FRAME_PIXELS)?;
                    decoded_pixels = decoded_pixels
                        .checked_add(u64::from(frame.width()) * u64::from(frame.height()))
                        .ok_or_else(invalid)?;
                    frame_count = frame_count.checked_add(1).ok_or_else(invalid)?;
                    if decoded_pixels > MAX_SEQUENCE_PIXELS
                        || frame_count > MAX_SEQUENCE_FRAMES
                        || frame.planes().interleaved.is_none()
                    {
                        return Err(Error::conflict(
                            "Image sequence exceeds the verifier resource budget.",
                        ));
                    }
                }
                Err(error) if matches!(error.code, HeifErrorCode::EndOfSequence) => break,
                Err(_) => return Err(invalid()),
            }
        }
        if frame_count == 0 {
            return Err(invalid());
        }
        frame_count
    } else {
        let ids = context.image_ids();
        let count = u32::try_from(ids.len()).map_err(|_| invalid())?;
        if count > MAX_SEQUENCE_FRAMES {
            return Err(invalid());
        }
        let mut decoded_pixels = u64::from(handle.width()) * u64::from(handle.height());
        for id in ids {
            let item = context.image_handle(id).map_err(|_| invalid())?;
            if item.is_primary() {
                continue;
            }
            bounded(item.width(), item.height(), MAX_ADDITIONAL_FRAME_PIXELS)?;
            decoded_pixels = decoded_pixels
                .checked_add(u64::from(item.width()) * u64::from(item.height()))
                .ok_or_else(invalid)?;
            if decoded_pixels > MAX_SEQUENCE_PIXELS {
                return Err(Error::conflict(
                    "Image collection exceeds the verifier resource budget.",
                ));
            }
            let mut options = DecodingOptions::new().ok_or_else(invalid)?;
            options.set_strict_decoding(true);
            let frame = library
                .decode(&item, ColorSpace::Rgb(RgbChroma::Rgb), Some(options))
                .map_err(|_| invalid())?;
            if frame.width() != item.width()
                || frame.height() != item.height()
                || frame.planes().interleaved.is_none()
            {
                return Err(invalid());
            }
        }
        // Top-level still images are a collection, not a timed sequence. Every
        // item above is validated, but only the primary image is this metadata's
        // subject; collection cardinality must never advertise animation.
        1
    };
    let version = library.version();
    Ok(PixelFacts {
        width: handle.width(),
        height: handle.height(),
        format: if avif { "AVIF" } else { "HEIF" },
        mime: if avif { "image/avif" } else { "image/heif" },
        suffix: if avif { ".avif" } else { ".heif" },
        color: if handle.has_alpha_channel() {
            "RGBA".into()
        } else {
            "RGB".into()
        },
        bits: handle.luma_bits_per_pixel(),
        alpha: handle.has_alpha_channel(),
        frames,
        exif,
        icc: handle.color_profile_raw().map(|profile| profile.data),
        version: format!(
            "libheif-rs/3.0.0 libheif/{}.{}.{}",
            version[0], version[1], version[2]
        ),
    })
}
impl ImageInspector for NativeImageInspector {
    fn finds_similarity(&self) -> bool {
        true
    }
    fn similarity(&self, payload: &[u8]) -> Option<SimilarityHashes> {
        let hashes = crate::pictures::perceptual::hashes(payload).ok()?;
        Some(SimilarityHashes {
            profile: crate::pictures::perceptual::PROFILE.into(),
            phash: hashes.phash,
            dhash: hashes.dhash,
            ahash: hashes.ahash,
        })
    }
    fn validate_support(&self, accepted: &[String]) -> Result<()> {
        let library = LibHeif::new_checked()
            .map_err(|_| Error::unavailable("Native image codecs are unavailable."))?;
        for mime in accepted {
            match mime.as_str() {
                "image/jpeg" | "image/png" | "image/webp" => (),
                "image/heic" | "image/heif"
                    if !library
                        .decoder_descriptors(16, Some(CompressionFormat::Hevc))
                        .is_empty() => {}
                "image/avif"
                    if !library
                        .decoder_descriptors(16, Some(CompressionFormat::Av1))
                        .is_empty() => {}
                _ => {
                    return Err(Error::unavailable(
                        "Configured image decoding support is unavailable.",
                    ));
                }
            }
        }
        Ok(())
    }
    fn inspect(
        &self,
        payload: &[u8],
        identity: &ByteIdentity,
        file_mtime_ns: i64,
        declared: &str,
        accepted: &[String],
        maximum: u64,
    ) -> Result<VerifiedImageMetadata> {
        identity.validate()?;
        if hash_bytes(payload)? != *identity || !accepted.iter().any(|mime| mime == declared) {
            return Err(invalid());
        }
        let facts = if payload.starts_with(&[0xff, 0xd8]) {
            jpeg(payload, maximum)?
        } else if payload.starts_with(b"\x89PNG") {
            raster(payload, ImageFormat::Png, maximum)?
        } else if payload.starts_with(b"RIFF") {
            raster(payload, ImageFormat::WebP, maximum)?
        } else {
            heif(payload, maximum)?
        };
        let heif_equivalent =
            ["image/heif", "image/heic"].contains(&declared) && facts.mime == "image/heif";
        if facts.mime != declared && !heif_equivalent {
            return Err(Error::conflict(
                "Declared and decoded image MIME types disagree.",
            ));
        }
        let orientation = orientation(facts.exif.as_deref());
        let (display_width, display_height) = if orientation.is_some_and(|v| (5..=8).contains(&v)) {
            (facts.height, facts.width)
        } else {
            (facts.width, facts.height)
        };
        Ok(VerifiedImageMetadata {
            byte_identity: identity.clone(),
            detected_mime_type: facts.mime.into(),
            image_format: facts.format.into(),
            pixel_width: facts.width,
            pixel_height: facts.height,
            display_width,
            display_height,
            color_mode: facts.color,
            bits_per_channel: Some(facts.bits),
            has_alpha: facts.alpha,
            frame_count: facts.frames,
            is_animated: facts.frames > 1,
            exif_orientation: orientation,
            exif_present: facts.exif.as_ref().is_some_and(|v| !v.is_empty()),
            exif_sha256: facts
                .exif
                .filter(|v| !v.is_empty())
                .map(|v| hex::encode(Sha256::digest(v))),
            icc_profile_sha256: facts
                .icc
                .filter(|v| !v.is_empty())
                .map(|v| hex::encode(Sha256::digest(v))),
            file_mtime_ns,
            metadata_extractor: "muselens-native-image".into(),
            metadata_extractor_version: facts.version,
            metadata_error: None,
            file_suffix: facts.suffix.into(),
        })
    }
}
