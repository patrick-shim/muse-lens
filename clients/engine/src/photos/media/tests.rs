mod analysis;
mod download;
use super::processing::{Took, asks_again_in, check_receipt_wait_deadline};
use super::*;
use std::fs;

#[test]
fn the_server_is_asked_early_and_then_once_a_second() {
    let pauses: Vec<_> = (0..5).map(|asked| asks_again_in(asked, 5.0)).collect();
    assert_eq!(pauses, [0.125, 0.25, 0.5, 1.0, 1.0]);
    assert_eq!(asks_again_in(9, 0.025), 0.025);
}

#[test]
fn times_name_only_the_steps_a_photo_went_through() {
    let mut took = Took {
        registration: Duration::from_millis(12),
        ..Took::default()
    };
    took.person = Some(Duration::from_millis(340));
    // Without a person nothing is looked up in the archive.
    assert_eq!(
        took.line(3),
        "Slide 3: time registration_ms=12 person_ms=340."
    );
    took.archive = Some(Duration::from_millis(1050));
    assert_eq!(
        took.line(3),
        "Slide 3: time registration_ms=12 person_ms=340 archive_ms=1050."
    );
}

#[test]
fn photo_retry_after_accepts_numeric_and_http_date_but_rejects_ambiguity() {
    let received = DateTime::parse_from_rfc3339("2026-11-16T08:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let parse = |value: &'static str| {
        let mut headers = header::HeaderMap::new();
        headers.insert(header::RETRY_AFTER, header::HeaderValue::from_static(value));
        photo_retry_after(&headers, received)
    };
    let at = u64::try_from(received.timestamp_millis()).unwrap();
    assert_eq!(parse("600"), Some(at + 600_000));
    assert_eq!(parse("Mon, 16 Nov 2026 08:10:00 GMT"), Some(at + 600_000));
    assert_eq!(parse("Mon, 16 Nov 2026 07:50:00 GMT"), Some(at - 600_000));
    for invalid in [
        "-1",
        "+1",
        "1, 2",
        "Mon, 16 Nov 2026 08:10:00 PST",
        "999999999999999999999",
        "private value",
    ] {
        assert_eq!(parse(invalid), None);
    }
    let mut duplicate = header::HeaderMap::new();
    duplicate.append(header::RETRY_AFTER, header::HeaderValue::from_static("25"));
    duplicate.append(header::RETRY_AFTER, header::HeaderValue::from_static("30"));
    assert_eq!(photo_retry_after(&duplicate, received), None);
}

#[test]
fn an_archive_that_gives_no_answer_ends_the_run_until_it_is_back() {
    let deadline = Instant::now();
    assert!(check_receipt_wait_deadline(deadline, deadline + Duration::from_secs(1)).is_ok());
    for observed in [deadline, deadline + Duration::from_secs(1)] {
        let error = check_receipt_wait_deadline(observed, deadline).unwrap_err();
        assert_eq!(error.kind, Kind::StorageAway);
        assert_eq!(error.status, None);
        assert_eq!(error.code, None);
        assert!(!error.retryable() && !error.definite());
        assert_eq!(
            error.diagnostic(),
            format!(
                "Local operation receipt_verification failed. {}",
                error.message()
            )
        );
        assert!(error.diagnostic().len() < 512);
    }
}

fn assert_local_refusal(error: &Error, operation: &str, private_values: &[&str]) {
    assert!(error.diagnostic().contains(operation));
    assert!(!error.retryable());
    assert!(!error.definite());
    assert_eq!(error.status, None);
    assert_eq!(error.code, None);
    for diagnostic in [error.diagnostic(), error.to_string(), format!("{error:?}")] {
        for private in private_values {
            assert!(!diagnostic.contains(private));
        }
    }
}

#[test]
fn url_guards_do_not_allow_suffix_tricks() {
    assert!(cdn("https://a.cdninstagram.com/photo?a=secret").is_ok());
    for bad in [
        "http://cdninstagram.com/a",
        "https://cdninstagram.com.evil.test/a",
        "https://user@cdninstagram.com/a",
        "https://cdninstagram.com:81/a",
        "https://private.invalid/photo?token=fixture-secret",
    ] {
        let error = cdn(bad).unwrap_err();
        assert_eq!(error.kind, Kind::Validation);
        assert_local_refusal(&error, "photo_download", &[bad, "fixture-secret"]);
    }
}

#[test]
fn ftyp_minor_version_is_not_a_brand() {
    let mut b = Vec::from(20u32.to_be_bytes());
    b.extend_from_slice(b"ftypmif1avifmif1");
    assert_eq!(sniff(&b), Some(("image/heif", ".heif")));
}

#[test]
fn triple_identity_matches_known_bytes() {
    let i = hash_bytes(b"abc").unwrap();
    assert_eq!(
        i.sha256,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(i.byte_size, 3);
    assert_eq!(i.sha512.len(), 128);
    assert_eq!(i.blake3.len(), 64);
}
