#![cfg(feature = "decoders")]
use std::{io::Cursor, sync::Mutex};
static ENCODER_LOCK: Mutex<()> = Mutex::new(());
use image::{DynamicImage, ImageFormat, RgbImage};
use libheif_rs::{
    Channel, ColorSpace, CompressionFormat, EncoderParameterValue, HeifContext, Image, LibHeif,
    RgbChroma,
};
use muselens_core::photos::media::{
    AnalysisDecision, AnalysisPolicy, AnalysisResult, HumanFilter, ImageInspector, ImageMetadata,
    ProcessingReport, verified_outcome,
};
use muselens_media::{base::bytes::hash_bytes, pictures::decoder::NativeImageInspector};

fn accepted() -> Vec<String> {
    [
        "image/jpeg",
        "image/png",
        "image/webp",
        "image/heic",
        "image/heif",
        "image/avif",
    ]
    .map(str::to_owned)
    .to_vec()
}
fn raster(format: ImageFormat) -> Vec<u8> {
    let image = DynamicImage::ImageRgb8(RgbImage::from_fn(16, 12, |x, y| {
        image::Rgb([(x * 7) as u8, (y * 11) as u8, 123])
    }));
    let mut destination = Cursor::new(Vec::new());
    image.write_to(&mut destination, format).unwrap();
    destination.into_inner()
}
fn iso(format: CompressionFormat) -> Vec<u8> {
    iso_collection(format, 1)
}
fn iso_collection(format: CompressionFormat, count: usize) -> Vec<u8> {
    let _encoder_lock = ENCODER_LOCK.lock().unwrap();
    let library = LibHeif::new_checked().unwrap();
    let mut encoder = library
        .encoder_for_format(format)
        .expect("libheif needs its encoder for this format");
    if format == CompressionFormat::Hevc {
        encoder
            .set_parameter_value("x265:pools", EncoderParameterValue::String("none".into()))
            .unwrap();
    }
    let mut image = Image::new(16, 12, ColorSpace::Rgb(RgbChroma::Rgb)).unwrap();
    image.create_plane(Channel::Interleaved, 16, 12, 8).unwrap();
    let mut planes = image.planes_mut();
    let plane = planes.interleaved.as_mut().unwrap();
    for y in 0..12 {
        for x in 0..16 {
            let offset = y * plane.stride + x * 3;
            plane.data[offset..offset + 3].copy_from_slice(&[(x * 7) as u8, (y * 11) as u8, 123]);
        }
    }
    let mut context = HeifContext::new().unwrap();
    for _ in 0..count {
        context.encode_image(&image, &mut encoder, None).unwrap();
    }
    context.write_to_bytes().unwrap()
}
#[test]
fn multiple_still_heif_items_are_verified_without_claiming_animation() {
    let payload = iso_collection(CompressionFormat::Hevc, 2);
    let mut context = HeifContext::new().unwrap();
    context.read_bytes(&payload).unwrap();
    assert!(!context.has_sequence());
    assert_eq!(context.image_ids().len(), 2);
    let identity = hash_bytes(&payload).unwrap();
    let metadata = NativeImageInspector
        .inspect(&payload, &identity, 0, "image/heif", &accepted(), 10_000)
        .unwrap();
    assert_eq!(metadata.frame_count, 1);
    assert!(!metadata.is_animated);
    assert_eq!((metadata.pixel_width, metadata.pixel_height), (16, 12));
    assert_eq!(metadata.byte_identity, identity);
}
#[test]
fn every_advertised_mime_has_a_real_native_decoder_and_correct_original_identity() {
    let inspector = NativeImageInspector;
    inspector.validate_support(&accepted()).unwrap();
    let fixtures = [
        (raster(ImageFormat::Jpeg), "image/jpeg", "JPEG"),
        (raster(ImageFormat::Png), "image/png", "PNG"),
        (raster(ImageFormat::WebP), "image/webp", "WEBP"),
        (iso(CompressionFormat::Hevc), "image/heic", "HEIF"),
        (iso(CompressionFormat::Hevc), "image/heif", "HEIF"),
        (iso(CompressionFormat::Av1), "image/avif", "AVIF"),
    ];
    for (payload, mime, format) in fixtures {
        let identity = hash_bytes(&payload).unwrap();
        let metadata = inspector
            .inspect(&payload, &identity, 123, mime, &accepted(), 10_000)
            .unwrap();
        assert_eq!(metadata.byte_identity, identity);
        assert_eq!(metadata.image_format, format);
        assert_eq!((metadata.pixel_width, metadata.pixel_height), (16, 12));
        assert_eq!(metadata.frame_count, 1);
        assert!(!metadata.is_animated);
        assert_eq!(metadata.file_mtime_ns, 123);
        assert_eq!(metadata.metadata_extractor, "muselens-native-image");
        assert!(metadata.metadata_error.is_none());
        let policy = AnalysisPolicy::create(HumanFilter::default()).unwrap();
        let report = ProcessingReport {
            report_id: uuid::Uuid::new_v4().to_string(),
            byte_identity: identity,
            metadata: ImageMetadata {
                width: 16,
                height: 12,
                format: if mime == "image/heic" {
                    "HEIC".into()
                } else {
                    metadata.image_format.clone()
                },
                mime_type: mime.into(),
                file_suffix: if mime == "image/heic" {
                    ".heic".into()
                } else {
                    metadata.file_suffix.clone()
                },
            },
            analysis: AnalysisResult {
                decision: AnalysisDecision::Human,
                had_error: false,
                policy_sha256: policy.policy_sha256.clone(),
                model_manifest_sha256: policy.model_manifest_sha256.clone(),
                analyzer_version: policy.analyzer_version.clone(),
                decision_policy_version: policy.decision_policy_version.clone(),
                runtime_provider: "opencv_cpu".into(),
                runtime_versions: serde_json::json!({}),
                evidence: serde_json::json!({}),
                wanted: false,
            },
        };
        let raw_report = report.clone();
        let digest = report.sha256().unwrap();
        let outcome = verified_outcome(&report, &policy, &metadata)
            .expect("Every advertised native MIME must also accept its valid report contract");
        assert_eq!(outcome.detection["report_sha256"], digest);
        assert_eq!(report, raw_report);
    }
}
#[test]
fn strict_jpeg_refuses_truncation_and_declared_mime_mismatch() {
    let inspector = NativeImageInspector;
    let jpeg = raster(ImageFormat::Jpeg);
    let truncated = &jpeg[..jpeg.len() - 8];
    let identity = hash_bytes(truncated).unwrap();
    assert!(
        inspector
            .inspect(truncated, &identity, 0, "image/jpeg", &accepted(), 10_000)
            .is_err()
    );
    let identity = hash_bytes(&jpeg).unwrap();
    assert!(
        inspector
            .inspect(&jpeg, &identity, 0, "image/png", &accepted(), 10_000)
            .is_err()
    );
}
#[test]
fn pixel_limits_apply_before_decoding_and_encoded_bytes_are_not_trusted_for_hashes() {
    let inspector = NativeImageInspector;
    let png = raster(ImageFormat::Png);
    let identity = hash_bytes(&png).unwrap();
    assert!(
        inspector
            .inspect(&png, &identity, 0, "image/png", &accepted(), 191)
            .is_err()
    );
    let mut changed = png.clone();
    let index = changed.len() / 2;
    changed[index] ^= 1;
    assert!(
        inspector
            .inspect(&changed, &identity, 0, "image/png", &accepted(), 10_000)
            .is_err()
    );
}
#[test]
fn malformed_container_or_missing_pixel_bytes_never_produces_verified_metadata() {
    let inspector = NativeImageInspector;
    for (mut payload, mime) in [
        (raster(ImageFormat::Png), "image/png"),
        (raster(ImageFormat::WebP), "image/webp"),
        (iso(CompressionFormat::Av1), "image/avif"),
    ] {
        payload.truncate(payload.len() - 7);
        let identity = hash_bytes(&payload).unwrap();
        assert!(
            inspector
                .inspect(&payload, &identity, 0, mime, &accepted(), 10_000)
                .is_err()
        );
    }
}

