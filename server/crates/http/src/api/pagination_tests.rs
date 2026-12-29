use super::*;
#[test]
fn pagination_requires_canonical_decimal_text() {
    for value in [
        "+1",
        "01",
        "-1",
        " 1",
        "1 ",
        "1.0",
        "18446744073709551615",
        "",
    ] {
        assert!(canonical_page_number(value).is_err());
    }
    for (value, expected) in [
        ("0", 0),
        ("1", 1),
        ("100", 100),
        ("9223372036854775807", i64::MAX),
    ] {
        assert_eq!(canonical_page_number(value).expect("canonical"), expected);
    }
}
