use super::*;
use unicode_normalization::UnicodeNormalization;

fn day(text: &str) -> NaiveDate {
    text.parse().unwrap()
}

#[test]
fn standard_name_matches_the_specified_example() {
    let name = standard_name(day("2026-02-22"), "sample.account", "AbCdEfGh123", 7, "jpg");
    assert_eq!(
        name.unwrap(),
        "2026-02-22_sample.account_AbCdEfGh123_07.jpg"
    );
}
#[test]
fn standard_name_keeps_the_post_code_case_and_lowers_the_extension() {
    for (slide, extension, expected) in [
        (1, ".JPG", "2026-01-02_a.b_c_xY-_Z_01.jpg"),
        (10, "webp", "2026-01-02_a.b_c_xY-_Z_10.webp"),
        (123, ".heic", "2026-01-02_a.b_c_xY-_Z_123.heic"),
    ] {
        let name = standard_name(day("2026-01-02"), "a.b_c", "xY-_Z", slide, extension);
        assert_eq!(name.unwrap(), expected);
    }
}
#[test]
fn standard_name_refuses_parts_that_could_change_the_path() {
    let good = ("account", "Code", 1, "jpg");
    for (account, code, slide, extension) in [
        ("", good.1, good.2, good.3),
        ("a/b", good.1, good.2, good.3),
        ("Account", good.1, good.2, good.3),
        ("..", good.1, good.2, good.3),
        (good.0, "", good.2, good.3),
        (good.0, "a.b", good.2, good.3),
        (good.0, "../x", good.2, good.3),
        (good.0, "코드", good.2, good.3),
        (good.0, good.1, 0, good.3),
        (good.0, good.1, 10_001, good.3),
        (good.0, good.1, good.2, ""),
        (good.0, good.1, good.2, "."),
        (good.0, good.1, good.2, "tar.gz"),
        (good.0, good.1, good.2, "jp/g"),
        (good.0, good.1, good.2, "toolong"),
    ] {
        assert!(standard_name(day("2026-01-02"), account, code, slide, extension).is_err());
    }
    let far = NaiveDate::from_ymd_opt(10_000, 1, 1).unwrap();
    assert!(standard_name(far, good.0, good.1, good.2, good.3).is_err());
}
#[test]
fn standard_form_is_recognized_without_a_meaning() {
    for name in [
        "2026-02-22_sample.account_AbCdEfGh123_07.jpg",
        "2026-02-22_sample.account_AbCdEfGh123_07-2.jpg",
        "2026-02-22_a_b_c-_d_123-14.webp",
    ] {
        assert!(is_standard(name), "{name}");
    }
    for name in [
        "IMG_0001.jpg",
        "2026-02-30_account_Code_01.jpg",
        "2026-02-22_account_Code_1.jpg",
        "2026-02-22_account_Code_00.jpg",
        "2026-02-22_account_Code_007.jpg",
        "2026-02-22_account_Code_01-1.jpg",
        "2026-02-22_account_Code_01-02.jpg",
        "2026-02-22_account_Code_01.JPG",
        "2026-02-22_account_Code_01",
        "2026-02-22_account_Code_01 (1).jpg",
        "2026-02-22_소나무_Code_01.jpg",
        "x2026-02-22_account_Code_01.jpg",
        "2026-02-22_account_Code_01.jpg\n",
    ] {
        assert!(!is_standard(name), "{name}");
    }
}
#[test]
fn numbers_go_before_the_extension_and_keep_the_spelling() {
    let decomposed: String = "사진-が.jpg".nfd().collect();
    for (name, number, expected) in [
        ("a.jpg", 1, "a.jpg".to_owned()),
        ("a.jpg", 2, "a-2.jpg".to_owned()),
        ("a.b.JPG", 12, "a.b-12.JPG".to_owned()),
        ("no extension", 3, "no extension-3".to_owned()),
        ("Mr. Long Sentence", 2, "Mr. Long Sentence-2".to_owned()),
        (
            &decomposed,
            2,
            format!("{}-2.jpg", decomposed.strip_suffix(".jpg").unwrap()),
        ),
    ] {
        assert_eq!(numbered(name, number), expected);
    }
}
#[test]
fn a_numbered_name_never_becomes_too_long() {
    let long = format!("{}.jpg", "界".repeat(83));
    assert_eq!(long.len(), 253);
    for number in [2, 10, u32::MAX] {
        let name = numbered(&long, number);
        assert!(name.len() <= 255);
        assert!(name.starts_with("界界") && name.ends_with(&format!("-{number}.jpg")));
    }
}
#[test]
fn collisions_ignore_case_and_unicode_form_only() {
    let composed = "뷰티/Café-が.JPG";
    let decomposed: String = composed.nfd().collect();
    assert_ne!(composed, decomposed);
    for other in [decomposed.as_str(), "뷰티/CAFÉ-が.jpg"] {
        assert_eq!(collision_key(composed), collision_key(other));
    }
    assert_eq!(collision_key("Straße"), collision_key("STRASSE"));
    for other in ["뷰티/Cafe-が.jpg", "뷰티/Café-か.jpg", "뷰티/Café-が.jpeg"] {
        assert_ne!(collision_key(composed), collision_key(other));
    }
}

#[test]
fn what_is_at_a_name_decides_in_a_fixed_order() {
    let at = |found: &str| {
        let has = |letter| found.contains(letter);
        NameUse {
            open_intent: has('i'),
            same_file: has('s'),
            other_file: has('o'),
            own_missing_place: has('m'),
            other_place: has('p'),
        }
        .holder()
    };
    for (found, expected) in [
        ("", Holder::Nobody),
        ("s", Holder::SameBytes),
        ("m", Holder::SamePhotoMissing),
        ("o", Holder::Other),
        ("p", Holder::Other),
        ("i", Holder::Other),
        // Another file took the name of the missing one, so it cannot be put back.
        ("mo", Holder::Other),
        ("mp", Holder::Other),
        ("mi", Holder::Other),
        // The file may leave with the intent.
        ("si", Holder::Other),
        ("ms", Holder::SameBytes),
        ("sp", Holder::SameBytes),
    ] {
        assert_eq!(at(found), expected, "{found}");
    }
}
