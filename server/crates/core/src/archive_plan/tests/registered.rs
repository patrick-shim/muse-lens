//! Registered photos, damaged files and names that collide.
use super::*;

#[test]
fn an_equal_library_needs_nothing() {
    let same = scan(
        vec![place(1, "a/1.jpg"), place(2, "a/2.jpg")],
        vec![
            photo("a/1.jpg", 1),
            FoundFile {
                content: Content::Unread,
                ..photo("a/2.jpg", 2)
            },
        ],
    );
    assert_eq!(plan(&same), Plan::default());
}

#[test]
fn a_file_that_is_seen_again_clears_the_absence() {
    let result = plan(&scan(vec![absent(1, "a/1.jpg")], vec![photo("a/1.jpg", 1)]));
    let confirm = Action::Confirm {
        place: 1,
        stamp: stamp(1001, 1),
        collision_ended: false,
    };
    assert_eq!(actions(&result), [confirm]);
}

#[test]
fn a_touched_file_only_gets_a_new_stamp() {
    let touched = FoundFile {
        stamp: stamp(1001, 99),
        ..photo("a/1.jpg", 1)
    };
    let result = plan(&scan(vec![place(1, "a/1.jpg")], vec![touched]));
    let confirm = Action::Confirm {
        place: 1,
        stamp: stamp(1001, 99),
        collision_ended: false,
    };
    assert_eq!(actions(&result), [confirm]);
}

#[test]
fn an_unreadable_folder_is_unknown_and_not_empty() {
    let mut one = large(
        vec![
            absent(1, "a/1.jpg"),
            absent(2, "a/b/2.jpg"),
            place(3, "c/3.jpg"),
        ],
        vec![photo("d/3.jpg", 3), new("d/n.jpg", 9)],
    );
    one.unread_folders = vec!["a".into()];
    let result = plan(&one);
    // Other changes continue.
    assert_eq!(actions(&result).len(), 2);
    assert_eq!(actions(&result)[0], moved(3, "d/3.jpg"));
    assert_eq!(
        result.notices,
        [notice("a", Problem::FolderNotReadable, None)]
    );
    // A photo missing elsewhere may have been moved into that folder.
    one.places.push(absent(4, "c/4.jpg"));
    assert_eq!(actions(&plan(&one)).len(), 2);
    // A folder with a longer name is another folder.
    one.places.push(place(5, "ab/5.jpg"));
    one.files.push(photo("d/5.jpg", 5));
    assert_eq!(actions(&plan(&one)).len(), 3);
}

#[test]
fn same_size_and_time_with_unknown_bytes_is_damage_and_never_an_edit() {
    let damaged = FoundFile {
        stamp: stamp(1001, 1),
        ..new("a/1.jpg", 9)
    };
    let one = scan(vec![place(1, "a/1.jpg")], vec![damaged]);
    let result = plan(&one);
    assert_eq!(actions(&result), []);
    assert_eq!(
        result.notices,
        [notice("a/1.jpg", Problem::PossiblyDamaged, Some(1))]
    );
    assert_eq!(
        Balance::new(1, &one.places, result.count).agrees(),
        Some(true)
    );
}

#[test]
fn a_file_replaced_by_a_known_photo_waits_until_the_old_one_is_surely_gone() {
    let files = vec![photo("a/1.jpg", 2), photo("a/2.jpg", 2)];
    let first = plan(&large(
        vec![place(1, "a/1.jpg"), place(2, "a/2.jpg")],
        files.clone(),
    ));
    assert_eq!(actions(&first), [first_absence(1)]);
    assert_eq!(first.later, 1);
    let second = plan(&large(
        vec![absent(1, "a/1.jpg"), place(2, "a/2.jpg")],
        files,
    ));
    assert_eq!(second.later, 0);
    assert_eq!(second.groups.len(), 1);
    assert_eq!(actions(&second).len(), 2);
    assert!(actions(&second).contains(&added("a/1.jpg", 2, false)));
    assert!(actions(&second).contains(&Action::Gone { place: 1 }));
}

#[test]
fn a_missing_photo_may_be_the_file_that_is_not_ready_yet() {
    let growing = |size| FoundFile {
        stamp: stamp(size, 5_000),
        ..file("b/1.jpg", Content::NotReady)
    };
    for (size, expected) in [(1001, vec![]), (500, vec![Action::Gone { place: 1 }])] {
        let result = plan(&large(vec![absent(1, "a/1.jpg")], vec![growing(size)]));
        assert_eq!(actions(&result), expected);
        assert_eq!(result.later, 1);
    }
}

