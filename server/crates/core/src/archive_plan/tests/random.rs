//! An invented library that changes at random, and one as large as the real one.
use super::*;

struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % limit
    }
}

/// An invented NAS, an invented database, and an owner who works on the NAS while
/// the scanner lists it and before it applies its plan.
#[derive(Default)]
struct World {
    /// Path to bytes and time.
    nas: BTreeMap<String, (u64, i64)>,
    places: Vec<KnownPlace>,
    photos: HashMap<u64, i64>,
    facts: HashMap<i64, PhotoFacts>,
    /// Place to bytes and time.
    trash: HashMap<i64, (u64, i64)>,
    intents: Vec<String>,
    clock: i64,
    next: i64,
}

impl World {
    fn path(random: &mut Random) -> String {
        let folder = ["가", "나", "Kim", "kim"][random.below(4)];
        let name = ["1", "2", "3", "x", "X", "Café", "Cafe\u{301}"][random.below(7)];
        format!("{folder}/{name}.jpg")
    }
    fn stamp((bytes, time): (u64, i64)) -> Stamp {
        stamp(1000 + bytes, time)
    }
    fn owner_acts(&mut self, random: &mut Random) {
        self.clock += 1;
        let (one, other) = (Self::path(random), Self::path(random));
        match random.below(6) {
            // Few different bytes, so known photos return and copies appear.
            0 | 1 => {
                let bytes = random.below(12) as u64;
                self.nas.insert(one, (bytes, self.clock));
            }
            2 => {
                self.nas.remove(&one);
            }
            3 => {
                if let Some(file) = self.nas.remove(&one) {
                    self.nas.insert(other, file);
                }
            }
            4 => {
                let (a, b) = (self.nas.remove(&one), self.nas.remove(&other));
                self.nas.extend(a.map(|file| (other, file)));
                self.nas.extend(b.map(|file| (one, file)));
            }
            _ => {
                if let Some(file) = self.nas.get_mut(&one) {
                    file.1 = self.clock;
                }
            }
        }
    }
    /// The app moves a photo to the trash, or the owner takes one out by hand.
    fn trash_acts(&mut self, random: &mut Random) {
        self.clock += 1;
        let path = Self::path(random);
        let row = self
            .places
            .iter_mut()
            .find(|row| row.path == path && row.state == Present);
        if random.below(2) == 0
            && let Some(row) = row
            && self
                .nas
                .get(&path)
                .is_some_and(|(bytes, _)| self.photos.get(bytes) == Some(&row.photo))
        {
            self.trash.insert(row.id, self.nas.remove(&path).unwrap());
            row.path = trash_path(row.id);
            row.state = Trashed;
            row.absent_since = None;
            row.row_version += 1;
        } else if let Some(id) = self.trash.keys().min().copied()
            && !self.nas.contains_key(&path)
        {
            self.nas
                .extend(self.trash.remove(&id).map(|file| (path, file)));
        }
    }
    /// A download puts a file under a free name and registers it.
    fn publisher_acts(&mut self, random: &mut Random) {
        self.clock += 1;
        let path = Self::path(random);
        let key = collision_key(&path);
        if self.nas.keys().any(|other| collision_key(other) == key)
            || self
                .places
                .iter()
                .any(|row| row.on_nas() && collision_key(&row.path) == key)
        {
            return;
        }
        let file = (random.below(12) as u64, self.clock);
        self.nas.insert(path.clone(), file);
        self.apply(&Action::Add {
            path,
            stamp: Self::stamp(file),
            bytes: Bytes::New(identity(file.0)),
            conflicting: false,
        });
    }
    fn run(&mut self, random: &mut Random, busy: bool) -> Plan {
        // The owner is active in half of the runs only, so that wrong decisions in
        // the others cannot be excused by what changed meanwhile.
        let active = busy && random.below(2) == 0;
        // The list is read path by path, not at one moment.
        let places = self.places.clone();
        let mut files = Vec::new();
        let mut after = String::new();
        while let Some((path, file)) = self.nas.range(after.clone()..).next() {
            let (path, file) = (path.clone(), *file);
            after = format!("{path}\0");
            let place = places
                .iter()
                .find(|place| place.path == path && place.on_nas());
            let content = if !must_read(place, Self::stamp(file), random.below(4) == 0) {
                Content::Unread
            } else {
                match random.below(if busy { 12 } else { 1 }) {
                    1 | 2 => Content::NotReady,
                    3 => Content::Unusable,
                    _ => self
                        .photos
                        .get(&file.0)
                        .map_or_else(|| Content::New(identity(file.0)), |id| Content::Photo(*id)),
                }
            };
            files.push(FoundFile {
                path,
                stamp: Self::stamp(file),
                content,
            });
            if active && random.below(10) == 0 {
                self.owner_acts(random);
            }
        }
        let mut one = scan(places, files);
        one.photos.clone_from(&self.facts);
        one.trash = Some(self.trash.keys().copied().collect());
        self.intents.clear();
        if busy && random.below(4) == 0 {
            self.intents.push(Self::path(random));
        }
        one.open_intents.clone_from(&self.intents);
        if busy && random.below(6) == 0 {
            let folder = ["가", "나", "Kim", "kim"][random.below(4)];
            one.files
                .retain(|file| !file.path.starts_with(&format!("{folder}/")));
            one.unread_folders = vec![folder.into()];
        }
        let first = plan(&one);
        if let Some(question) = &first.question {
            one.approved.extend(&question.places);
        }
        let result = plan(&one);
        assert_eq!(result.question, None);
        if active {
            match random.below(4) {
                0 => self.owner_acts(random),
                1 => self.trash_acts(random),
                _ => self.publisher_acts(random),
            }
        }
        let shown = self.photos_with_a_place();
        for group in &result.groups {
            // A group applies as a whole or waits for the next run.
            if group.iter().all(|step| step.still_true(self)) {
                for step in group {
                    self.apply(&step.action);
                }
            }
        }
        self.check_rows();
        if !active {
            let balance = Balance::new(one.files.len(), &self.places, result.count);
            // Every group applied, except what the writer works at.
            if one.open_intents.is_empty() {
                let complete = one.unread_folders.is_empty();
                assert_eq!(balance.agrees(), complete.then_some(true));
            }
            let mut still = self.photos_with_a_place();
            // An edit ends its place also while a folder is unread. It is no removal.
            if !one.unread_folders.is_empty() {
                let steps = result.groups.iter().flatten();
                still.extend(steps.filter_map(|step| match step.action {
                    Action::Edit { old_photo, .. } | Action::EditedCopy { old_photo, .. } => {
                        Some(old_photo)
                    }
                    _ => None,
                }));
            }
            for (path, (bytes, _)) in &self.nas {
                if let Some(photo) = self.photos.get(bytes) {
                    assert!(
                        still.contains(photo) || !shown.contains(photo),
                        "photo {photo} is at {path} and was called removed"
                    );
                }
            }
        }
        result
    }
    fn photos_with_a_place(&self) -> HashSet<i64> {
        let rows = self.places.iter().filter(|row| row.on_nas());
        rows.map(|row| row.photo).collect()
    }
    fn photo(&mut self, bytes: &Bytes) -> i64 {
        match bytes {
            Bytes::Known(id) => *id,
            Bytes::New(identity) => {
                self.next += 1;
                let photo = *self
                    .photos
                    .entry(identity.byte_size - 1000)
                    .or_insert(self.next);
                self.facts.entry(photo).or_insert(PhotoFacts {
                    by_owner: true,
                    has_post: photo % 4 == 0,
                    is_edit: false,
                    added_at: (photo % 5 != 0)
                        .then(|| DateTime::from_timestamp(self.clock, 0).unwrap()),
                });
                photo
            }
        }
    }
    fn apply(&mut self, action: &Action) {
        let state = |conflicting: bool| if conflicting { Conflicting } else { Present };
        // An edit ends the old place. The new one is another row.
        let added = match action {
            Action::Add {
                path,
                stamp,
                bytes,
                conflicting,
            } => Some((path, stamp, bytes.clone(), conflicting)),
            Action::Edit {
                path,
                stamp,
                new,
                conflicting,
                ..
            } => Some((path, stamp, Bytes::New(new.clone()), conflicting)),
            _ => None,
        };
        if let Some((path, stamp, bytes, conflicting)) = added {
            let photo = self.photo(&bytes);
            self.next += 1;
            let registered_at = match action {
                Action::Edit { place, .. } => {
                    let old = self.places.iter().find(|row| row.id == *place);
                    old.unwrap().registered_at
                }
                _ => DateTime::from_timestamp(self.clock, 0).unwrap(),
            };
            self.places.push(KnownPlace {
                id: self.next,
                photo,
                photo_size: stamp.size,
                path: path.clone(),
                state: state(*conflicting),
                stamp: Some(*stamp),
                absent_since: None,
                asked_since: None,
                registered_at,
                row_version: 1,
            });
        }
        if let Action::EditedCopy {
            old_photo, photo, ..
        } = action
        {
            let arrived = self.facts[old_photo].added_at;
            let copy = self.facts.get_mut(photo).unwrap();
            assert!(copy.by_owner && !copy.is_edit && !copy.has_post);
            copy.is_edit = true;
            copy.added_at = arrived;
        }
        let (Action::Move { place: id, .. }
        | Action::EditedCopy { place: id, .. }
        | Action::Edit { place: id, .. }
        | Action::Confirm { place: id, .. }
        | Action::SeenAgain { place: id }
        | Action::FirstAbsence { place: id, .. }
        | Action::Gone { place: id }) = action
        else {
            return;
        };
        let row = self.places.iter_mut().find(|row| row.id == *id).unwrap();
        row.row_version += 1;
        row.absent_since = None;
        match action {
            Action::Move {
                path,
                stamp,
                conflicting,
                ..
            } => {
                row.path.clone_from(path);
                row.stamp = Some(*stamp);
                row.state = state(*conflicting);
            }
            Action::Confirm {
                stamp,
                collision_ended,
                ..
            } => {
                row.stamp = Some(*stamp);
                if *collision_ended {
                    row.state = Present;
                }
            }
            Action::FirstAbsence { since, .. } => row.absent_since = Some(*since),
            Action::Gone { .. } | Action::Edit { .. } | Action::EditedCopy { .. } => {
                row.state = Gone;
            }
            Action::Add { .. } | Action::SeenAgain { .. } => {}
        }
    }
    /// What unique indexes would refuse, after every group.
    fn check_rows(&self) {
        let mut paths = HashSet::new();
        let mut keys = HashSet::new();
        for row in &self.places {
            if matches!(row.state, Present | Conflicting) {
                assert!(paths.insert(&row.path), "two rows at {}", row.path);
            }
            if row.state == Present {
                assert!(keys.insert(collision_key(&row.path)), "{}", row.path);
            }
        }
    }
}

