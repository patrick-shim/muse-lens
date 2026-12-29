//! Moved, new and edited files.
use super::*;

#[test]
fn a_new_file_is_registered_as_a_photo_or_as_another_place() {
    let result = plan(&scan(
        vec![place(1, "a/1.jpg")],
        vec![
            photo("a/1.jpg", 1),
            photo("b/copy.jpg", 1),
            new("b/n.jpg", 9),
        ],
    ));
    assert_eq!(
        actions(&result),
        [
            added("b/copy.jpg", 1, false),
            Action::Add {
                path: "b/n.jpg".into(),
                stamp: stamp(1009, 5_000),
                bytes: Bytes::New(identity(9)),
                conflicting: false,
            }
        ]
    );
}

#[test]
fn a_moved_file_keeps_its_place() {
    for path in ["b/1.jpg", "a/other.jpg", "a/1.JPG"] {
        let result = plan(&scan(vec![place(1, "a/1.jpg")], vec![photo(path, 1)]));
        assert_eq!(actions(&result), [moved(1, path)]);
    }
}

#[test]
fn the_same_file_name_decides_which_copy_moved() {
    let copy = |id, path| KnownPlace {
        photo: 1,
        ..place(id, path)
    };
    let result = plan(&scan(
        vec![copy(1, "a/x.jpg"), copy(2, "a/y.jpg")],
        vec![photo("b/y.jpg", 1), photo("c/x.jpg", 1)],
    ));
    let targets: Vec<_> = actions(&result)
        .into_iter()
        .map(|action| match action {
            Action::Move { place, path, .. } => (place, path),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(targets, [(2, "b/y.jpg".into()), (1, "c/x.jpg".into())]);
}

#[test]
fn an_edited_file_is_a_new_photo_that_replaces_the_old_one() {
    let edit = Action::Edit {
        place: 1,
        path: "a/1.jpg".into(),
        stamp: stamp(1009, 5_000),
        old_photo: 1,
        new: identity(9),
        conflicting: false,
    };
    let result = plan(&scan(vec![place(1, "a/1.jpg")], vec![new("a/1.jpg", 9)]));
    assert_eq!(actions(&result), std::slice::from_ref(&edit));
    // A copy elsewhere makes no difference.
    let copy = KnownPlace {
        photo: 1,
        stamp: Some(stamp(1001, 1)),
        ..place(2, "b/1.jpg")
    };
    let result = plan(&scan(
        vec![place(1, "a/1.jpg"), copy],
        vec![new("a/1.jpg", 9), photo("b/1.jpg", 1)],
    ));
    assert_eq!(actions(&result), [edit]);
}

#[test]
fn an_edited_file_registers_its_name_only_when_that_is_free() {
    let other = KnownPlace {
        state: Conflicting,
        ..place(2, "a/A.jpg")
    };
    for (first, conflicting) in [(true, true), (false, false)] {
        let mut one = scan(vec![other.clone()], vec![new("a/A.jpg", 9)]);
        if first {
            one.places.push(place(1, "a/a.jpg"));
            one.files.push(photo("a/a.jpg", 1));
        }
        let edit = Action::Edit {
            place: 2,
            path: "a/A.jpg".into(),
            stamp: stamp(1009, 5_000),
            old_photo: 2,
            new: identity(9),
            conflicting,
        };
        assert_eq!(actions(&plan(&one)), [edit]);
    }
}

#[test]
fn an_original_put_aside_before_editing_is_a_move_and_a_new_photo() {
    let result = plan(&scan(
        vec![place(1, "a/1.jpg")],
        vec![new("a/1.jpg", 9), photo("a/original.jpg", 1)],
    ));
    let add = Action::Add {
        path: "a/1.jpg".into(),
        stamp: stamp(1009, 5_000),
        bytes: Bytes::New(identity(9)),
        conflicting: false,
    };
    assert_eq!(actions(&result), [add, moved(1, "a/original.jpg")]);
    assert_eq!(result.groups.len(), 1);
}

#[test]
fn exchanged_names_are_moves_in_one_group() {
    let result = plan(&scan(
        vec![place(1, "a.jpg"), place(2, "b.jpg"), place(3, "c.jpg")],
        vec![photo("a.jpg", 2), photo("b.jpg", 3), photo("c.jpg", 1)],
    ));
    assert_eq!(
        actions(&result),
        [moved(2, "a.jpg"), moved(3, "b.jpg"), moved(1, "c.jpg")]
    );
    assert_eq!(result.groups.len(), 1);
}

#[test]
fn a_photo_that_comes_back_gets_its_place_again() {
    let gone = |id, path| KnownPlace {
        state: Gone,
        ..place(id, path)
    };
    for path in ["a/1.jpg", "b/other.jpg"] {
        let result = plan(&scan(vec![gone(1, "a/1.jpg")], vec![photo(path, 1)]));
        assert_eq!(actions(&result), [moved(1, path)]);
    }
    assert_eq!(
        plan(&scan(vec![gone(1, "a/1.jpg")], vec![])),
        Plan::default()
    );
}

#[test]
fn the_trash_is_followed_too() {
    let trashed = |absent: bool| KnownPlace {
        state: Trashed,
        absent_since: absent.then_some(DateTime::UNIX_EPOCH),
        ..place(1, ".muselens-trash/1")
    };
    let mut one = scan(vec![trashed(false)], vec![]);
    one.trash = Some(HashSet::from([1]));
    assert_eq!(actions(&plan(&one)), []);
    // A copy from the backup is another place. The one in the trash stays.
    one.files = vec![photo("a/1.jpg", 1)];
    assert_eq!(actions(&plan(&one)), [added("a/1.jpg", 1, false)]);
    // Taken out by hand.
    one.trash = Some(HashSet::new());
    assert_eq!(actions(&plan(&one)), [moved(1, "a/1.jpg")]);
    // Emptied by hand. The photo was removed before, so there is no question.
    one.files.clear();
    assert_eq!(actions(&plan(&one)), [first_absence(1)]);
    one.places = vec![trashed(true)];
    assert_eq!(actions(&plan(&one)), [Action::Gone { place: 1 }]);
    assert_eq!(plan(&one).question, None);
    one.trash = None;
    assert_eq!(actions(&plan(&one)), []);
}

#[test]
fn an_edited_copy_that_was_registered_first_is_linked_at_the_old_path() {
    let at = |second| DateTime::from_timestamp(second, 0);
    let facts = |by_owner, has_post, is_edit, added_at| PhotoFacts {
        by_owner,
        has_post,
        is_edit,
        added_at,
    };
    let original = facts(false, true, false, at(10));
    let copy = facts(true, false, false, at(20));
    let ends = Action::EditedCopy {
        place: 1,
        old_photo: 1,
        photo: 2,
    };
    // The copy was copied to the path, or moved there.
    for copied in [true, false] {
        let mut files = vec![photo("a/1.jpg", 2)];
        files.extend(copied.then(|| photo("b/new.jpg", 2)));
        let places = vec![place(1, "a/1.jpg"), place(2, "b/new.jpg")];
        let mut one = large(places, files);
        one.photos = [(1, original), (2, copy)].into();
        let result = plan(&one);
        let arrives = if copied {
            added("a/1.jpg", 2, false)
        } else {
            moved(2, "a/1.jpg")
        };
        assert_eq!(result.groups.len(), 1);
        assert_eq!(actions(&result).len(), 2);
        assert!(actions(&result).contains(&ends) && actions(&result).contains(&arrives));

        let deleted = [first_absence(1)];
        for (why, original, copy) in [
            ("collected", original, facts(false, false, false, at(20))),
            ("has a post", original, facts(true, true, false, at(20))),
            ("is an edit", original, facts(true, false, true, at(20))),
            ("same time", original, facts(true, false, false, at(10))),
            ("earlier", original, facts(true, false, false, at(9))),
            ("no time", original, facts(true, false, false, None)),
            (
                "two empty times",
                facts(false, true, false, None),
                facts(true, false, false, None),
            ),
        ] {
            one.photos = [(1, original), (2, copy)].into();
            assert_eq!(actions(&plan(&one)), deleted, "{why}");
        }
        // An empty time is earlier than any other.
        one.photos = [(1, facts(false, true, false, None)), (2, copy)].into();
        assert_eq!(actions(&plan(&one)).len(), 2);
        one.photos.clear();
        assert_eq!(actions(&plan(&one)), deleted);
        // The original was put aside, so it moved.
        one.photos = [(1, original), (2, copy)].into();
        one.files.push(photo("c/1.jpg", 1));
        assert!(actions(&plan(&one)).contains(&moved(1, "c/1.jpg")));
        assert!(!actions(&plan(&one)).contains(&ends));
    }
}

#[test]
fn a_photo_is_the_edited_copy_of_one_other_and_that_is_checked_again() {
    let facts = |second| PhotoFacts {
        by_owner: true,
        has_post: false,
        is_edit: false,
        added_at: DateTime::from_timestamp(second, 0),
    };
    let mut one = large(
        vec![place(1, "a/1.jpg"), place(3, "a/3.jpg"), place(2, "b.jpg")],
        ["a/1.jpg", "a/3.jpg", "b.jpg"]
            .map(|path| photo(path, 2))
            .into(),
    );
    one.photos = [(1, facts(1)), (3, facts(1)), (2, facts(5))].into();
    let result = plan(&one);
    let steps: Vec<_> = result.groups.iter().flatten().collect();
    let links: Vec<_> = steps
        .iter()
        .filter(|step| matches!(step.action, Action::EditedCopy { .. }))
        .collect();
    assert_eq!(links.len(), 1);
    let now = Moment {
        versions: [(1, 1)].into(),
        files: [("a/1.jpg", stamp(1002, 2))].into(),
        places: [("a/1.jpg", 1)].into(),
        facts: one.photos.clone(),
        ..Moment::default()
    };
    assert!(links[0].still_true(&now));
    // Meanwhile a post was linked to the copy.
    let mut later = now;
    later.facts.get_mut(&2).unwrap().has_post = true;
    assert!(!links[0].still_true(&later));
}

#[test]
fn the_old_place_stays_while_its_edited_copy_waits_for_the_name() {
    let original = KnownPlace {
        state: Conflicting,
        ..place(1, "a/A.jpg")
    };
    let mut one = large(
        vec![original, place(3, "a/a.jpg"), place(2, "b.jpg")],
        vec![photo("a/A.jpg", 2), photo("b.jpg", 2)],
    );
    let facts = |second| PhotoFacts {
        by_owner: true,
        has_post: false,
        is_edit: false,
        added_at: DateTime::from_timestamp(second, 0),
    };
    one.photos = [(1, facts(1)), (2, facts(5))].into();
    assert_eq!(actions(&plan(&one)), [first_absence(3)]);
    one.places[1].absent_since = Some(DateTime::UNIX_EPOCH);
    assert_eq!(actions(&plan(&one)).len(), 3);
}

#[test]
fn a_file_that_waits_for_a_name_is_on_the_list_and_in_the_equation() {
    for (places, files, path) in [
        (
            vec![place(1, "a/1.jpg"), place(2, "b/2.jpg")],
            vec![photo("a/1.jpg", 2), photo("b/2.jpg", 2)],
            "a/1.jpg",
        ),
        (
            vec![place(1, "a/A.jpg")],
            vec![new("a/a.jpg", 9)],
            "a/a.jpg",
        ),
    ] {
        let mut one = large(places, files);
        let balance = |one: &Scan, plan: &Plan| {
            Balance::new(one.files.len(), &one.places, plan.count).agrees()
        };
        let result = plan(&one);
        assert_eq!(actions(&result), [first_absence(1)]);
        assert_eq!(result.notices, [notice(path, Problem::NameInUse, None)]);
        assert_eq!((result.count.missing, result.count.listed), (1, 1));
        assert_eq!(balance(&one, &result), Some(true));
        one.unread_folders = vec!["x".into()];
        let result = plan(&one);
        assert_eq!(actions(&result), []);
        assert!(
            result
                .notices
                .contains(&notice(path, Problem::NameInUse, None))
        );
        assert_eq!(balance(&one, &result), None);
    }
}

#[test]
fn an_edited_copy_stays_an_edit_when_the_other_copy_moved() {
    for target in ["c/z.jpg", "c/x.jpg"] {
        let copy = KnownPlace {
            photo: 1,
            ..place(2, "b/y.jpg")
        };
        let result = plan(&scan(
            vec![place(1, "a/x.jpg"), copy],
            vec![new("a/x.jpg", 9), photo(target, 1)],
        ));
        let found = actions(&result);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(
            matches!(found[0], Action::Edit { place: 1, .. }),
            "{found:?}"
        );
        assert!(
            matches!(found[1], Action::Move { place: 2, .. }),
            "{found:?}"
        );
    }
}
