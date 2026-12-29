//! The person detector of this computer as a program that judges one photo after another.
//! Whoever asks here gets the same answer that decides while collecting: the same program,
//! the same policy and the same checks of its report.
use crate::{
    base::{
        error::{Error, Kind, Result},
        strict_json,
    },
    photos::media::analysis_request,
    platform::{Current, Platform},
};
use muselens_core::photos::media::{
    AnalysisPolicy, ByteIdentity, ProcessingReport, retention_decision, verify_report,
};
use serde_json::{Value, json};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    time::timeout,
};
use uuid::Uuid;

const LARGEST: u64 = 1_048_576;
/// The detector is told a little less than what is waited for its answer.
const PATIENCE: Duration = Duration::from_secs(30);
const PATIENCE_TOLD: u64 = 25;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Judged {
    /// Whether the policy saves the photo.
    pub kept: bool,
    /// The strongest sign of a person in it.
    pub score: Option<f64>,
}

/// Ends with its owner: without an input it has nothing more to do.
pub struct Detector {
    _program: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    asked: u64,
}
impl Detector {
    pub fn start(program: &Path, resources: &Path) -> Result<Self> {
        let mut command = Command::new(program);
        Current::unseen(&mut command);
        let mut child = command
            .arg("--resources")
            .arg(resources)
            .kill_on_drop(true)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(crate::base::error::filesystem)?;
        let gone = || Error::new(Kind::Pipe);
        Ok(Self {
            input: child.stdin.take().ok_or_else(gone)?,
            output: BufReader::new(child.stdout.take().ok_or_else(gone)?),
            _program: child,
            asked: 0,
        })
    }

    /// `Kind::Analysis` says that this photo got no answer and the next one may. After any
    /// other error the program cannot be asked again.
    pub async fn judge(
        &mut self,
        path: &Path,
        mime: &str,
        identity: &ByteIdentity,
        policy: &AnalysisPolicy,
    ) -> Result<Judged> {
        let args = analysis_request(path, mime, identity, policy)?;
        let answer = timeout(PATIENCE, self.ask(args))
            .await
            .map_err(|_| Error::new(Kind::PipeTimeout))??;
        let answer = strict_json::parse(answer.as_bytes(), LARGEST as usize)?;
        let report: ProcessingReport = serde_json::from_value(json!({
            "report_id": Uuid::new_v4(),
            "byte_identity": identity,
            "metadata": answer["metadata"],
            "analysis": answer["analysis"],
        }))
        .map_err(crate::base::error::protocol)?;
        // A check that failed is no answer about this photo.
        if report.analysis.had_error {
            return Err(Error::new(Kind::Analysis));
        }
        verify_report(&report, policy, identity)?;
        let evidence = &report.analysis.evidence;
        if evidence["original_sha256"] != identity.sha256
            || evidence["original_byte_size"] != identity.byte_size
            || report.metadata.mime_type != mime
        {
            return Err(Error::new(Kind::Protocol));
        }
        let (kept, _) = retention_decision(&report.analysis, policy)?;
        Ok(Judged {
            kept,
            score: evidence["components"][0]["score"].as_f64(),
        })
    }

    async fn ask(&mut self, args: Value) -> Result<String> {
        let gone = |_| Error::new(Kind::Pipe);
        self.asked += 1;
        let request = json!({"v":1,"type":"request","id":self.asked,"generation":0,
            "op":"analyze_image","args":args,"timeout":PATIENCE_TOLD});
        self.input
            .write_all(format!("{request}\n").as_bytes())
            .await
            .map_err(gone)?;
        self.input.flush().await.map_err(gone)?;
        let mut line = Vec::new();
        (&mut self.output)
            .take(LARGEST)
            .read_until(b'\n', &mut line)
            .await
            .map_err(gone)?;
        if line.pop() != Some(b'\n') {
            return Err(Error::new(Kind::Pipe));
        }
        let frame = strict_json::parse(&line, LARGEST as usize)?;
        if frame["v"] != 1
            || frame["type"] != "response"
            || frame["generation"] != 0
            || frame["id"] != self.asked
        {
            return Err(Error::new(Kind::Protocol));
        }
        match (&frame["ok"], frame["result"].as_str()) {
            (Value::Bool(true), Some(result)) => Ok(result.to_owned()),
            (Value::Bool(false), None) => Err(Error::new(Kind::Analysis)),
            _ => Err(Error::new(Kind::Protocol)),
        }
    }
}