#[test]
fn a_file_that_is_being_written_leaves_its_place_alone() {
    let result = plan(&scan(
        vec![place(1, "a/1.jpg")],
        vec![file("a/1.jpg", Content::NotReady), photo("b/1.jpg", 1)],
    ));
    assert_eq!(actions(&result), []);
    assert_eq!(result.later, 2);
}

#[test]
fn one_unusable_file_is_listed_and_stops_nothing() {
    let one = scan(
        vec![place(1, "a/1.jpg")],
        vec![
            file("a/1.jpg", Content::Unusable),
            file("a/broken.jpg", Content::Unusable),
            new("a/n.jpg", 9),
        ],
    );
    let result = plan(&one);
    assert_eq!(actions(&result).len(), 1);
    assert_eq!(
        result.notices,
        [
            notice("a/1.jpg", Problem::Unusable, Some(1)),
            notice("a/broken.jpg", Problem::Unusable, None),
        ]
    );
}

#[test]
fn colliding_names_register_the_first_and_record_the_other() {
    let composed = "사람/Café.jpg";
    let decomposed: String = composed.nfd().collect();
    for (first, second) in [
        ("a/A.jpg", "a/a.JPG"),
        (decomposed.as_str(), composed),
        // Folders collide too, whatever is in them.
        ("Kim/1.jpg", "kim/2.jpg"),
    ] {
        let mut order = [first, second];
        order.sort();
        let result = plan(&scan(vec![], vec![new(first, 1), new(second, 2)]));
        let marks: Vec<_> = actions(&result)
            .into_iter()
            .map(|action| match action {
                Action::Add {
                    path, conflicting, ..
                } => (path, conflicting),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(marks, [(order[0].into(), false), (order[1].into(), true)]);
        assert_eq!(
            result.notices,
            [notice(order[1], Problem::NameCollision, None)]
        );
    }
    // The registered one stays the first, whatever its spelling.
    let result = plan(&scan(
        vec![place(1, "a/z.jpg")],
        vec![photo("a/z.jpg", 1), photo("A/b.jpg", 1)],
    ));
    assert_eq!(actions(&result), [added("A/b.jpg", 1, true)]);
}

#[test]
fn a_collision_ends_when_one_name_is_gone() {
    let other = KnownPlace {
        state: Conflicting,
        ..place(2, "a/A.jpg")
    };
    let both = scan(
        vec![place(1, "a/a.jpg"), other.clone()],
        vec![photo("a/a.jpg", 1), photo("a/A.jpg", 2)],
    );
    let result = plan(&both);
    assert_eq!(actions(&result), []);
    assert_eq!(
        result.notices,
        [notice("a/A.jpg", Problem::NameCollision, Some(2))]
    );
    assert_eq!(
        Balance::new(2, &both.places, result.count).agrees(),
        Some(true)
    );
    let one = large(vec![absent(1, "a/a.jpg"), other], vec![photo("a/A.jpg", 2)]);
    let result = plan(&one);
    assert_eq!(result.groups.len(), 1);
    assert!(actions(&result).contains(&Action::Confirm {
        place: 2,
        stamp: stamp(1002, 2),
        collision_ended: true,
    }));
}

#[test]
fn a_photo_moved_onto_a_colliding_name_is_not_called_deleted() {
    let result = plan(&scan(
        vec![absent(1, "a/1.jpg"), place(2, "b/x.jpg")],
        vec![photo("b/x.jpg", 2), photo("b/X.jpg", 1)],
    ));
    assert_eq!(
        actions(&result),
        [Action::Move {
            place: 1,
            path: "b/X.jpg".into(),
            stamp: stamp(1001, 1),
            conflicting: true,
        }]
    );
}

#[test]
fn paths_of_open_intents_are_left_alone() {
    let mut one = large(
        vec![absent(1, "a/1.jpg"), absent(2, "a/2.jpg")],
        vec![photo("a/standard.jpg", 1)],
    );
    one.open_intents = vec!["a/1.jpg".into(), "A/STANDARD.jpg".into()];
    let result = plan(&one);
    assert_eq!(actions(&result), [Action::Gone { place: 2 }]);
    assert_eq!(result.later, 1);
}

#[test]
fn a_missing_photo_may_be_any_file_that_cannot_be_judged() {
    let unsure = |path: &str, content| FoundFile {
        stamp: stamp(1001, 5_000),
        ..file(path, content)
    };
    for content in [Content::NotReady, Content::Unusable] {
        for places in [
            vec![absent(1, "a/1.jpg")],
            vec![absent(1, "a/1.jpg"), place(2, "b.jpg")],
        ] {
            let result = plan(&large(places, vec![unsure("b.jpg", content.clone())]));
            assert_eq!(actions(&result), [], "{content:?}");
        }
    }
    // The writer works at the path that the photo was moved to.
    let mut one = large(vec![absent(1, "a/1.jpg")], vec![photo("b.jpg", 1)]);
    one.open_intents = vec!["b.jpg".into()];
    assert_eq!(actions(&plan(&one)), []);
    // A file of another size is not the missing photo.
    let other = file("b.jpg", Content::Unusable);
    let result = plan(&large(vec![absent(1, "a/1.jpg")], vec![other]));
    assert_eq!(actions(&result), [Action::Gone { place: 1 }]);
    // A place without a recorded time is still known by the size of its photo.
    let legacy = KnownPlace {
        stamp: None,
        ..absent(1, "a/1.jpg")
    };
    for (size, expected) in [(1001, vec![]), (500, vec![Action::Gone { place: 1 }])] {
        let mut broken = file("b.jpg", Content::Unusable);
        broken.stamp.size = size;
        let result = plan(&large(vec![legacy.clone()], vec![broken]));
        assert_eq!(actions(&result), expected);
    }
}

#[test]
fn two_rows_at_one_path_do_not_stop_the_scanner() {
    let twin = KnownPlace {
        photo: 1,
        state: Conflicting,
        ..place(2, "a.jpg")
    };
    let one = scan(vec![place(1, "a.jpg"), twin], vec![photo("a.jpg", 1)]);
    let count = plan(&one).count;
    assert_eq!(count.waiting, 0);
    assert_eq!(Balance::new(1, &one.places, count).agrees(), Some(false));
}

#[test]
fn a_damaged_copy_does_not_hold_back_the_other_one() {
    let copy = KnownPlace {
        photo: 1,
        photo_size: 1001,
        ..place(2, "b.jpg")
    };
    let damaged = FoundFile {
        stamp: stamp(1001, 5_000),
        ..file("b.jpg", Content::Unusable)
    };
    let result = plan(&large(vec![absent(1, "a.jpg"), copy], vec![damaged]));
    assert_eq!(actions(&result), [Action::Gone { place: 1 }]);
}

#[test]
fn a_new_name_beside_an_unusable_one_is_recorded_as_colliding() {
    let one = scan(
        vec![place(1, "a/A.jpg")],
        vec![file("a/A.jpg", Content::Unusable), photo("a/a.jpg", 2)],
    );
    let result = plan(&one);
    assert_eq!(actions(&result), [added("a/a.jpg", 2, true)]);
    assert_eq!(
        result.notices,
        [
            notice("a/A.jpg", Problem::Unusable, Some(1)),
            notice("a/a.jpg", Problem::NameCollision, None),
        ]
    );
}

#[test]
fn a_name_beside_an_unread_folder_is_recorded_as_colliding() {
    let mut one = scan(vec![place(1, "Kim/1.jpg")], vec![photo("kim/1.jpg", 2)]);
    one.unread_folders = vec!["Kim".into()];
    assert_eq!(actions(&plan(&one)), [added("kim/1.jpg", 2, true)]);
}

#[test]
fn two_registered_names_that_collide_are_shown() {
    let one = scan(
        vec![place(1, "Kim/1.jpg"), place(2, "kim/2.jpg")],
        vec![photo("Kim/1.jpg", 1), photo("kim/2.jpg", 2)],
    );
    let result = plan(&one);
    assert_eq!(actions(&result), []);
    assert_eq!(
        result.notices,
        [notice("kim/2.jpg", Problem::NameCollision, Some(2))]
    );
    assert_eq!(
        Balance::new(2, &one.places, result.count).agrees(),
        Some(true)
    );
}

#[test]
fn anything_at_the_path_ends_an_absence() {
    let damaged = FoundFile {
        stamp: stamp(1001, 1),
        ..new("a/1.jpg", 9)
    };
    for found in [
        file("a/1.jpg", Content::Unusable),
        file("a/1.jpg", Content::NotReady),
        damaged,
    ] {
        let result = plan(&scan(vec![absent(1, "a/1.jpg")], vec![found]));
        assert_eq!(actions(&result), [Action::SeenAgain { place: 1 }]);
    }
    let mut one = scan(
        vec![KnownPlace {
            state: Trashed,
            ..absent(1, ".muselens-trash/1")
        }],
        vec![],
    );
    one.trash = Some(HashSet::from([1]));
    let result = plan(&one);
    assert_eq!(actions(&result), [Action::SeenAgain { place: 1 }]);
    assert_eq!(result.groups[0][0].looks, []);
}
