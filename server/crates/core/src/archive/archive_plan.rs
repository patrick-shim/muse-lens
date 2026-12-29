//! The difference between the NAS and the database, and what the scanner does about it.
//! It reads no file and changes nothing. The NAS is right.
//!
//! The scanner lists the files, reads those that [`must_read`] names, asks [`plan`], and
//! applies each group in one transaction after checking every [`Step`] once more.
mod absences;
mod arrivals;
mod folders;
mod groups;
mod listing;
mod outcome;
mod registered;
mod steps;
use crate::{
    base::limits::{DISAPPEARED_PERCENT, DISAPPEARED_PHOTOS, SCANNER_GROUP},
    names::photo_names::{collision_key, trash_path},
    photos::media::ByteIdentity,
};
use chrono::{DateTime, Utc};
use std::collections::{BTreeMap, HashMap, HashSet};

use arrivals::*;
use folders::*;
use groups::*;
use registered::*;
use steps::is_edited_copy;

pub use listing::*;
pub use outcome::*;
pub use steps::{Action, Bytes, Look, Now, Step};

/// Compare one listing with the database.
pub fn plan(scan: &Scan) -> Plan {
    if !scan.sentinel_found {
        return Plan {
            question: Some(Question {
                reasons: vec![Reason::SentinelMissing],
                places: Vec::new(),
            }),
            ..Plan::default()
        };
    }
    let mut planner = Planner::new(scan);
    planner.compare_registered_paths();
    planner.match_moves();
    planner.register_arrivals();
    planner.link_edited_copies();
    planner.judge_absences();
    planner.wait_for_taken_names();
    planner.finish()
}

/// Why a place on the NAS is not simply where it was.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fate {
    /// Its file is there, or nothing can be said about it in this run.
    Stays,
    /// Another file is being written at its path.
    Unsettled,
    /// Its photo is not at its path any more.
    Lost,
    /// A step of this plan moves, edits or removes it.
    Leaves,
    /// Its photo was found, but the name there is still in use.
    Waits,
}
struct Planner<'a> {
    scan: &'a Scan,
    files: Vec<&'a FoundFile>,
    by_path: HashMap<&'a str, &'a FoundFile>,
    /// Files whose name, or the name of a folder above, collides with an earlier one.
    colliding: HashSet<&'a str>,
    /// Places without an open intent.
    places: Vec<&'a KnownPlace>,
    fates: HashMap<i64, Fate>,
    /// Files with known or new bytes that no place explains yet.
    arrivals: Vec<&'a FoundFile>,
    /// Which place is registered at a path outside the trash.
    registered: HashMap<&'a str, i64>,
    /// Sizes of files whose bytes this run cannot judge. Each may be a missing photo. An
    /// unusable file at its own path and with its own size is most likely still the photo
    /// registered there, which is given here, so it holds back no copy of that one.
    unsettled_sizes: HashMap<u64, HashSet<Option<i64>>>,
    steps: Vec<Draft<'a>>,
    out: Plan,
}
impl<'a> Planner<'a> {
    fn new(scan: &'a Scan) -> Self {
        let intents: HashSet<_> = scan
            .open_intents
            .iter()
            .map(|path| collision_key(path))
            .collect();
        let quiet = |path: &str| intents.is_empty() || !intents.contains(&collision_key(path));
        let files: Vec<_> = scan.files.iter().filter(|file| quiet(&file.path)).collect();
        let places: Vec<_> = scan
            .places
            .iter()
            .filter(|place| quiet(&place.path) && quiet(&trash_path(place.id)))
            .collect();
        let mut planner = Self {
            scan,
            by_path: files
                .iter()
                .map(|file| (file.path.as_str(), *file))
                .collect(),
            colliding: HashSet::new(),
            fates: HashMap::new(),
            arrivals: Vec::new(),
            registered: first_at_each_path(&scan.places),
            unsettled_sizes: HashMap::new(),
            steps: Vec::new(),
            out: Plan {
                later: scan.files.len() - files.len(),
                ..Plan::default()
            },
            files,
            places,
        };
        planner.find_unsettled_sizes(quiet);
        planner.find_collisions();
        for folder in &scan.unread_folders {
            planner.notice(folder, Problem::FolderNotReadable, None);
        }
        planner
    }

