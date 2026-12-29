//! What is looked at and what is read.
use super::*;

#[test]
fn times_are_compared_by_the_second() {
    let a = Stamp {
        size: 1,
        modified_ns: 1_999_999_999,
    };
    assert!(a.same_as(stamp(1, 1)));
    assert!(!a.same_as(stamp(1, 2)) && !a.same_as(stamp(2, 1)));
}

#[test]
fn system_and_working_entries_are_skipped_at_any_depth() {
    for path in [
        "@eaDir/a.jpg",
        "사람/@eaDir/a.jpg/THUMB.jpg",
        "#recycle/사람/a.jpg",
        "#snapshot/a.jpg",
        "사람/._a.jpg",
        ".hidden/a.jpg",
        "사람/.a.jpg",
        ".instagram-tmp/a.jpg",
        ".instagram-archive-id",
        ".muselens-trash/12",
        ".muselens-work/a.jpg",
        "@EADIR/a.jpg",
    ] {
        assert!(is_skipped(path), "{path}");
    }
    for path in ["사람/a.jpg", "eaDir/a.jpg", "a.b/#1.jpg", "@home/a.jpg"] {
        assert!(!is_skipped(path), "{path}");
    }
}

#[test]
fn a_quick_run_reads_what_changed_and_a_full_check_reads_all() {
    let known = place(1, "a.jpg");
    let same = stamp(1001, 1);
    let without = KnownPlace {
        stamp: None,
        ..known.clone()
    };
    let gone = KnownPlace {
        state: Gone,
        ..known.clone()
    };
    for (place, stamp, expected) in [
        (Some(&known), same, false),
        (Some(&known), stamp(1001, 2), true),
        (Some(&known), stamp(1002, 1), true),
        (Some(&without), same, true),
        (Some(&gone), same, true),
        (None, same, true),
    ] {
        assert_eq!(must_read(place, stamp, false), expected);
        assert!(must_read(place, stamp, true));
    }
}
