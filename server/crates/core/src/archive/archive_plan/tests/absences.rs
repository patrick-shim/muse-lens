//! Missing photos, missing folders, and the question to the owner.
use super::*;

#[test]
fn deleted_needs_two_complete_listings() {
    let first = plan(&large(
        vec![place(1, "a/1.jpg"), place(2, "a/2.jpg")],
        vec![photo("a/2.jpg", 2)],
    ));
    assert_eq!(actions(&first), [first_absence(1)]);
    let second = plan(&large(
        vec![absent(1, "a/1.jpg"), place(2, "a/2.jpg")],
        vec![photo("a/2.jpg", 2)],
    ));
    assert_eq!(actions(&second), [Action::Gone { place: 1 }]);
    assert_eq!(second.question, None);
}

#[test]
fn a_missing_sentinel_changes_nothing() {
    let mut one = large(vec![absent(1, "a/1.jpg")], vec![new("b/n.jpg", 9)]);
    one.sentinel_found = false;
    let result = plan(&one);
    assert_eq!(result.groups, Vec::<Vec<Step>>::new());
    assert_eq!(result.question.unwrap().reasons, [Reason::SentinelMissing]);
}

/// `missing` of `of` photos are absent for the second time.
fn losing(missing: i64, of: i64) -> Scan {
    let path = |id| format!("many/{id}.jpg");
    scan(
        (0..of)
            .map(|id| {
                if id < missing {
                    absent(id, &path(id))
                } else {
                    place(id, &path(id))
                }
            })
            .collect(),
        (missing..of).map(|id| photo(&path(id), id)).collect(),
    )
}

#[test]
fn more_than_one_hundred_or_one_percent_is_a_question() {
    for (missing, of, asks) in [
        (100, 20_000, false),
        (101, 20_000, true),
        (10, 1_000, false),
        (11, 1_000, true),
        (1, 100, false),
        (1, 99, true),
    ] {
        let mut one = losing(missing, of);
        one.files.push(new("other/n.jpg", 99_999));
        let result = plan(&one);
        assert_eq!(result.question.is_some(), asks, "{missing} of {of}");
        // The new file is registered either way.
        let gone = if asks { 0 } else { missing as usize };
        assert_eq!(actions(&result).len(), gone + 1);
        if let Some(question) = result.question {
            assert_eq!(question.places, (0..missing).collect::<Vec<_>>());
            let (missing, of) = (missing as usize, of as usize);
            assert_eq!(question.reasons, [Reason::ManyPhotos { missing, of }]);
        }
    }
}

#[test]
fn yes_applies_only_the_listed_photos() {
    let mut one = losing(150, 20_000);
    one.approved = (0..149).collect();
    let result = plan(&one);
    assert_eq!(result.question, None);
    assert_eq!(actions(&result).len(), 150);
    let mut one = losing(300, 20_000);
    one.approved = (0..150).collect();
    let result = plan(&one);
    assert_eq!(actions(&result).len(), 150);
    assert_eq!(
        result.question.unwrap().places,
        (150..300).collect::<Vec<_>>()
    );
    // Approved, but the file is back.
    let mut one = losing(0, 10);
    one.approved = (0..10).collect();
    assert_eq!(actions(&plan(&one)), []);
}

#[test]
fn moves_and_copies_are_not_disappearances() {
    let mut one = losing(150, 200);
    for id in 0..150 {
        let path = format!("new/{id}.jpg");
        one.files.push(photo(&path, id));
    }
    let result = plan(&one);
    assert_eq!(result.question, None);
    assert_eq!(actions(&result).len(), 150);
    // 150 copies are deleted and every photo is still at another place.
    let mut one = losing(150, 200);
    for id in 0..150 {
        let path = format!("copies/{id}.jpg");
        one.places.push(KnownPlace {
            id: 1_000 + id,
            photo: id,
            stamp: Some(photo("", id).stamp),
            ..place(id, &path)
        });
        one.files.push(photo(&path, id));
    }
    assert_eq!(plan(&one).question, None);
}

#[test]
fn a_whole_profile_folder_is_a_question() {
    let mut one = large(
        vec![absent(1, "소나무/1.jpg"), absent(2, "소나무/하위/2.jpg")],
        vec![],
    );
    one.profile_folders = vec!["소나무".into(), "비어 있음".into()];
    let result = plan(&one);
    assert_eq!(actions(&result), []);
    let question = result.question.unwrap();
    assert_eq!(question.reasons, [Reason::ProfileFolder("소나무".into())]);
    assert_eq!(question.places, [1, 2]);
    one.approved = HashSet::from([1, 2]);
    assert_eq!(actions(&plan(&one)).len(), 2);
    // One photo is left, so the folder did not disappear.
    one.approved.clear();
    one.places.push(place(3, "소나무/3.jpg"));
    one.files.push(photo("소나무/3.jpg", 3));
    assert_eq!(plan(&one).question, None);
}