impl Now for World {
    fn row_version(&self, place: i64) -> Option<i64> {
        let row = self.places.iter().find(|row| row.id == place);
        row.map(|row| row.row_version)
    }
    fn stamp(&self, path: &str) -> Option<Stamp> {
        let trashed = path.strip_prefix(".muselens-trash/");
        let file = match trashed {
            Some(id) => self.trash.get(&id.parse().unwrap()),
            None => self.nas.get(path),
        };
        file.copied().map(Self::stamp)
    }
    fn has_open_intent(&self, path: &str) -> bool {
        let same = |intent: &String| collision_key(intent) == collision_key(path);
        self.intents.iter().any(same)
    }
    fn place_at(&self, path: &str) -> Option<i64> {
        let mut rows = self.places.iter().filter(|row| row.on_nas());
        rows.find(|row| row.path == path).map(|row| row.id)
    }
    fn knows(&self, bytes: &ByteIdentity) -> bool {
        self.photos.contains_key(&(bytes.byte_size - 1000))
    }
    fn facts(&self, photo: i64) -> Option<PhotoFacts> {
        self.facts.get(&photo).copied()
    }
}

#[test]
fn after_random_changes_two_quiet_runs_make_the_database_equal() {
    for seed in 1..=1_500_u64 {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut world = World::default();
        for _ in 0..10 {
            for _ in 0..random.below(6) {
                world.owner_acts(&mut random);
            }
            if random.below(3) == 0 {
                world.trash_acts(&mut random);
            }
            world.run(&mut random, true);
        }
        world.run(&mut random, false);
        let last = world.run(&mut random, false);
        let on_nas: BTreeMap<_, _> = world
            .nas
            .iter()
            .map(|(path, (bytes, _))| (path.clone(), world.photos[bytes]))
            .collect();
        let recorded: BTreeMap<_, _> = world
            .places
            .iter()
            .filter(|place| matches!(place.state, Present | Conflicting))
            .map(|place| (place.path.clone(), place.photo))
            .collect();
        assert_eq!(recorded, on_nas, "seed {seed}");
        assert_eq!(last.count, Count::default(), "seed {seed}");
        assert_eq!(
            world.run(&mut random, false).groups,
            Vec::<Vec<Step>>::new()
        );
    }
}

/// Run with `cargo test --release -p muselens-core whole_library -- --ignored --nocapture`.
#[test]
#[ignore = "measures time on 330,000 invented files"]
fn whole_library_is_compared_in_seconds() {
    let path = |id: i64| format!("사람 {}/2026-01-01_account_Code{id}_01.jpg", id % 900);
    let mut one = scan(
        (0..330_000).map(|id| absent(id, &path(id))).collect(),
        (3_000..330_000).map(|id| photo(&path(id), id)).collect(),
    );
    one.files
        .extend((0..2_000).map(|id| photo(&format!("새/{id}.jpg"), id)));
    one.profile_folders = (0..900).map(|n| format!("사람 {n}")).collect();
    let start = std::time::Instant::now();
    let result = plan(&one);
    println!("{} groups in {:?}", result.groups.len(), start.elapsed());
    assert!(start.elapsed().as_secs() < 20);
}
