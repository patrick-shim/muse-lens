//! Whether somebody is in a photo. It is asked before any model sees the photo.
use super::*;
use scrapper_core::{
    configuration::OWNER_UNCERTAIN_THRESHOLD,
    media::{AnalysisPolicy, ByteIdentity, PersonFilter, ProcessingReport},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    time::timeout,
};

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

/// The detector of the app on this Mac.
pub(crate) struct PersonGate {
    policy: AnalysisPolicy,
    scratch: PathBuf,
    contents: PathBuf,
    _owner: NativeLock,
}
impl PersonGate {
    pub fn new(dir: &Path) -> Result<Self> {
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
                uncertain_threshold: Some(OWNER_UNCERTAIN_THRESHOLD),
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
        let mime = scrapper_client_engine::captions::image_mime(bytes).ok_or("format")?;
        let args = scrapper_client_engine::media::analysis_request(
            &self.scratch,
            mime,
            identity,
            &self.policy,
        )?;
        let contents = &self.contents;
        let request = json!({"v":1,"type":"request","id":1,"generation":0,"op":"analyze_image","args":args,"timeout":25});
        let analyze = async {
            let mut child = Command::new(contents.join("Helpers/muselens-processor"))
                .arg("--resources")
                .arg(contents.join("Resources/processing"))
                .kill_on_drop(true)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?;
            let mut input = child.stdin.take().ok_or("input")?;
            input.write_all(request.to_string().as_bytes()).await?;
            input.write_all(b"\n").await?;
            drop(input);
            let mut raw = Vec::new();
            child
                .stdout
                .take()
                .ok_or("reply")?
                .take(1048577)
                .read_to_end(&mut raw)
                .await?;
            if raw.len() > 1048576 || !child.wait().await?.success() {
                return Err("processor".into());
            }
            let frame = scrapper_client_engine::strict_json::parse(&raw, 1048576)?;
            if frame["v"] != 1
                || frame["generation"] != 0
                || frame["type"] != "response"
                || frame["id"] != 1
                || frame["ok"] != true
            {
                return Err("response".into());
            }
            let result = scrapper_client_engine::strict_json::parse(
                frame["result"].as_str().ok_or("result")?.as_bytes(),
                1048576,
            )?;
            let report: ProcessingReport = serde_json::from_value(
                json!({"report_id":Uuid::new_v4(),"byte_identity":identity,"metadata":result["metadata"],"analysis":result["analysis"]}),
            )?;
            scrapper_core::media::verify_report(&report, &self.policy, identity)?;
            if report.analysis.evidence["original_sha256"] != identity.sha256
                || report.analysis.evidence["original_byte_size"] != identity.byte_size
                || report.metadata.mime_type != mime
            {
                return Err("identity".into());
            }
            // A check that failed is no answer about this photo.
            if report.analysis.had_error {
                return Err("detector".into());
            }
            let (person, _) =
                scrapper_core::media::retention_decision(&report.analysis, &self.policy)?;
            Ok::<_, Box<dyn std::error::Error>>(Verdict {
                person,
                confidence: report.analysis.evidence["components"][0]["score"].as_f64(),
            })
        };
        bootstrap::atomic_private(&self.scratch, bytes, false)?;
        let result = timeout(Duration::from_secs(30), analyze).await;
        bootstrap::remove_private(&self.scratch)?;
        result?
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "requires the installed Mac native processor"]
    async fn native_caption_person_filter() {
        let dir = tempfile::Builder::new()
            .prefix("scrapper-caption-fixture-")
            .tempdir_in(std::env::var_os("HOME").unwrap())
            .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let gate = PersonGate::new(dir.path()).unwrap();
        assert!(PersonGate::new(dir.path()).is_err());
        let person = include_bytes!("../../../../scrapper-mac/Tests/Fixtures/person-nasa.jpg");
        let object = include_bytes!("../../../../scrapper-mac/Tests/Fixtures/object-fruits.jpg");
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
