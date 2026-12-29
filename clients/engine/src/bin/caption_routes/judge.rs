//! Whether somebody is in a photo. It is asked before any model sees the photo.
use super::*;
use muselens_client_engine::photos::detector::Detector;
use muselens_core::photos::media::{AnalysisPolicy, ByteIdentity, PersonFilter};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Verdict {
    /// Also when it is uncertain.
    pub person: bool,
    pub confidence: Option<f64>,
}
pub(crate) trait Judge {
    fn policy(&self) -> &str;
    async fn judge(&self, bytes: &[u8], identity: &ByteIdentity) -> Result<Verdict>;
}

/// The detector of the app on this computer.
pub(crate) struct PersonGate {
    policy: AnalysisPolicy,
    scratch: PathBuf,
    contents: PathBuf,
    _owner: NativeLock,
}
impl PersonGate {
    /// `line` is the score from which the owner keeps photos.
    pub fn new(dir: &Path, line: f64) -> Result<Self> {
        let directory = Directory::open(dir, false)?;
        directory.private()?;
        let owner = directory.open_file("person-check.lock".as_ref(), true, true)?;
        let owner = NativeLock::acquire(owner, Duration::ZERO)?;
        // This single scratch slot belongs only to the locked caption follower.
        let scratch = dir.join("person-check.part");
        if scratch.try_exists()? {
            bootstrap::remove_private(&scratch)?;
        }
        Ok(Self {
            // Uncertain photos are kept while collecting, so they get a caption here too.
            policy: AnalysisPolicy::create_with_uncertain(PersonFilter {
                uncertain_threshold: Some(line),
                ..PersonFilter::default()
            })?,
            scratch,
            contents: report::app_contents(dir),
            _owner: owner,
        })
    }
}
impl Judge for PersonGate {
    fn policy(&self) -> &str {
        &self.policy.policy_sha256
    }
    async fn judge(&self, bytes: &[u8], identity: &ByteIdentity) -> Result<Verdict> {
        let mime = muselens_caption_engine::image_mime(bytes).ok_or("format")?;
        bootstrap::atomic_private(&self.scratch, bytes, false)?;
        let judged = async {
            while Current::app_changes() {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            Detector::start(
                &self.contents.join(Current::PROCESSOR),
                &self.contents.join(Current::PROCESSING),
            )?
            .judge(&self.scratch, mime, identity, &self.policy)
            .await
        }
        .await;
        bootstrap::remove_private(&self.scratch)?;
        let judged = judged?;
        Ok(Verdict {
            person: judged.kept,
            confidence: judged.score,
        })
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "requires the installed Mac native processor"]
    async fn native_caption_person_filter() {
        let dir = tempfile::Builder::new()
            .prefix("muselens-caption-fixture-")
            .tempdir_in(std::env::var_os("HOME").unwrap())
            .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let gate = PersonGate::new(dir.path(), 0.291).unwrap();
        assert!(PersonGate::new(dir.path(), 0.291).is_err());
        let person = include_bytes!("../../../../shared/Tests/Fixtures/person-nasa.jpg");
        let object = include_bytes!("../../../../shared/Tests/Fixtures/object-fruits.jpg");
        let positive = hash_bytes(person).unwrap();
        assert!(gate.judge(person, &positive).await.unwrap().person);
        let nobody = gate
            .judge(object, &hash_bytes(object).unwrap())
            .await
            .unwrap();
        assert!(!nobody.person && nobody.confidence.is_some());
        assert!(gate.judge(object, &positive).await.is_err());
        assert!(!gate.scratch.exists());
    }
}