#[test]
fn real_sequences_have_honest_frame_counts_and_separate_primary_pixel_policy() {
    let inspector = NativeImageInspector;
    for (payload, mime) in [
        (
            include_bytes!("fixtures/two-frame.avif").as_slice(),
            "image/avif",
        ),
        (
            include_bytes!("fixtures/two-frame.png").as_slice(),
            "image/png",
        ),
        (
            include_bytes!("fixtures/two-frame.webp").as_slice(),
            "image/webp",
        ),
    ] {
        let identity = hash_bytes(payload).unwrap();
        let metadata = inspector
            .inspect(payload, &identity, 0, mime, &accepted(), 256)
            .unwrap();
        assert_eq!((metadata.pixel_width, metadata.pixel_height), (16, 16));
        assert_eq!(metadata.frame_count, 2);
        assert!(metadata.is_animated);
        assert!(
            inspector
                .inspect(payload, &identity, 0, mime, &accepted(), 255)
                .is_err()
        );
    }
}
#[test]
fn exif_orientation_and_raw_metadata_hash_are_reported_without_rewriting_bytes() {
    use image::{ExtendedColorType, ImageEncoder};
    use sha2::{Digest, Sha256};
    let exif=b"II\x2a\x00\x08\x00\x00\x00\x01\x00\x12\x01\x03\x00\x01\x00\x00\x00\x06\x00\x00\x00\x00\x00\x00\x00".to_vec();
    let pixels = vec![123; 16 * 12 * 3];
    let mut jpeg = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new(&mut jpeg);
    encoder.set_exif_metadata(exif.clone()).unwrap();
    encoder
        .write_image(&pixels, 16, 12, ExtendedColorType::Rgb8)
        .unwrap();
    let mut png = Vec::new();
    let mut encoder = image::codecs::png::PngEncoder::new(&mut png);
    encoder.set_exif_metadata(exif.clone()).unwrap();
    encoder
        .write_image(&pixels, 16, 12, ExtendedColorType::Rgb8)
        .unwrap();
    for (payload, mime) in [(jpeg, "image/jpeg"), (png, "image/png")] {
        let identity = hash_bytes(&payload).unwrap();
        let metadata = NativeImageInspector
            .inspect(&payload, &identity, 0, mime, &accepted(), 10_000)
            .unwrap();
        assert_eq!(metadata.exif_orientation, Some(6));
        assert!(metadata.exif_present);
        assert_eq!(
            metadata.exif_sha256,
            Some(hex::encode(Sha256::digest(&exif)))
        );
        assert_eq!((metadata.pixel_width, metadata.pixel_height), (16, 12));
        assert_eq!((metadata.display_width, metadata.display_height), (12, 16));
        assert_eq!(metadata.byte_identity, identity);
    }
}
#[test]
fn corrupt_later_apng_frame_fails_even_when_primary_pixels_and_all_chunk_crcs_are_valid() {
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for byte in bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ if crc & 1 != 0 { 0xedb8_8320 } else { 0 };
            }
        }
        !crc
    }
    let mut payload = include_bytes!("fixtures/two-frame.png").to_vec();
    let mut offset = 8;
    let mut corrupted = false;
    while offset < payload.len() {
        let size = u32::from_be_bytes(payload[offset..offset + 4].try_into().unwrap()) as usize;
        let end = offset + 12 + size;
        if &payload[offset + 4..offset + 8] == b"fdAT" {
            payload[offset + 12..end - 4].fill(0);
            let crc = crc32(&payload[offset + 4..end - 4]);
            payload[end - 4..end].copy_from_slice(&crc.to_be_bytes());
            corrupted = true;
            break;
        }
        offset = end;
    }
    assert!(corrupted);
    let identity = hash_bytes(&payload).unwrap();
    assert!(
        NativeImageInspector
            .inspect(&payload, &identity, 0, "image/png", &accepted(), 10_000)
            .is_err()
    );
}