#[test]
fn a_renamed_profile_folder_is_a_move_and_an_offer() {
    let mut one = scan(
        vec![
            place(1, "old/1.jpg"),
            place(2, "old/x/2.jpg"),
            place(3, "other/3.jpg"),
        ],
        vec![
            photo("new/1.jpg", 1),
            photo("new/x/2.jpg", 2),
            photo("new/3.jpg", 3),
        ],
    );
    one.profile_folders = vec!["old".into(), "other".into()];
    let result = plan(&one);
    assert_eq!(result.question, None);
    assert_eq!(actions(&result).len(), 3);
    let offers = [("old", "new"), ("other", "new")].map(|(a, b)| (a.into(), b.into()));
    assert_eq!(result.renamed_folders, offers);
    // Not renamed while something is left in it, or when photos went to two folders.
    one.files.push(new("old/n.jpg", 9));
    one.files.retain(|file| file.path != "new/3.jpg");
    one.files.push(photo("elsewhere/renamed.jpg", 3));
    assert_eq!(plan(&one).renamed_folders, []);
}

#[test]
fn a_deletion_seen_in_two_listings_is_one_question() {
    // Half of a profile folder was missing in the last listing and all of it is now.
    let mut places: Vec<_> = (1..=5)
        .map(|id| absent(id, &format!("P/{id}.jpg")))
        .collect();
    places.extend((6..=10).map(|id| place(id, &format!("P/{id}.jpg"))));
    let mut one = large(places, vec![]);
    one.profile_folders = vec!["P".into()];
    let first: Vec<_> = (6..=10).map(first_absence).collect();
    let result = plan(&one);
    assert_eq!(
        result.question.clone().unwrap().places,
        (1..=10).collect::<Vec<_>>()
    );
    let mut sorted = actions(&result);
    sorted.sort_by_key(|action| match action {
        Action::FirstAbsence { place, .. } => *place,
        other => panic!("{other:?}"),
    });
    assert_eq!(sorted, first);

    // 100 were missing before and 900 are missing for the first time.
    let mut one = losing(1_000, 21_000);
    for row in &mut one.places[100..1_000] {
        row.absent_since = None;
    }
    let result = plan(&one);
    assert_eq!(
        result.question.unwrap().reasons,
        [Reason::ManyPhotos {
            missing: 1_000,
            of: 21_000
        }]
    );
    let gone = |action: &Action| matches!(action, Action::Gone { .. });
    assert!(
        !result
            .groups
            .iter()
            .flatten()
            .any(|step| gone(&step.action))
    );
    // Nothing is asked before a second listing confirms the first ones.
    for row in &mut one.places {
        row.absent_since = None;
    }
    assert_eq!(plan(&one).question, None);
}

#[test]
fn a_folder_disappeared_also_when_some_of_it_moved_or_is_not_judged() {
    let not_ready = FoundFile {
        content: Content::NotReady,
        ..photo("Q/x.jpg", 3)
    };
    let mut one = large(
        vec![
            absent(1, "P/1.jpg"),
            absent(2, "P/2.jpg"),
            absent(3, "P/3.jpg"),
        ],
        vec![photo("Q/2.jpg", 2), not_ready],
    );
    one.profile_folders = vec!["P".into()];
    let result = plan(&one);
    assert_eq!(actions(&result), [moved(2, "Q/2.jpg")]);
    let question = result.question.unwrap();
    assert_eq!(question.reasons, [Reason::ProfileFolder("P".into())]);
    assert_eq!(question.places, [1]);
}

/// Runs `one` and applies the removals and additions, as the next run finds them.
fn next_run(one: &mut Scan, at: i64) -> Plan {
    let result = plan(one);
    for action in actions(&result) {
        match action {
            Action::FirstAbsence { place, since } => {
                let row = one.places.iter_mut().find(|row| row.id == place).unwrap();
                row.absent_since = Some(since);
            }
            Action::Gone { place } => one.places.retain(|row| row.id != place),
            Action::Add { path, stamp, .. } => {
                let id = 50_000 + one.places.len() as i64;
                let file = one.files.iter_mut().find(|file| file.path == path);
                file.unwrap().content = Content::Photo(id);
                one.places.push(KnownPlace {
                    stamp: Some(stamp),
                    photo_size: stamp.size,
                    registered_at: DateTime::from_timestamp(at, 0).unwrap(),
                    ..place(id, &path)
                });
            }
            other => panic!("{other:?}"),
        }
    }
    one.previous_listing = DateTime::from_timestamp(at, 0).unwrap();
    result
}

