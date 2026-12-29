//! Is every registered photo still at its path, and which names or sizes stand in the way of saying so?
use super::*;

/// Two places can be registered at one path while a replaced one has not ended yet. The
/// present one counts, then the older one. See [`Now::place_at`].
pub(super) fn first_at_each_path(places: &[KnownPlace]) -> HashMap<&str, i64> {
    let rank = |place: &KnownPlace| (place.state != PlaceState::Present, place.id);
    let mut first: HashMap<&str, &KnownPlace> = HashMap::new();
    for place in places.iter().filter(|place| place.on_nas()) {
        let known = first.entry(&place.path).or_insert(place);
        if rank(place) < rank(known) {
            *known = place;
        }
    }
    let ids = first.into_iter().map(|(path, place)| (path, place.id));
    ids.collect()
}

impl<'a> Planner<'a> {
    pub(super) fn find_unsettled_sizes(&mut self, quiet: impl Fn(&str) -> bool) {
        let own: HashMap<_, _> = self
            .places
            .iter()
            .filter(|place| place.on_nas())
            .map(|place| ((place.path.as_str(), place.photo_size), place.photo))
            .collect();
        for file in &self.scan.files {
            let photo = match file.content {
                Content::Unusable if quiet(&file.path) => {
                    own.get(&(file.path.as_str(), file.stamp.size)).copied()
                }
                Content::Unusable | Content::NotReady => None,
                _ if quiet(&file.path) => continue,
                _ => None,
            };
            let photos = self.unsettled_sizes.entry(file.stamp.size).or_default();
            photos.insert(photo);
        }
    }
    /// A registered file keeps its name. After that the order of the paths decides.
    pub(super) fn find_collisions(&mut self) {
        let registered: HashMap<_, _> = self
            .places
            .iter()
            .filter(|place| place.state == PlaceState::Present)
            .map(|place| (place.path.as_str(), place.id))
            .collect();
        let found = self.files.iter().map(|file| (file.path.as_str(), *file));
        let mut files: Vec<_> = found
            .filter(|(path, file)| {
                file.content != Content::Unusable || registered.contains_key(path)
            })
            .map(|(path, _)| (!registered.contains_key(path), path))
            // What is in an unread folder still has its name.
            .chain(
                registered
                    .keys()
                    .filter(|path| self.is_unread(path) && !self.by_path.contains_key(*path))
                    .map(|path| (false, *path)),
            )
            .collect();
        files.sort_unstable();
        let mut spellings: HashMap<String, &str> = HashMap::new();
        for (unregistered, path) in files {
            let key = collision_key(path);
            // The key of a path has as many parts as the path itself.
            let ends = |text: &str| -> Vec<usize> {
                let parts = text.match_indices('/').map(|(at, _)| at);
                parts.chain([text.len()]).collect()
            };
            let parts: Vec<_> = ends(&key).into_iter().zip(ends(path)).collect();
            let taken = parts.iter().any(|(key_end, end)| {
                spellings
                    .get(&key[..*key_end])
                    .is_some_and(|first| *first != &path[..*end])
            });
            if taken && unregistered {
                self.colliding.insert(path);
                continue;
            }
            if taken {
                self.notice(path, Problem::NameCollision, Some(registered[path]));
            }
            for (key_end, end) in parts {
                if !spellings.contains_key(&key[..key_end]) {
                    spellings.insert(key[..key_end].to_owned(), &path[..end]);
                }
            }
        }
    }
    pub(super) fn compare_registered_paths(&mut self) {
        let mut explained = HashSet::new();
        for place in self
            .places
            .clone()
            .into_iter()
            .filter(|place| place.on_nas())
        {
            let path = place.path.as_str();
            let fate = match self.by_path.get(path).copied() {
                None if self.is_unread(path) => Fate::Stays,
                None => Fate::Lost,
                Some(file) => {
                    let fate = self.compare(place, file);
                    if fate != Fate::Lost {
                        explained.insert(path);
                    }
                    fate
                }
            };
            self.fates.insert(place.id, fate);
        }
        for file in self.files.clone() {
            if explained.contains(file.path.as_str()) {
                continue;
            }
            match file.content {
                Content::Photo(_) | Content::New(_) => self.arrivals.push(file),
                Content::Unusable => self.notice(&file.path, Problem::Unusable, None),
                Content::Unread | Content::NotReady => {
                    let photos = self.unsettled_sizes.entry(file.stamp.size).or_default();
                    photos.insert(None);
                    self.out.later += 1;
                }
            }
        }
        self.arrivals.sort_by(|a, b| a.path.cmp(&b.path));
    }
    /// A place and the file that is now at its path.
    fn compare(&mut self, place: &'a KnownPlace, file: &'a FoundFile) -> Fate {
        let same_stamp = place.stamp.is_some_and(|known| known.same_as(file.stamp));
        match &file.content {
            Content::NotReady => {
                self.out.later += 1;
                self.seen_again(place);
                return Fate::Unsettled;
            }
            Content::Unusable => {
                self.notice(&file.path, Problem::Unusable, Some(place.id));
                self.seen_again(place);
                return Fate::Stays;
            }
            Content::New(_) if same_stamp => {
                self.notice(&file.path, Problem::PossiblyDamaged, Some(place.id));
                self.seen_again(place);
                return Fate::Stays;
            }
            Content::Photo(photo) if *photo == place.photo => {}
            Content::Unread => {}
            Content::Photo(_) | Content::New(_) => return Fate::Lost,
        }
        let conflicting = place.state == PlaceState::Conflicting;
        let collides = self.colliding.contains(file.path.as_str());
        if conflicting && collides {
            self.notice(&file.path, Problem::NameCollision, Some(place.id));
        }
        let collision_ended = conflicting && !collides;
        if !same_stamp || place.absent_since.is_some() || collision_ended {
            let action = Action::Confirm {
                place: place.id,
                stamp: file.stamp,
                collision_ended,
            };
            self.step(action, &file.path, Some(place));
        }
        Fate::Stays
    }
    pub(super) fn seen_again(&mut self, place: &'a KnownPlace) {
        if place.absent_since.is_some() {
            self.step(
                Action::SeenAgain { place: place.id },
                &place.path,
                Some(place),
            );
        }
    }
    /// A move keeps the size, so only a file of the same size can be the missing one.
    pub(super) fn may_be_unsettled(&self, place: &KnownPlace) -> bool {
        self.unsettled_sizes
            .get(&place.photo_size)
            .is_some_and(|photos| photos.iter().any(|photo| *photo != Some(place.photo)))
    }
}
