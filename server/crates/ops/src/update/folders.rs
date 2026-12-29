//! The folders of the releases: what one unpacks to, which one runs, and the changes of the
//! database that lie in it.
use muselens_core::{Error, Result};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Unpack plain files and folders only. The signature already vouches for the content,
/// this keeps a mistake in packing from writing anywhere else.
pub(super) fn unpack(package: &Path, release: &Path) -> std::io::Result<()> {
    let partial = release.with_extension("partial");
    if partial.exists() {
        fs::remove_dir_all(&partial)?;
    }
    fs::create_dir_all(&partial)?;
    let mut archive = tar::Archive::new(fs::File::open(package)?);
    archive.set_preserve_mtime(false);
    for entry in archive.entries()? {
        let mut entry = entry?;
        let kind = entry.header().entry_type();
        if !(kind.is_file() || kind.is_dir()) || !entry.unpack_in(&partial)? {
            return Err(std::io::Error::other("unexpected entry"));
        }
        // The name of the folder says later that all of it is there, also after a power cut.
        fs::File::open(partial.join(entry.path()?))?.sync_all()?;
    }
    fs::File::open(&partial)?.sync_all()?;
    fs::rename(partial, release)?;
    fs::File::open(release.parent().unwrap_or(Path::new(".")))?.sync_all()
}

/// The scripts that lead from one schema to another, in order. Each is named by the first
/// sixteen characters of the identity before and after it. Empty when nothing has to
/// change, nothing when no way is known.
pub(super) fn changes_between(release: &Path, from: &str, to: &str) -> Option<Vec<PathBuf>> {
    let folder = release.join("database");
    let short = |identity: &str| identity.get(..16).map(str::to_owned);
    let (mut at, to) = (short(from)?, short(to)?);
    let known: Vec<(String, String, PathBuf)> = fs::read_dir(&folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let (before, after) = name.strip_suffix(".sql")?.split_once('-')?;
            Some((before.to_owned(), after.to_owned(), entry.path()))
        })
        .collect();
    // Shortest way first: breadth over a handful of scripts.
    let mut ways = std::collections::VecDeque::from([Vec::<usize>::new()]);
    let mut seen = std::collections::BTreeSet::from([at.clone()]);
    while let Some(way) = ways.pop_front() {
        if let Some(&last) = way.last() {
            let (_, after, _) = &known[last];
            at.clone_from(after);
        }
        if at == to {
            return Some(way.into_iter().map(|step| known[step].2.clone()).collect());
        }
        for (step, (before, after, _)) in known.iter().enumerate() {
            if *before == at && seen.insert(after.clone()) {
                ways.push_back([way.clone(), vec![step]].concat());
            }
        }
    }
    None
}

/// Replace a symbolic link in one step.
pub(super) fn point_to(link: &Path, target: &str) -> Result<()> {
    let next = link.with_extension("next");
    let _ = fs::remove_file(&next);
    std::os::unix::fs::symlink(target, &next)
        .and_then(|()| fs::rename(&next, link))
        .map_err(|_| Error::unavailable("The current release could not be marked."))
}
