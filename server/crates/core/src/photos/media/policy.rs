//! The rules by which a computer decides whether a person is in a photo.
use super::*;
use crate::base::refusals::Refusal;

const HISTORICAL_ANALYZER_VERSION: &str = "native-human-ensemble-v1";
const HISTORICAL_DECISION_POLICY_VERSION: &str = "native-conservative-corroboration-v1";
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HumanFilter {
    pub enabled: bool,
    pub uncertain_policy: String,
    pub person_threshold: f64,
    pub person_weak_threshold: f64,
    pub face_threshold: f64,
    pub face_weak_threshold: f64,
    pub palm_threshold: f64,
    pub palm_weak_threshold: f64,
    pub segmentation_threshold: f64,
    pub segmentation_weak_threshold: f64,
    pub max_decode_pixels: u64,
    pub device: String,
}
impl HumanFilter {
    pub fn validate(&self) -> Result<()> {
        if !["keep", "filter", "review"].contains(&self.uncertain_policy.as_str())
            || !["auto", "cpu"].contains(&self.device.as_str())
            || !(1..=1_000_000_000).contains(&self.max_decode_pixels)
        {
            return Err(Error::invalid("Invalid human-analysis policy."));
        }
        for (strong, weak) in [
            (self.person_threshold, self.person_weak_threshold),
            (self.face_threshold, self.face_weak_threshold),
            (self.palm_threshold, self.palm_weak_threshold),
            (
                self.segmentation_threshold,
                self.segmentation_weak_threshold,
            ),
        ] {
            if !(strong.is_finite()
                && weak.is_finite()
                && 0.0 < weak
                && weak < strong
                && strong <= 1.0)
            {
                return Err(Error::invalid("Invalid human-analysis threshold ordering."));
            }
        }
        Ok(())
    }
}
impl Default for HumanFilter {
    fn default() -> Self {
        Self {
            enabled: true,
            uncertain_policy: "keep".into(),
            person_threshold: 0.4,
            person_weak_threshold: 0.3,
            face_threshold: 0.7,
            face_weak_threshold: 0.5,
            palm_threshold: 0.65,
            palm_weak_threshold: 0.35,
            segmentation_threshold: 0.05,
            segmentation_weak_threshold: 0.025,
            max_decode_pixels: 80_000_000,
            device: "auto".into(),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersonFilter {
    /// Policy 2: from which score a photo is saved. Policy 3: from which score it certainly
    /// shows a person.
    pub confidence_threshold: f64,
    /// Policy 3 only: from which score a photo is saved. Below the other value it is saved
    /// as uncertain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncertain_threshold: Option<f64>,
    pub device: String,
    pub max_decode_pixels: u64,
}
impl Default for PersonFilter {
    fn default() -> Self {
        Self {
            confidence_threshold: 0.4,
            uncertain_threshold: None,
            device: "auto".into(),
            max_decode_pixels: 80_000_000,
        }
    }
}
impl PersonFilter {
    pub fn validate(&self) -> Result<()> {
        if !(self.confidence_threshold.is_finite()
            && 0.0 < self.confidence_threshold
            && self.confidence_threshold <= 1.0
            && self
                .uncertain_threshold
                .is_none_or(|lower| 0.0 < lower && lower < self.confidence_threshold)
            && ["auto", "cpu"].contains(&self.device.as_str())
            && (1..=MAX_PERSON_DECODE_PIXELS).contains(&self.max_decode_pixels))
        {
            return Err(Error::invalid("Person-analysis settings are invalid."));
        }
        Ok(())
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnalysisPolicy {
    pub contract_version: u32,
    pub policy_sha256: String,
    pub model_manifest_sha256: String,
    pub analyzer_version: String,
    pub decision_policy_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub human_filter: Option<HumanFilter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person_filter: Option<PersonFilter>,
}
impl AnalysisPolicy {
    pub fn create(human_filter: HumanFilter) -> Result<Self> {
        human_filter.validate()?;
        let mut result = Self {
            contract_version: 1,
            policy_sha256: String::new(),
            model_manifest_sha256: HISTORICAL_MODEL_MANIFEST.into(),
            analyzer_version: HISTORICAL_ANALYZER_VERSION.into(),
            decision_policy_version: HISTORICAL_DECISION_POLICY_VERSION.into(),
            human_filter: Some(human_filter),
            person_filter: None,
        };
        result.policy_sha256 = result.digest()?;
        Ok(result)
    }
    pub fn create_person_only(person_filter: PersonFilter) -> Result<Self> {
        if person_filter.uncertain_threshold.is_some() {
            return Err(Error::invalid(
                "Person-only analysis has one confidence value.",
            ));
        }
        Self::create_person(2, DECISION_POLICY_VERSION, person_filter)
    }
    /// Policy 3: also save photos that are uncertain. Active only after the owner chose the
    /// lower value.
    pub fn create_with_uncertain(person_filter: PersonFilter) -> Result<Self> {
        if person_filter.uncertain_threshold.is_none() {
            return Err(Error::invalid("The lower confidence value is required."));
        }
        Self::create_person(3, UNCERTAIN_DECISION_POLICY_VERSION, person_filter)
    }
    fn create_person(
        contract_version: u32,
        decision_policy_version: &str,
        person_filter: PersonFilter,
    ) -> Result<Self> {
        person_filter.validate()?;
        let mut result = Self {
            contract_version,
            policy_sha256: String::new(),
            model_manifest_sha256: APPROVED_MODEL_MANIFEST.into(),
            analyzer_version: ANALYZER_VERSION.into(),
            decision_policy_version: decision_policy_version.into(),
            human_filter: None,
            person_filter: Some(person_filter),
        };
        result.policy_sha256 = result.digest()?;
        Ok(result)
    }
    /// The settings of a policy whose reports the server accepts.
    pub fn person_settings(&self) -> Result<&PersonFilter> {
        self.validate_supported()?;
        self.person_filter
            .as_ref()
            .ok_or_else(|| Error::invalid("Person-analysis settings are required."))
    }
    pub fn max_decode_pixels(&self) -> u64 {
        self.person_filter
            .as_ref()
            .map(|filter| filter.max_decode_pixels)
            .or_else(|| {
                self.human_filter
                    .as_ref()
                    .map(|filter| filter.max_decode_pixels)
            })
            .unwrap_or(0)
    }
    pub fn analysis_enabled(&self) -> bool {
        self.contract_version >= 2
            || self
                .human_filter
                .as_ref()
                .is_some_and(|filter| filter.enabled)
    }
    pub fn historical_uncertain_policy(&self) -> &str {
        self.human_filter
            .as_ref()
            .map(|filter| filter.uncertain_policy.as_str())
            .unwrap_or("filter")
    }
    pub(super) fn digest(&self) -> Result<String> {
        let mut body = serde_json::to_value(self)
            .map_err(|_| Error::invalid("Policy is not serializable."))?;
        body.as_object_mut()
            .ok_or_else(|| Error::invalid("Invalid analysis policy."))?
            .remove("policy_sha256");
        canonical::sha256(&body)
    }
    pub fn validate(&self) -> Result<()> {
        match (
            self.contract_version,
            &self.human_filter,
            &self.person_filter,
        ) {
            (1, Some(filter), None) => filter.validate()?,
            (2, None, Some(filter)) if filter.uncertain_threshold.is_none() => {
                filter.validate()?;
            }
            (3, None, Some(filter)) if filter.uncertain_threshold.is_some() => {
                filter.validate()?;
            }
            _ => {
                return Err(Error::invalid(
                    "Analysis policy version and settings disagree.",
                ));
            }
        }
        if !digest(&self.policy_sha256, 64)
            || !digest(&self.model_manifest_sha256, 64)
            || !text(&self.analyzer_version, 256)
            || !text(&self.decision_policy_version, 256)
            || self.digest()? != self.policy_sha256
        {
            return Err(Error::invalid(
                "Analysis policy identity or digest is invalid.",
            ));
        }
        Ok(())
    }
    /// A policy that the shared detector carries out and whose reports the server takes. Which
    /// one is used is decided by the active configuration.
    pub fn validate_supported(&self) -> Result<()> {
        self.validate()?;
        if ![
            (2, DECISION_POLICY_VERSION),
            (3, UNCERTAIN_DECISION_POLICY_VERSION),
        ]
        .contains(&(self.contract_version, &self.decision_policy_version))
            || self.model_manifest_sha256 != APPROVED_MODEL_MANIFEST
            || self.analyzer_version != ANALYZER_VERSION
        {
            return Err(Error::refused(
                Refusal::DetectorDiffers,
                "Analysis policy is unsupported by the approved client provider.",
            ));
        }
        Ok(())
    }
}
