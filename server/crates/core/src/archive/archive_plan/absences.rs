//! Photos that are not there any more, and when the owner is asked about them.
use super::*;

impl Planner<'_> {
    /// Places without a file after every move was matched.
    pub(super) fn judge_absences(&mut self) {
        // A photo can have been moved into a folder that could not be listed.
        if !self.scan.unread_folders.is_empty() {
            return;
        }
        let trash = self.scan.trash.as_ref();
        for place in self.places.clone() {
            let in_trash = trash.is_some_and(|ids| ids.contains(&place.id));
            if place.state == PlaceState::Trashed && in_trash {
                self.seen_again(place);
            }
        }
        let missing: Vec<_> = self
            .places
            .iter()
            .copied()
            .filter(|place| match self.fates.get(&place.id) {
                Some(fate) => *fate == Fate::Lost,
                None => self.left_the_trash(place),
            })
            .collect();
        let withheld = self.ask_about(&missing);
        for place in missing {
            if self.may_be_unsettled(place) {
                continue;
            }
            if place.absent_since.is_none() {
                self.step(
                    Action::FirstAbsence {
                        place: place.id,
                        since: self.scan.previous_listing,
                    },
                    &place.path,
                    Some(place),
                );
            } else if !withheld.contains(&place.id) {
                self.fates.insert(place.id, Fate::Leaves);
                self.step(Action::Gone { place: place.id }, &place.path, Some(place));
            }
        }
    }
    /// The places that wait for the owner. A reason names everything that is missing now, also
    /// for the first time, because one deletion can fall into two listings. The question is
    /// asked when a second listing confirmed some of it. Without a reason, what was part of a
    /// question before still waits.
    fn ask_about(&mut self, missing: &[&KnownPlace]) -> HashSet<i64> {
        let missing: HashMap<_, _> = missing
            .iter()
            .filter(|place| place.on_nas())
            .map(|place| (place.id, *place))
            .collect();
        let asked: HashSet<_> = missing
            .values()
            .filter(|place| !self.scan.approved.contains(&place.id))
            .filter(|place| !self.may_be_unsettled(place))
            .map(|place| place.id)
            .collect();
        let registered = || self.scan.places.iter().filter(|place| place.on_nas());
        let before: HashSet<_> = registered().map(|place| place.photo).collect();
        let mut kept: HashSet<_> = registered()
            .filter(|place| !missing.contains_key(&place.id))
            .map(|place| place.photo)
            .collect();
        kept.extend(self.files.iter().filter_map(|file| known_photo(file)));
        let photos = asked
            .iter()
            .map(|id| missing[id].photo)
            .filter(|photo| !kept.contains(photo))
            .collect::<HashSet<_>>()
            .len();
        let mut reasons = Vec::new();
        if photos > DISAPPEARED_PHOTOS || photos * 100 > before.len() * DISAPPEARED_PERCENT {
            reasons.push(Reason::ManyPhotos {
                missing: photos,
                of: before.len(),
            });
        }
        reasons.extend(self.disappeared_folders(&asked, &missing));
        let waits = |id: &i64| !reasons.is_empty() || missing[id].asked_since.is_some();
        let asked: HashSet<_> = asked.into_iter().filter(waits).collect();
        let mut places: Vec<_> = asked.iter().copied().collect();
        places.sort_unstable();
        self.out.asked.clone_from(&places);
        if places.iter().any(|id| missing[id].absent_since.is_some()) {
            self.out.question = Some(Question { reasons, places });
        }
        asked
    }
    /// Folders with missing photos and without any that was there before they went missing.
    /// What came later does not count, however often this runs before the owner answers: a
    /// download can put a new file into a folder that was deleted by mistake.
    fn disappeared_folders(
        &self,
        asked: &HashSet<i64>,
        missing: &HashMap<i64, &KnownPlace>,
    ) -> Vec<Reason> {
        let folders = ProfileFolders::new(&self.scan.profile_folders);
        let mut since: HashMap<usize, DateTime<Utc>> = HashMap::new();
        for place in asked.iter().map(|id| missing[id]) {
            // Another file has this name, as after an edit was undone. That is no deletion
            // of the folder, but it says nothing about the other missing photos.
            if self.by_path.contains_key(place.path.as_str()) {
                continue;
            }
            let last_seen = place.absent_since.unwrap_or(self.scan.previous_listing);
            for folder in folders.containing(&place.path) {
                let first = since.entry(folder).or_insert(last_seen);
                *first = last_seen.min(*first);
            }
        }
        if since.is_empty() {
            return Vec::new();
        }
        let moved: HashMap<_, _> = self
            .steps
            .iter()
            .filter(|draft| matches!(draft.step.action, Action::Move { .. }))
            .filter_map(|draft| Some((draft.place?.id, draft.path)))
            .collect();
        for place in self.scan.places.iter().filter(|place| place.on_nas()) {
            if missing.contains_key(&place.id) {
                continue;
            }
            let path = moved.get(&place.id).copied().unwrap_or(&place.path);
            for folder in folders.containing(path) {
                if since
                    .get(&folder)
                    .is_some_and(|since| place.registered_at <= *since)
                {
                    since.remove(&folder);
                }
            }
        }
        let mut disappeared: Vec<_> = since.into_keys().collect();
        disappeared.sort_unstable();
        let name = |at: usize| self.scan.profile_folders[at].clone();
        let reasons = disappeared.into_iter().map(name);
        reasons.map(Reason::ProfileFolder).collect()
    }
}
