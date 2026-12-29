//! Free room, and what an interrupted run left behind.
use super::*;

/// Longer than any upload or any writing of a file lasts.
pub(super) const UNFINISHED_FOR: Duration = Duration::from_secs(24 * 60 * 60);
/// A name that this program gives to a file while it is written. Nothing else is touched.
fn is_unfinished(name: &str) -> bool {
    let Some(name) = name.strip_suffix(".part") else {
        return false;
    };
    let id = |text: &str| Uuid::parse_str(text).is_ok_and(|id| id.to_string() == text);
    match name.strip_prefix('.') {
        Some(upload) => upload
            .split_once(".ready.")
            .is_some_and(|(object, writer)| id(object) && id(writer)),
        None => id(name),
    }
}
/// Removes the old unfinished files directly in this folder. The photo of one that already
/// has its final name keeps that name.
pub(super) fn clear_unfinished(folder: &File, now: SystemTime) -> Result<usize> {
    let mut cleared = 0;
    for entry in posix::Dir::read_from(folder).map_err(|_| io_failure())? {
        let entry = entry.map_err(|_| io_failure())?;
        let Ok(name) = entry.file_name().to_str() else {
            continue;
        };
        if !is_unfinished(name) {
            continue;
        }
        let state = match child_file(folder, name)
            .and_then(|file| file.metadata().map_err(|_| io_failure()))
        {
            Ok(state) if state.is_file() => state,
            _ => continue,
        };
        let age = state
            .modified()
            .ok()
            .and_then(|then| now.duration_since(then).ok());
        if age.is_some_and(|age| age >= UNFINISHED_FOR) {
            match posix::unlinkat(folder, name, AtFlags::empty()) {
                Ok(()) => cleared += 1,
                Err(rustix::io::Errno::NOENT) => (),
                Err(_) => return Err(io_failure()),
            }
        }
    }
    Ok(cleared)
}
/// With less than this the archive is full. New photos then wait in their queue for room
/// instead of failing one after the other.
pub(super) const ROOM: u64 = 256 * 1024 * 1024;
/// The bytes of a file system and those that are free. A file system without a size of its own
/// says nothing about its room.
pub fn room(path: &Path) -> Result<Option<(u64, u64)>> {
    let space = posix::statvfs(path).map_err(|_| io_failure())?;
    let bytes = |blocks: u64| blocks.saturating_mul(space.f_frsize);
    Ok((space.f_blocks > 0).then(|| (bytes(space.f_blocks), bytes(space.f_bavail))))
}
pub(super) fn enough_room(room: Option<(u64, u64)>) -> bool {
    room.is_none_or(|(_, free)| free >= ROOM)
}
