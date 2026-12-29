//! The files of open moves in the working folder.
use super::*;

/// A file in the working folder.
pub(super) struct Held {
    pub(super) inode: u64,
    pub(super) photo: bool,
    /// Whether it has the bytes of the photo.
    pub(super) same: bool,
    pub(super) readable: bool,
}

impl<F: ArchiveFiles, J: MoveJournal> Mover<F, J> {
    /// The private name goes only while the new one holds the same file.
    pub(super) fn drop_slot(&self, order: &Order<J::Claim>, target: &Target) -> Result<Next> {
        if let Some(slot) = self.slot_of(order.id, Some(target.inode))? {
            if self.inode(&target.at)? != Some(target.inode) {
                return Ok(Next::Step(Step::Link(target.clone())));
            }
            self.files.drop_slot(&slot)?;
        }
        Ok(Next::Close(
            target.problem,
            target.photo.then(|| target.at.clone()),
        ))
    }
    /// Deletes the held photo. It is read once more, because nothing brings it back. When it is
    /// not there, an earlier attempt deleted it and the answer was lost.
    pub(super) fn erase(&self, order: &Order<J::Claim>, inode: u64) -> Result<Next> {
        let gone = Next::Close(None, Some(order.from.clone()));
        let Some(slot) = self.slot_of(order.id, Some(inode))? else {
            return Ok(gone);
        };
        match self.look(&slot, &order.expected)? {
            None => Ok(gone),
            Some(seen) if seen.same && seen.inode == inode => {
                self.files.drop_slot(&slot)?;
                Ok(gone)
            }
            Some(seen) => Ok(Next::Step(Step::Take {
                at: order.from.clone(),
                problem: Some(if seen.readable {
                    Problem::OtherBytes
                } else {
                    Problem::Unreadable
                }),
                photo: Some(inode),
            })),
        }
    }
    /// Everything of ours in the working folder. The last value: packed in a folder.
    pub(super) fn slots(&self) -> Result<Vec<(Uuid, bool, Slot, bool)>> {
        let entries = match self.files.names(WORK_FOLDER)? {
            Folder::Open { entries, .. } => entries,
            Folder::Missing => Vec::new(),
            Folder::Blocked => return Err(Error::unavailable("The working folder is no folder.")),
        };
        let slots = entries.iter().filter_map(|entry| {
            let packed = entry.name.strip_suffix(FOLDER);
            let (id, probe, slot) = Slot::parse(packed.unwrap_or(&entry.name))?;
            Some((id, probe, slot, packed.is_some()))
        });
        Ok(slots.collect())
    }
    pub(super) fn held(&self, operation: Uuid) -> Result<Vec<Slot>> {
        loop {
            let mut slots = self.slots()?;
            slots.retain(|(id, probe, _, _)| *id == operation && !probe);
            let packed: Vec<_> = slots.iter().filter(|slot| slot.3).collect();
            if packed.is_empty() {
                let mut held: Vec<Slot> = slots.into_iter().map(|slot| slot.2).collect();
                held.sort_by(|a, b| a.name().cmp(b.name()));
                return Ok(held);
            }
            for (_, _, slot, _) in packed {
                self.files.unpack(slot)?;
            }
        }
    }
    /// The held file that is the photo, or the first one. More than one exists only after
    /// a late claim. The rest goes back when the intent is closed.
    pub(super) fn choose_held(
        &self,
        order: &Order<J::Claim>,
        known: Option<u64>,
    ) -> Result<Option<Held>> {
        let (mut photo, mut other) = (None, None);
        for slot in self.held(order.id)? {
            let Some(seen) = self.look(&slot, &order.expected)? else {
                continue;
            };
            let held = Held {
                inode: seen.inode,
                photo: seen.same || known == Some(seen.inode),
                same: seen.same,
                readable: seen.readable,
            };
            if known == Some(held.inode) {
                return Ok(Some(held));
            }
            if held.photo {
                photo.get_or_insert(held);
            } else {
                other.get_or_insert(held);
            }
        }
        Ok(photo.or(other))
    }
    /// The slot of the file that a step was written for. Others go back as strays.
    pub(super) fn slot_of(&self, operation: Uuid, inode: Option<u64>) -> Result<Option<Slot>> {
        for slot in self.held(operation)? {
            let seen = self.look(&slot, &nothing())?;
            if seen.is_some_and(|seen| Some(seen.inode) == inode) {
                return Ok(Some(slot));
            }
        }
        Ok(None)
    }
    /// Reads a held file. NFS can remember which file had the old name and show that one
    /// after the move, although the server moved another. Listing the folder corrects it.
    pub(super) fn look(&self, slot: &Slot, expected: &Expected) -> Result<Option<Checked>> {
        for _ in 0..3 {
            let listed = self.inode(&slot.path())?;
            let seen = self.files.check(&slot.path(), expected)?;
            if seen.map(|seen| seen.inode) == listed {
                return Ok(seen);
            }
        }
        Err(changed())
    }
    pub(super) fn inode(&self, at: &FilePath) -> Result<Option<u64>> {
        Ok(match self.files.names(&at.folder)? {
            Folder::Open { entries, .. } => entries
                .iter()
                .find(|entry| entry.name == at.name)
                .map(|entry| entry.inode),
            _ => None,
        })
    }
}