#[test]
fn a_deleted_folder_is_asked_about_until_the_owner_answers() {
    // A new file arrives before run `arrives`, saved by the owner or by a download.
    for arrives in 1..=5 {
        for downloaded in [true, false] {
            let deleted = (1..=20).map(|id| place(id, &format!("P/{id}.jpg")));
            let mut one = large(deleted.collect(), vec![]);
            one.profile_folders = vec!["P".into()];
            one.previous_listing = DateTime::from_timestamp(1, 0).unwrap();
            for run in 1..=6 {
                if run == arrives {
                    one.files.push(new("P/n.jpg", 900));
                    if downloaded {
                        one.files.last_mut().unwrap().content = Content::Photo(900);
                        one.places.push(KnownPlace {
                            registered_at: DateTime::from_timestamp(run * 10 - 5, 0).unwrap(),
                            stamp: Some(stamp(1900, 5_000)),
                            ..place(900, "P/n.jpg")
                        });
                    }
                }
                let result = next_run(&mut one, run * 10);
                let why = format!("file before run {arrives}, now {run}, {downloaded}");
                if run == 1 {
                    assert_eq!(result.question, None, "{why}");
                    continue;
                }
                let question = result.question.expect(&why);
                assert_eq!(question.places, (1..=20).collect::<Vec<_>>(), "{why}");
            }
            one.approved = (1..=20).collect();
            assert_eq!(next_run(&mut one, 70).question, None);
            assert_eq!(one.places.len(), 2_001);
        }
    }
}

#[test]
fn a_folder_with_an_older_photo_left_did_not_disappear() {
    let mut one = large(vec![absent(1, "P/1.jpg"), place(2, "P/2.jpg")], vec![]);
    one.files.push(photo("P/2.jpg", 2));
    one.profile_folders = vec!["P".into()];
    assert_eq!(plan(&one).question, None);
    assert_eq!(actions(&plan(&one)), [Action::Gone { place: 1 }]);
}

#[test]
fn a_later_deletion_does_not_make_new_files_count_as_old() {
    let at = |second| DateTime::from_timestamp(second, 0).unwrap();
    let later = |id, path: &str| KnownPlace {
        registered_at: at(20),
        ..place(id, path)
    };
    // Photo 1 went missing at 10. Two downloads came at 20 and one is missing since 30.
    let mut one = large(
        vec![
            KnownPlace {
                absent_since: Some(at(10)),
                ..place(1, "P/1.jpg")
            },
            KnownPlace {
                absent_since: Some(at(30)),
                ..later(2, "P/2.jpg")
            },
            later(3, "P/3.jpg"),
        ],
        vec![photo("P/3.jpg", 3)],
    );
    one.profile_folders = vec!["P".into()];
    assert_eq!(plan(&one).question.unwrap().places, [1, 2]);
}

#[test]
fn a_file_at_one_old_path_excuses_only_that_photo() {
    let missing = (1..=5).map(|id| absent(id, &format!("P/{id}.jpg")));
    let mut one = large(missing.collect(), vec![photo("P/1.jpg", 9_000)]);
    one.profile_folders = vec!["P".into()];
    let question = plan(&one).question.unwrap();
    assert_eq!(question.reasons, [Reason::ProfileFolder("P".into())]);
    one.places.retain(|place| !(2..=5).contains(&place.id));
    let result = plan(&one);
    assert_eq!(result.question, None);
    assert_eq!(actions(&result).len(), 2);
}

#[test]
fn what_was_in_a_question_waits_also_when_its_reason_is_gone() {
    let mut one = losing(150, 200);
    for row in &mut one.places[..150] {
        row.absent_since = None;
    }
    // The first listing asks nothing yet, but it says who will have to wait.
    let first = plan(&one);
    assert_eq!(first.question, None);
    assert_eq!(first.asked, (0..150).collect::<Vec<_>>());
    for row in &mut one.places[..150] {
        row.absent_since = Some(DateTime::UNIX_EPOCH);
        row.asked_since = Some(DateTime::UNIX_EPOCH);
    }
    // The owner puts all but one back, among many others.
    for id in 1..150 {
        one.files.push(photo(&format!("many/{id}.jpg"), id));
    }
    let more = large(vec![absent(900, "b/900.jpg")], vec![]);
    one.places.extend(more.places);
    one.files.extend(more.files);
    let later = plan(&one);
    let question = later.question.unwrap();
    assert_eq!((question.reasons, question.places), (vec![], vec![0]));
    // A later deletion that needs no question does not wait for that one.
    let gone = |id| Action::Gone { place: id };
    let done: Vec<_> = later.groups.iter().flatten().map(|s| &s.action).collect();
    assert!(done.contains(&&gone(900)) && !done.contains(&&gone(0)));
    one.approved = HashSet::from([0]);
    let yes = plan(&one);
    assert_eq!((yes.question, yes.asked), (None, vec![]));
}
