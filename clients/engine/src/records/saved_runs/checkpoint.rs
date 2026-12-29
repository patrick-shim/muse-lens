//! One kept file of a run, and its move from folder to folder that no crash can cut in two.
use super::*;

pub(super) struct Checkpoint {
    pub(super) file: File,
    pub(super) bytes: Vec<u8>,
    pub(super) state: State,
}
impl Checkpoint {
    pub(super) fn read(directory: &Directory, name: &OsStr) -> Result<Self> {
        let mut file = directory.open_file(name, false, true)?;
        let mut bytes = Vec::new();
        Read::by_ref(&mut file)
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(crate::base::error::filesystem)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(refused());
        }
        let state = parse_state(&bytes)?;
        let result = Self { file, bytes, state };
        result.verify(directory, name)?;
        Ok(result)
    }
    pub(super) fn verify(&self, directory: &Directory, name: &OsStr) -> Result<()> {
        directory.private()?;
        if !directory.binds(name, &self.file, true)?
            || FileStamp::of(&self.file)?.length() != self.bytes.len() as u64
        {
            return Err(refused());
        }
        let mut file = &self.file;
        file.seek(SeekFrom::Start(0))
            .map_err(crate::base::error::filesystem)?;
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(crate::base::error::filesystem)?;
        if bytes != self.bytes {
            return Err(refused());
        }
        directory.private()
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum MoveStage {
    BeforeRename,
    AfterRename,
    AfterDestinationSync,
}
pub(super) fn relocate(
    source: &Directory,
    source_name: &OsStr,
    destination: &Directory,
    destination_name: &OsStr,
    checkpoint: Checkpoint,
    mut fault: impl FnMut(MoveStage) -> Result<()>,
) -> Result<()> {
    checkpoint.verify(source, source_name)?;
    destination.private()?;
    checkpoint
        .file
        .sync_all()
        .map_err(crate::base::error::filesystem)?;
    fault(MoveStage::BeforeRename)?;
    checkpoint.verify(source, source_name)?;
    destination.private()?;
    source.rename_file(
        source_name,
        &checkpoint.file,
        destination,
        destination_name,
        false,
    )?;
    fault(MoveStage::AfterRename)?;
    checkpoint.verify(destination, destination_name)?;
    if source.exists(source_name)? {
        return Err(refused());
    }
    destination.sync()?;
    fault(MoveStage::AfterDestinationSync)?;
    source.sync()?;
    checkpoint.verify(destination, destination_name)?;
    source.private()
}
