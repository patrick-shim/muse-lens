//! Files that no path explains: moved, new or edited.
use super::*;

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
pub(super) fn known_photo(file: &FoundFile) -> Option<i64> {
    match file.content {
        Content::Photo(photo) => Some(photo),
        _ => None,
    }
}

impl<'a> Planner<'a> {
    /// Give a file with known bytes to a place of this photo that lost its file. A place
    /// with nothing at its path wins, because another file at the path can be an edit.
    /// Then the same path wins, then the same file name, then any.
    pub(super) fn match_moves(&mut self) {
        let mut searching: HashMap<i64, Vec<(u8, &KnownPlace)>> = HashMap::new();
        let mut order: Vec<_> = self
            .places
            .iter()
            .filter_map(|place| self.search_rank(place).map(|rank| (rank, place.id, *place)))
            .collect();
        order.sort_by_key(|(rank, id, _)| (*rank, *id));
        for (rank, _, place) in order {
            searching
                .entry(place.photo)
                .or_default()
                .push((rank, place));
        }
        let closeness: [fn(&str, &str) -> bool; 3] = [
            |old, new| old == new,
            |old, new| file_name(old) == file_name(new),
            |_, _| true,
        ];
        for last_rank in [0, 1, 3] {
            for close in closeness {
                let arrivals = std::mem::take(&mut self.arrivals);
                for file in arrivals {
                    let place = known_photo(file)
                        .and_then(|photo| searching.get_mut(&photo))
                        .and_then(|places| {
                            let at = places.iter().position(|(rank, place)| {
                                *rank <= last_rank && close(&place.path, &file.path)
                            })?;
                            Some(places.remove(at).1)
                        });
                    match place {
                        Some(place) => self.move_to(place, file),
                        None => self.arrivals.push(file),
                    }
                }
            }
        }
    }
    /// Places that look for their file: lost ones, then taken out of the trash, then
    /// ones that were gone before.
    fn search_rank(&self, place: &KnownPlace) -> Option<u8> {
        match place.state {
            PlaceState::Present | PlaceState::Conflicting => {
                let occupied = self.by_path.contains_key(place.path.as_str());
                (self.fates[&place.id] == Fate::Lost).then_some(u8::from(occupied))
            }
            PlaceState::Trashed => self.left_the_trash(place).then_some(2),
            PlaceState::Gone => Some(3),
        }
    }
    pub(super) fn left_the_trash(&self, place: &KnownPlace) -> bool {
        let trash = self.scan.trash.as_ref();
        place.state == PlaceState::Trashed && trash.is_some_and(|ids| !ids.contains(&place.id))
    }
    fn move_to(&mut self, place: &'a KnownPlace, file: &'a FoundFile) {
        self.fates.insert(place.id, Fate::Leaves);
        let action = Action::Move {
            place: place.id,
            path: file.path.clone(),
            stamp: file.stamp,
            conflicting: self.collision_notice(file),
        };
        self.step(action, &file.path, Some(place));
    }
    pub(super) fn register_arrivals(&mut self) {
        let unsettled: HashSet<_> = self
            .places
            .iter()
            .filter(|place| self.fates.get(&place.id) == Some(&Fate::Unsettled))
            .map(|place| place.photo)
            .collect();
        let lost: HashMap<_, _> = self
            .places
            .iter()
            .filter(|place| self.fates.get(&place.id) == Some(&Fate::Lost))
            .map(|place| (place.path.as_str(), *place))
            .collect();
        for file in std::mem::take(&mut self.arrivals) {
            let bytes = match &file.content {
                // The place of this photo may turn out to have lost it to this path.
                Content::Photo(photo) if unsettled.contains(photo) => {
                    self.out.later += 1;
                    continue;
                }
                Content::Photo(photo) => Bytes::Known(*photo),
                Content::New(identity) => match lost.get(file.path.as_str()) {
                    Some(place) if self.may_be_unsettled(place) => {
                        self.out.later += 1;
                        continue;
                    }
                    Some(place) => {
                        self.edit(place, file, identity);
                        continue;
                    }
                    None => Bytes::New(identity.clone()),
                },
                Content::Unread | Content::NotReady | Content::Unusable => continue,
            };
            let action = Action::Add {
                path: file.path.clone(),
                stamp: file.stamp,
                bytes,
                conflicting: self.collision_notice(file),
            };
            self.step(action, &file.path, None);
        }
    }
    pub(super) fn edit(&mut self, place: &'a KnownPlace, file: &'a FoundFile, new: &ByteIdentity) {
        self.fates.insert(place.id, Fate::Leaves);
        let action = Action::Edit {
            place: place.id,
            path: file.path.clone(),
            stamp: file.stamp,
            old_photo: place.photo,
            new: new.clone(),
            conflicting: self.collision_notice(file),
        };
        self.step(action, &file.path, Some(place));
    }
    /// The owner saved an edited copy under another name first, which was registered, and
    /// then put it at the path of the original.
    pub(super) fn link_edited_copies(&mut self) {
        let lost: HashMap<_, _> = self
            .places
            .iter()
            .filter(|place| self.fates.get(&place.id) == Some(&Fate::Lost))
            .filter(|place| !self.may_be_unsettled(place))
            .map(|place| (place.path.as_str(), *place))
            .collect();
        let facts = |photo| self.scan.photos.get(&photo).copied();
        let copies: Vec<_> = self
            .steps
            .iter()
            .filter_map(|draft| {
                let photo = match &draft.step.action {
                    Action::Add {
                        bytes: Bytes::Known(photo),
                        ..
                    } => *photo,
                    Action::Move { .. } => draft.place?.photo,
                    _ => return None,
                };
                let old = *lost.get(draft.path)?;
                is_edited_copy(facts, photo, old.photo).then_some((old, photo))
            })
            .collect();
        // A photo is an edited copy of only one other.
        let mut linked = HashSet::new();
        for (old, photo) in copies {
            if !linked.insert(photo) {
                continue;
            }
            self.fates.insert(old.id, Fate::Leaves);
            let action = Action::EditedCopy {
                place: old.id,
                old_photo: old.photo,
                photo,
            };
            self.step(action, &old.path, Some(old));
        }
    }
}