#[test]
fn ftyp_minor_version_never_changes_the_independently_detected_image_family() {
    let payload = iso(CompressionFormat::Hevc);
    assert_eq!(&payload[4..8], b"ftyp");
    for minor_version in [b"avif", b"avis"] {
        let mut payload = payload.clone();
        payload[12..16].copy_from_slice(minor_version);
        let identity = hash_bytes(&payload).unwrap();
        let metadata = NativeImageInspector
            .inspect(&payload, &identity, 0, "image/heif", &accepted(), 10_000)
            .expect("The minor version word cannot advertise AVIF compatibility");
        assert_eq!(metadata.image_format, "HEIF");
        assert_eq!(metadata.detected_mime_type, "image/heif");
        assert!(
            NativeImageInspector
                .inspect(&payload, &identity, 0, "image/avif", &accepted(), 10_000)
                .is_err()
        );
    }
    let mut payload = iso(CompressionFormat::Av1);
    assert_eq!(&payload[4..8], b"ftyp");
    payload[12..16].copy_from_slice(b"heic");
    let identity = hash_bytes(&payload).unwrap();
    let metadata = NativeImageInspector
        .inspect(&payload, &identity, 0, "image/avif", &accepted(), 10_000)
        .unwrap();
    assert_eq!(metadata.image_format, "AVIF");
}
