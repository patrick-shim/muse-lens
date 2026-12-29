//! Groups, and what is checked again before a step is applied.
use super::*;

#[test]
fn groups_are_small_and_keep_related_steps_together() {
    let files = (0..1_100).map(|n| new(&format!("a/{n}.jpg"), n)).collect();
    let result = plan(&scan(vec![], files));
    let sizes: Vec<_> = result.groups.iter().map(Vec::len).collect();
    assert_eq!(sizes, [500, 500, 100]);

    // Exchanged names would fall on both sides of the limit.
    let mut files: Vec<_> = (0..499).map(|n| new(&format!("a/{n}.jpg"), n)).collect();
    files.extend([photo("b.jpg", 2_002), photo("z.jpg", 2_001)]);
    let places = vec![place(2_001, "b.jpg"), place(2_002, "z.jpg")];
    let result = plan(&scan(places, files));
    let sizes: Vec<_> = result.groups.iter().map(Vec::len).collect();
    assert_eq!(sizes, [499, 2]);
}

#[test]
fn a_step_is_left_out_when_anything_changed_before_applying() {
    let result = plan(&scan(
        vec![place(1, "a.jpg"), place(2, "b.jpg")],
        vec![photo("a.jpg", 2), photo("b.jpg", 1)],
    ));
    let step = &result.groups[0][0];
    assert_eq!(step.action, moved(2, "a.jpg"));
    let now = Moment {
        versions: [(1, 1), (2, 1)].into(),
        files: [("a.jpg", stamp(1002, 2)), ("b.jpg", stamp(1001, 1))].into(),
        places: [("a.jpg", 1), ("b.jpg", 2)].into(),
        ..Moment::default()
    };
    assert!(step.still_true(&now));
    let changes: [fn(&mut Moment); 7] = [
        |now| _ = now.versions.insert(2, 2),
        |now| _ = now.versions.remove(&2),
        |now| _ = now.files.remove("a.jpg"),
        |now| _ = now.files.insert("b.jpg", stamp(1001, 2)),
        |now| _ = now.places.remove("a.jpg"),
        |now| _ = now.places.insert("a.jpg", 3),
        |now| now.intent = "b.jpg",
    ];
    for change in changes {
        let mut later = now.clone();
        change(&mut later);
        assert!(!step.still_true(&later), "{later:?}");
    }

    let result = plan(&large(vec![absent(1, "a.jpg")], vec![]));
    let gone = &result.groups[0][0];
    let mut now = Moment {
        versions: [(1, 1)].into(),
        places: [("a.jpg", 1)].into(),
        ..Moment::default()
    };
    assert!(gone.still_true(&now));
    now.files.insert("a.jpg", stamp(1001, 1));
    assert!(!gone.still_true(&now));
}

#[test]
fn a_file_that_a_download_registered_meanwhile_is_not_added_twice() {
    let result = plan(&scan(vec![], vec![new("a/n.jpg", 9)]));
    let add = &result.groups[0][0];
    let now = Moment {
        files: [("a/n.jpg", stamp(1009, 5_000))].into(),
        ..Moment::default()
    };
    assert!(add.still_true(&now));
    let registered = Moment {
        places: [("a/n.jpg", 7)].into(),
        ..now.clone()
    };
    assert!(!add.still_true(&registered));
    let same_photo_elsewhere = Moment {
        known: Some(identity(9)),
        ..now
    };
    assert!(!add.still_true(&same_photo_elsewhere));
}

#[test]
fn two_places_at_one_path_are_told_apart() {
    // A worker found other bytes at the path of 1, registered them as 2 and could not
    // end the old place. The first name of a path is always the present place.
    let newer = KnownPlace {
        state: Conflicting,
        ..place(2, "a.jpg")
    };
    for places in [
        vec![place(1, "a.jpg"), newer.clone()],
        vec![newer.clone(), place(1, "a.jpg")],
    ] {
        let result = plan(&large(places, vec![photo("a.jpg", 2)]));
        assert_eq!(actions(&result), [first_absence(1)]);
        assert_eq!(result.groups[0][0].looks[0].place, Some(1));
    }
    // Once the old one is surely gone, the newer one gets the name in the same group.
    let result = plan(&large(
        vec![newer, absent(1, "a.jpg")],
        vec![photo("a.jpg", 2)],
    ));
    let confirmed = Action::Confirm {
        place: 2,
        stamp: stamp(1002, 2),
        collision_ended: true,
    };
    assert_eq!(result.groups.len(), 1);
    assert_eq!(result.groups[0].len(), 2);
    assert!(actions(&result).contains(&confirmed));
    assert!(actions(&result).contains(&Action::Gone { place: 1 }));
}
