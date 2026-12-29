//! Putting a file back where it can be found, when its move cannot be carried out.
use super::*;

/// A name for a file that goes back.
pub(super) struct Way {
    pub(super) at: FilePath,
    pub(super) aside: bool,
}
impl Way {
    /// The folder that receives the name.
    pub(super) fn parent(&self) -> &str {
        if self.aside {
            self.at.folder.rsplit_once('/').map_or("", |path| path.0)
        } else {
            &self.at.folder
        }
    }
}
/// Folders that refused the file on its way back, by name or in a new folder.
pub(super) type Refusals = Vec<(String, bool)>;

impl<F: ArchiveFiles, J: MoveJournal> Mover<F, J> {
    /// Gives the held file its name.
    pub(super) fn place(&self, slot: &Slot, inode: u64, way: &Way) -> Result<Linked> {
        if way.aside {
            return self.files.set_aside(slot, &way.at);
        }
        let linked = self.files.link(&slot.path(), &way.at)?;
        // The answer to a repeated request, or the work of an earlier claim.
        Ok(
            if linked == Linked::Taken && self.inode(&way.at)? == Some(inode) {
                Linked::Done
            } else {
                linked
            },
        )
    }
    /// The target in the spelling of its folder, when nothing holds the name.
    /// `moving` is the file itself, while it still has its old name.
    pub(super) async fn free(
        &self,
        order: &Order<J::Claim>,
        moving: Option<&FilePath>,
    ) -> Result<Option<FilePath>> {
        let wanted = &order.to;
        let (folder, entries) = match self.files.names(&wanted.folder)? {
            Folder::Open { folder, entries } => (folder, entries),
            Folder::Missing => (wanted.folder.clone(), Vec::new()),
            Folder::Blocked => return Ok(None),
        };
        let key = collision_key(&wanted.name);
        let own = moving.filter(|path| path.folder == folder);
        let at = FilePath {
            folder,
            name: wanted.name.clone(),
        };
        let held = NameUse {
            other_file: entries.iter().any(|entry| {
                collision_key(&entry.name) == key && own.is_none_or(|own| own.name != entry.name)
            }),
            other_place: self
                .journal
                .name_taken(&order.root, &at, Some(order.place))
                .await?,
            ..NameUse::default()
        };
        Ok((held.holder() == Holder::Nobody).then_some(at))
    }
    /// The old name, or the first free one beside it. When that folder cannot take a file
    /// any more, the top of the archive. When neither gives the file a second name, a new
    /// folder in one of them.
    pub(super) async fn way_back(
        &self,
        root: &str,
        place: i64,
        home: &FilePath,
        inode: u64,
        refused: &Refusals,
    ) -> Result<Way> {
        let folders = [home.folder.as_str(), ""];
        for (folder, aside) in folders
            .map(|folder| (folder, false))
            .into_iter()
            .chain(folders.map(|folder| (folder, true)))
        {
            let (folder, entries) = match self.files.names(folder) {
                Ok(Folder::Open { folder, entries }) => (folder, entries),
                Ok(Folder::Missing) => (folder.to_owned(), Vec::new()),
                Ok(Folder::Blocked) => continue,
                Err(error) if lasting(&error) => continue,
                Err(error) => return Err(error),
            };
            if refused.contains(&(folder.clone(), aside)) {
                continue;
            }
            let taken: HashSet<String> = entries.iter().map(|e| collision_key(&e.name)).collect();
            let stem = Path::new(&home.name).file_stem();
            let stem = stem.and_then(|stem| stem.to_str()).unwrap_or(&home.name);
            for number in 1 + u32::from(aside).. {
                let (name, at) = if aside {
                    let name = numbered(stem, number);
                    let parent = if folder.is_empty() { "" } else { "/" };
                    let at = FilePath {
                        folder: format!("{folder}{parent}{name}"),
                        name: home.name.clone(),
                    };
                    (name, at)
                } else {
                    let name = numbered(&home.name, number);
                    let at = FilePath {
                        folder: folder.clone(),
                        name: name.clone(),
                    };
                    (name, at)
                };
                // An earlier attempt can have given it this name already.
                let own = entries.iter().any(|e| e.name == name && e.inode == inode);
                let held = NameUse {
                    other_file: !own && taken.contains(&collision_key(&name)),
                    other_place: self.journal.name_taken(root, &at, Some(place)).await?,
                    ..NameUse::default()
                };
                if held.holder() == Holder::Nobody {
                    return Ok(Way { at, aside });
                }
            }
        }
        Err(Error::unavailable(
            "No folder takes the file back. It waits in the working folder.",
        ))
    }
    /// Files that no claim holds. They exist only when a claim lost its lease and still
    /// moved a file afterwards. One that cannot go back does not keep the others.
    pub(super) async fn return_strays(&self) -> Result<()> {
        let mut result = Ok(());
        // First what is packed in a folder, then everything.
        for unpack in [true, false] {
            for (operation, probe, slot, packed) in self.slots()? {
                if packed == unpack {
                    let done = self.finish_stray(operation, probe, &slot, packed).await;
                    result = result.and(done);
                }
            }
        }
        result
    }
    async fn finish_stray(
        &self,
        operation: Uuid,
        probe: bool,
        slot: &Slot,
        packed: bool,
    ) -> Result<()> {
        match self.journal.source(operation).await? {
            Source::Closed(_) if packed => self.files.unpack(slot),
            Source::Closed(_) if probe => self.files.drop_slot(slot),
            Source::Closed(source) => self.return_stray(slot, &source).await,
            Source::Busy => Ok(()),
            Source::Unknown => {
                let mut unknown = self.unknown.lock().unwrap_or_else(|e| e.into_inner());
                if unknown.insert(operation) {
                    tracing::warn!(event="move_without_intent",task_id=%operation,stage="archive_move","A file in the working folder has no intent.");
                }
                Ok(())
            }
        }
    }
    async fn return_stray(&self, slot: &Slot, source: &Closed) -> Result<()> {
        let Some(seen) = self.look(slot, &source.expected)? else {
            return Ok(());
        };
        // The photo belongs where the database has it, unless something is there, and
        // everything else where it was. A name beside that differs only in case was there
        // before.
        let mut exact = source.now.as_ref().filter(|_| seen.same);
        exact = exact.or(Some(&source.from));
        if let Some(at) = exact {
            match self.inode(at) {
                Ok(None) => (),
                Ok(Some(_)) => exact = None,
                // The folder does not let us in any more, see `way_back`.
                Err(error) if lasting(&error) => exact = None,
                Err(error) => return Err(error),
            }
        }
        let home = exact.unwrap_or(&source.from);
        let mut refused = Refusals::new();
        for _ in 0..ROUNDS {
            let way = if let Some(at) = exact.take().cloned() {
                Way { at, aside: false }
            } else {
                self.way_back(&source.root, source.place, home, seen.inode, &refused)
                    .await?
            };
            match self.place(slot, seen.inode, &way)? {
                Linked::Done => {
                    if !way.aside {
                        if self.inode(&way.at)? != Some(seen.inode) {
                            continue;
                        }
                        self.files.drop_slot(slot)?;
                    }
                    tracing::warn!(
                        event = "late_move_put_back",
                        stage = "archive_move",
                        "A file left by a late move was put back."
                    );
                    return Ok(());
                }
                Linked::Taken => (),
                Linked::Missing => return Ok(()),
                Linked::Refused => refused.push((way.parent().to_owned(), way.aside)),
            }
        }
        Err(changed())
    }
}
