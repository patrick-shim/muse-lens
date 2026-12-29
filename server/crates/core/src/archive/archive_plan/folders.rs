//! Profile folders: which ones hold a path, and which were renamed.
use super::*;

/// Finds the profile folders above a path, in either Unicode form and in any case.
pub(super) struct ProfileFolders {
    by_key: HashMap<String, usize>,
    depths: Vec<usize>,
}
impl ProfileFolders {
    pub(super) fn new(folders: &[String]) -> Self {
        let depth = |folder: &String| folder.split('/').count();
        Self {
            by_key: folders
                .iter()
                .enumerate()
                .map(|(at, folder)| (collision_key(folder), at))
                .collect(),
            depths: folders.iter().map(depth).collect(),
        }
    }
    pub(super) fn containing(&self, path: &str) -> Vec<usize> {
        if self.by_key.is_empty() {
            return Vec::new();
        }
        let key = collision_key(path);
        key.match_indices('/')
            .filter_map(|(end, _)| self.by_key.get(&key[..end]))
            .copied()
            .collect()
    }
    /// The rest of a path inside this folder, with its first slash.
    pub(super) fn below<'a>(&self, folder: usize, path: &'a str) -> &'a str {
        path.match_indices('/')
            .nth(self.depths[folder] - 1)
            .map_or("", |(end, _)| &path[end..])
    }
}

impl Planner<'_> {
    /// Every file left the folder, and those that moved kept their path below one other.
    pub(super) fn find_renamed_folders(&mut self) {
        let folders = ProfileFolders::new(&self.scan.profile_folders);
        let mut targets: BTreeMap<usize, HashSet<Option<&str>>> = BTreeMap::new();
        for draft in &self.steps {
            if let (Action::Move { .. }, Some(place)) = (&draft.step.action, draft.place)
                && place.on_nas()
            {
                for folder in folders.containing(&place.path) {
                    let rest = folders.below(folder, &place.path);
                    let target = draft.path.strip_suffix(rest);
                    targets.entry(folder).or_default().insert(target);
                }
            }
        }
        targets.retain(|_, targets| targets.len() == 1);
        if targets.is_empty() {
            return;
        }
        for file in &self.scan.files {
            for folder in folders.containing(&file.path) {
                targets.remove(&folder);
            }
        }
        for unread in &self.scan.unread_folders {
            for folder in folders.containing(&format!("{unread}/")) {
                targets.remove(&folder);
            }
        }
        for (folder, target) in targets {
            let folder = &self.scan.profile_folders[folder];
            if let Some(Some(target)) = target.into_iter().next()
                && !self.is_unread(folder)
            {
                let renamed = (folder.clone(), target.to_owned());
                self.out.renamed_folders.push(renamed);
            }
        }
    }
    pub(super) fn is_unread(&self, path: &str) -> bool {
        self.scan.unread_folders.iter().any(|folder| {
            folder.is_empty()
                || path == folder
                || path
                    .strip_prefix(folder.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
        })
    }
}