    /// A name can be registered only when the place that has it leaves in this plan.
    /// Otherwise the step waits, and so does everything that waits for that step.
    fn wait_for_taken_names(&mut self) {
        if self.steps.iter().all(|draft| draft.registers().is_none()) {
            return;
        }
        let mut holders: HashMap<String, Vec<&KnownPlace>> = HashMap::new();
        for place in self.scan.places.iter().filter(|place| place.on_nas()) {
            let key = collision_key(&place.path);
            holders.entry(key).or_default().push(place);
        }
        loop {
            let fates = &self.fates;
            let taken: HashSet<_> = self
                .steps
                .iter()
                .filter_map(|draft| draft.registers().map(|(path, _)| path.to_owned()))
                .collect();
            let blocked = |draft: &Draft| {
                if matches!(draft.step.action, Action::EditedCopy { .. }) {
                    return !taken.contains(draft.path);
                }
                let Some((path, conflicting)) = draft.registers() else {
                    return false;
                };
                let same_name = holders.get(&collision_key(path));
                same_name.into_iter().flatten().any(|holder| {
                    draft.place.is_none_or(|place| place.id != holder.id)
                        && fates.get(&holder.id) != Some(&Fate::Leaves)
                        && (holder.path == path
                            || (!conflicting && holder.state == PlaceState::Present))
                })
            };
            let (waiting, steps): (Vec<_>, Vec<_>) = std::mem::take(&mut self.steps)
                .into_iter()
                .partition(blocked);
            self.steps = steps;
            if waiting.is_empty() {
                return;
            }
            for draft in waiting {
                if matches!(draft.step.action, Action::Confirm { .. }) {
                    continue;
                }
                if draft.registers().is_some() {
                    self.out.later += 1;
                    self.notice(draft.path, Problem::NameInUse, None);
                }
                if let Some(place) = draft.place {
                    self.fates.insert(place.id, Fate::Waits);
                }
            }
        }
    }

    fn finish(mut self) -> Plan {
        self.steps.sort_by(|a, b| a.path.cmp(b.path));
        self.find_renamed_folders();
        self.out.count = self.count();
        self.out.notices.sort_by(|a, b| a.path.cmp(&b.path));
        self.out.groups = groups(self.steps);
        self.out
    }
    fn count(&self) -> Count {
        let found: HashSet<_> = self.scan.files.iter().map(|file| &*file.path).collect();
        let places = self.scan.places.iter().filter(|place| place.on_nas());
        let (mut in_place, mut missing) = (0, 0);
        for place in places {
            match self.fates.get(&place.id) {
                Some(Fate::Leaves) => {}
                Some(Fate::Lost | Fate::Waits) => missing += 1,
                _ if found.contains(&*place.path) => in_place += 1,
                _ => missing += 1,
            }
        }
        let arrived = self.steps.iter().filter(|draft| {
            use Action::{Add, Edit, Move};
            matches!(draft.step.action, Add { .. } | Move { .. } | Edit { .. })
        });
        // Two rows at one path would make this negative. The equation shows it then.
        let without_place = found.len().saturating_sub(in_place + arrived.count());
        let listed = self
            .out
            .notices
            .iter()
            .filter(|notice| match notice.problem {
                Problem::Unusable => notice.place.is_none(),
                problem => problem == Problem::NameInUse,
            })
            .count();
        Count {
            incomplete: !self.scan.unread_folders.is_empty(),
            missing,
            listed,
            waiting: without_place.saturating_sub(listed),
        }
    }
    fn collision_notice(&mut self, file: &FoundFile) -> bool {
        let collides = self.colliding.contains(file.path.as_str());
        if collides {
            self.notice(&file.path, Problem::NameCollision, None);
        }
        collides
    }
    fn notice(&mut self, path: &str, problem: Problem, place: Option<i64>) {
        self.out.notices.push(Notice {
            path: path.to_owned(),
            problem,
            place,
        });
    }
    fn step(&mut self, action: Action, path: &'a str, place: Option<&'a KnownPlace>) {
        let mut paths = Vec::new();
        match place {
            // The file may still be changing, and clearing an absence does no harm.
            Some(_) if matches!(action, Action::SeenAgain { .. }) => {}
            Some(place) if place.on_nas() => paths.push(place.path.clone()),
            Some(place) if place.state == PlaceState::Trashed => paths.push(trash_path(place.id)),
            _ => {}
        }
        if let Action::Add { path, .. } | Action::Move { path, .. } = &action
            && !paths.contains(path)
        {
            paths.push(path.clone());
        }
        let looks = paths
            .into_iter()
            .map(|path| Look {
                stamp: self.by_path.get(path.as_str()).map(|file| file.stamp),
                place: self.registered.get(path.as_str()).copied(),
                path,
            })
            .collect();
        self.steps.push(Draft {
            step: Step {
                action,
                row: place.map(|place| (place.id, place.row_version)),
                looks,
            },
            path,
            place,
        });
    }
}

#[cfg(test)]
mod tests;
