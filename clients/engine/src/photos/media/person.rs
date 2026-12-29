//! The person check of one downloaded photo: when to try again, when a photo counts as
//! uncertain and when the detector itself is at fault.
use crate::{
    app::pipe::NativePipe,
    base::{
        error::{Error, Kind, LocalOperation, Result},
        hash::hash_bytes,
    },
    photos::media::{Fetched, analyze_original},
    server::lease::Lease,
};
use muselens_core::photos::media::{AnalysisPolicy, PersonFilter};
use serde_json::Value;

/// How often a check is tried before its failure counts.
const ATTEMPTS: u32 = 3;
/// A plain white picture that every working detector can judge.
const TEST_PICTURE: &[u8] = include_bytes!("../../../assets/person_check_test.png");

pub(crate) struct PersonCheck<'a> {
    pub pipe: &'a NativePipe,
    pub lease: &'a Lease,
    pub fetched: &'a Fetched,
    pub policy: &'a AnalysisPolicy,
    pub backoff: f64,
    pub max_backoff: f64,
}
impl PersonCheck<'_> {
    /// What the detector says about the photo. Only a policy that saves uncertain photos may
    /// return a failed check as an answer: the photo was read, and the detector worked for
    /// another picture right after every failure. A detector that failed there pauses the
    /// run, unless a later attempt gets an answer.
    pub async fn run(&self) -> Result<Value> {
        if self
            .policy
            .person_filter
            .as_ref()
            .is_none_or(|filter| filter.uncertain_threshold.is_none())
        {
            return self.ask().await;
        }
        let mut detector_worked = true;
        for attempt in 1.. {
            let answer = self.ask().await;
            match &answer {
                Ok(value) if !failed(value) => return answer,
                Ok(_) => {}
                Err(error) if error.kind == Kind::Analysis => {}
                Err(_) => return answer,
            }
            let works = self.detector_works().await?;
            detector_worked &= works;
            // Without an answer nothing proves that the photo can be read. It stays for later.
            if works && answer.is_err() {
                return answer;
            }
            if attempt == ATTEMPTS {
                if detector_worked {
                    return answer;
                }
                break;
            }
            self.lease
                .wait(crate::waiting::wake::retry_after(
                    self.backoff,
                    self.max_backoff,
                    attempt - 1,
                ))
                .await?;
        }
        Err(Error::person_check_unavailable())
    }
    async fn ask(&self) -> Result<Value> {
        self.fetched.verify()?;
        let value = analyze_original(
            self.pipe,
            &self.fetched.original().path,
            &self.fetched.mime,
            &self.fetched.identity,
            self.policy,
        )
        .await?;
        self.fetched.verify()?;
        self.lease.check().await?;
        Ok(value)
    }
    async fn detector_works(&self) -> Result<bool> {
        let picture = self.fetched.original().beside(TEST_PICTURE)?;
        // The limits of the job are about its photos. Only its device matters here.
        let policy = AnalysisPolicy::create_person_only(PersonFilter {
            device: self.policy.person_settings()?.device.clone(),
            ..PersonFilter::default()
        })
        .map_err(|error| Error::from(error).at_local_operation(LocalOperation::ImageAnalysis))?;
        let answer = analyze_original(
            self.pipe,
            &picture.path,
            "image/png",
            &hash_bytes(TEST_PICTURE)?,
            &policy,
        )
        .await;
        self.lease.check().await?;
        match answer {
            Ok(value) => Ok(!failed(&value)),
            Err(error) if error.kind == Kind::Analysis => Ok(false),
            Err(error) => Err(error),
        }
    }
}
fn failed(value: &Value) -> bool {
    value["analysis"]["had_error"] != false
}

#[cfg(all(test, unix))]
#[path = "person_tests.rs"]
mod tests;
