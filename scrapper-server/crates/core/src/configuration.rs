//! Exact full configuration and profile overrides, validated before persistence.
use crate::{
    Error, Result, canonical,
    media::{AnalysisPolicy, HumanFilter, PersonFilter},
};
use chrono::NaiveDate;
use chrono_tz::Tz;
use serde::Serialize;
use serde_json::{Map, Value, json};

pub const CONFIGURATION_VERSION: u64 = 4;
/// Also has the lower value of policy 3, which saves uncertain photos. The owner chooses it,
/// so there is no default document with this version.
pub const UNCERTAIN_CONFIGURATION_VERSION: u64 = 5;
/// What the owner chose on their own photos, together with 0.4 as the upper value.
pub const OWNER_UNCERTAIN_THRESHOLD: f64 = 0.291;
const DEFAULT_DOCUMENT: &str = include_str!("../data/default_configuration.json");

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(transparent)]
pub struct ValidatedConfiguration(Value);
impl ValidatedConfiguration {
    pub fn new(document: Value) -> Result<Self> {
        validate_configuration_document(&document)?;
        Ok(Self(document))
    }
    pub fn as_value(&self) -> &Value {
        &self.0
    }
    pub fn into_value(self) -> Value {
        self.0
    }
    pub fn merge(&self, overrides: &Value) -> Result<Self> {
        validate_overrides_for_version(overrides, self.0["config_version"].as_u64().unwrap_or(0))?;
        let mut value = self.0.clone();
        merge_objects(&mut value, overrides);
        Self::new(value)
    }
    pub fn analysis_policy(&self) -> Result<AnalysisPolicy> {
        if self.0["config_version"] == 3 {
            let human: HumanFilter = serde_json::from_value(self.0["human_filter"].clone())
                .map_err(|_| Error::invalid("The historical human-analysis policy is invalid."))?;
            AnalysisPolicy::create(human)
        } else {
            let person: PersonFilter = serde_json::from_value(self.0["person_filter"].clone())
                .map_err(|_| Error::invalid("The person-analysis policy is invalid."))?;
            if self.0["config_version"] == UNCERTAIN_CONFIGURATION_VERSION {
                AnalysisPolicy::create_with_uncertain(person)
            } else {
                AnalysisPolicy::create_person_only(person)
            }
        }
    }
    /// One of the two versions that new work may use.
    pub fn is_current(&self) -> bool {
        self.0["config_version"] == CONFIGURATION_VERSION
            || self.0["config_version"] == UNCERTAIN_CONFIGURATION_VERSION
    }
    /// The same settings, but photos from this value on are saved as uncertain.
    pub fn saving_uncertain_photos(&self, lower: f64) -> Result<Self> {
        if !self.is_current() {
            return Err(Error::conflict(
                "Activate the current person-only configuration first.",
            ));
        }
        let mut document = self.0.clone();
        document["config_version"] = json!(UNCERTAIN_CONFIGURATION_VERSION);
        document["person_filter"]["uncertain_threshold"] = json!(lower);
        Self::new(document)
    }
    /// The same settings, but only photos with somebody in them for sure are saved.
    pub fn saving_sure_photos(&self) -> Result<Self> {
        if !self.is_current() {
            return Err(Error::conflict(
                "Activate the current person-only configuration first.",
            ));
        }
        let mut document = self.0.clone();
        document["config_version"] = json!(CONFIGURATION_VERSION);
        if let Some(filter) = document["person_filter"].as_object_mut() {
            filter.remove("uncertain_threshold");
        }
        Self::new(document)
    }
    /// From which score a photo is saved, and from which it is sure that somebody is in it.
    pub fn person_scores(&self) -> (Option<f64>, Option<f64>) {
        let filter = &self.0["person_filter"];
        (
            filter["uncertain_threshold"].as_f64(),
            filter["confidence_threshold"].as_f64(),
        )
    }
    pub fn upgrade_person_processing(&self) -> Result<Self> {
        if self.0["config_version"] != 3 {
            return Ok(self.clone());
        }
        let historical = self.analysis_policy()?;
        let old = historical
            .human_filter
            .as_ref()
            .ok_or_else(|| Error::invalid("Historical analysis settings are missing."))?;
        let person = PersonFilter {
            device: old.device.clone(),
            max_decode_pixels: old
                .max_decode_pixels
                .min(crate::media::MAX_PERSON_DECODE_PIXELS),
            ..PersonFilter::default()
        };
        let mut document = self.0.clone();
        let object = document
            .as_object_mut()
            .ok_or_else(|| Error::invalid("Configuration must be an object."))?;
        object.remove("human_filter");
        object.insert("config_version".into(), json!(4));
        object.insert(
            "person_filter".into(),
            serde_json::to_value(person)
                .map_err(|_| Error::internal("Person settings cannot be encoded."))?,
        );
        Self::new(document)
    }
    pub fn agent_document(&self, browser: Option<&str>) -> Result<Value> {
        let mut document = Map::new();
        document.insert("agent_config_version".into(), json!(2));
        document.insert("run".into(),json!({"scan_post_limit":self.0["run"]["scan_post_limit"],"rescan":self.0["run"]["rescan"]}));
        for section in [
            "browser",
            "browsing",
            "timeouts",
            "retries",
            "limits",
            "incremental_sync",
            "restrictions",
            "logging",
            "upload",
        ] {
            document.insert(section.into(), self.0[section].clone());
        }
        document.insert(
            "processing".into(),
            serde_json::to_value(self.analysis_policy()?)
                .map_err(|_| Error::internal("The approved policy could not be projected."))?,
        );
        if let Some(browser) = browser {
            if !["webkit", "edge", "chrome"].contains(&browser) {
                return Err(Error::invalid("The resolved client browser is invalid."));
            }
            document.insert("browser".into(), json!({"provider":browser}));
        }
        Ok(Value::Object(document))
    }
    pub fn agent_envelope(&self, revision_id: i64, browser: Option<&str>) -> Result<Value> {
        let document = self.agent_document(browser)?;
        Ok(
            json!({"revision_id":revision_id,"schema":"instagram-agent-config","version":2,"sha256":canonical::sha256(&document)?,"document":document}),
        )
    }
}
pub fn default_configuration() -> Result<ValidatedConfiguration> {
    ValidatedConfiguration::new(
        serde_json::from_str(DEFAULT_DOCUMENT)
            .map_err(|_| Error::internal("Compiled default configuration is invalid."))?,
    )
}
#[derive(Clone, Copy)]
enum Rule {
    Bool,
    Integer(u64, u64),
    Number(f64, f64, bool),
    Choice(&'static [&'static str]),
    Date,
    Timezone,
    Mimes,
}
use Rule::{Bool, Choice, Date, Integer, Mimes, Number, Timezone};
fn section_rules(section: &str) -> Option<&'static [(&'static str, Rule)]> {
    Some(match section {
        "run" => &[
            ("post_limit", Integer(0, 1_000_000)),
            ("scan_post_limit", Integer(0, 1_000_000)),
            ("rescan", Bool),
        ],
        "selection" => &[("date_from", Date), ("date_to", Date)],
        "publication" => &[("calendar_timezone", Timezone)],
        "browser" => &[("provider", Choice(&["auto", "webkit", "edge", "chrome"]))],
        "browsing" => &[
            ("rhythm", Choice(&["steady", "varied", "relaxed"])),
            ("speed", Number(0.25, 3.0, false)),
            ("variation_fraction", Number(0.0, 0.5, false)),
            ("navigation_delay_seconds", Number(0.0, 600.0, true)),
            ("scroll_delay_seconds", Number(0.0, 600.0, true)),
            ("post_delay_seconds", Number(0.0, 600.0, true)),
            ("carousel_delay_seconds", Number(0.0, 600.0, true)),
        ],
        "timeouts" => &[
            ("automation_seconds", Number(0.0, 600.0, true)),
            ("navigation_seconds", Number(0.0, 3600.0, true)),
            ("media_seconds", Number(0.0, 3600.0, true)),
            ("download_seconds", Number(0.0, 3600.0, true)),
            ("poll_seconds", Number(0.0, 60.0, true)),
        ],
        "retries" => &[
            ("navigation", Integer(0, 10)),
            ("media", Integer(0, 10)),
            ("download", Integer(0, 10)),
            ("max_consecutive_post_failures", Integer(1, 100)),
            ("backoff_seconds", Number(0.0, 3600.0, false)),
            ("max_backoff_seconds", Number(0.0, 86400.0, false)),
        ],
        "limits" => &[
            ("max_scrolls", Integer(1, 100000)),
            ("max_carousel_slides", Integer(1, 10000)),
            ("scan_idle_checks", Integer(1, 1000)),
            ("progress_every_scrolls", Integer(1, 10000)),
        ],
        "incremental_sync" => &[
            ("minimum_links", Integer(1, 10000)),
            ("anchor_window", Integer(1, 10000)),
            ("anchor_quorum", Integer(1, 10000)),
            ("known_tail", Integer(1, 10000)),
            ("stability_checks", Integer(1, 10)),
        ],
        "restrictions" => &[
            ("action", Choice(&["stop", "pause"])),
            ("pause_seconds", Number(0.0, 86400.0, false)),
            ("max_pauses", Integer(0, 100)),
        ],
        "human_filter" => &[
            ("enabled", Bool),
            ("uncertain_policy", Choice(&["keep", "filter", "review"])),
            ("person_threshold", Number(0.0, 1.0, false)),
            ("person_weak_threshold", Number(0.0, 1.0, false)),
            ("face_threshold", Number(0.0, 1.0, false)),
            ("face_weak_threshold", Number(0.0, 1.0, false)),
            ("palm_threshold", Number(0.0, 1.0, false)),
            ("palm_weak_threshold", Number(0.0, 1.0, false)),
            ("segmentation_threshold", Number(0.0, 1.0, false)),
            ("segmentation_weak_threshold", Number(0.0, 1.0, false)),
            ("max_decode_pixels", Integer(1, 1_000_000_000)),
            ("device", Choice(&["auto", "cpu"])),
        ],
        "person_filter" => &[
            ("confidence_threshold", Number(0.0, 1.0, true)),
            ("device", Choice(&["auto", "cpu"])),
            (
                "max_decode_pixels",
                Integer(1, crate::media::MAX_PERSON_DECODE_PIXELS),
            ),
        ],
        UNCERTAIN_PERSON_FILTER => &[
            ("confidence_threshold", Number(0.0, 1.0, true)),
            ("uncertain_threshold", Number(0.0, 1.0, true)),
            ("device", Choice(&["auto", "cpu"])),
            (
                "max_decode_pixels",
                Integer(1, crate::media::MAX_PERSON_DECODE_PIXELS),
            ),
        ],
        "logging" => &[("level", Choice(&["DEBUG", "INFO", "WARNING", "ERROR"]))],
        "processing" => &[("execution_contract", Choice(&["client_analysis_v1"]))],
        "upload" => &[
            ("max_bytes", Integer(1_048_576, 52_428_800)),
            ("accepted_content_types", Mimes),
            ("max_in_flight", Integer(1, 1)),
        ],
        _ => return None,
    })
}
/// The rules of `person_filter` with the lower value.
const UNCERTAIN_PERSON_FILTER: &str = "person_filter with uncertain_threshold";
fn rules_name(name: &str, version: u64) -> &str {
    if name == "person_filter" && version == UNCERTAIN_CONFIGURATION_VERSION {
        UNCERTAIN_PERSON_FILTER
    } else {
        name
    }
}
const SECTIONS: &[&str] = &[
    "run",
    "selection",
    "publication",
    "browser",
    "browsing",
    "timeouts",
    "retries",
    "limits",
    "incremental_sync",
    "restrictions",
    "person_filter",
    "logging",
    "processing",
    "upload",
];
fn check(value: &Value, rule: Rule) -> bool {
    match rule {
        Bool => value.is_boolean(),
        Integer(min, max) => value.as_u64().is_some_and(|n| (min..=max).contains(&n)),
        Number(min, max, exclusive) => value.as_f64().is_some_and(|n| {
            n.is_finite() && n <= max && if exclusive { n > min } else { n >= min }
        }),
        Choice(values) => value.as_str().is_some_and(|v| values.contains(&v)),
        Date => {
            value.is_null()
                || value.as_str().is_some_and(|v| {
                    v.len() == 10 && NaiveDate::parse_from_str(v, "%Y-%m-%d").is_ok()
                })
        }
        Timezone => value
            .as_str()
            .is_some_and(|v| !v.is_empty() && v.len() <= 255 && v.parse::<Tz>().is_ok()),
        Mimes => value.as_array().is_some_and(|items| {
            !items.is_empty()
                && items.iter().all(|v| {
                    v.as_str().is_some_and(|m| {
                        [
                            "image/jpeg",
                            "image/png",
                            "image/webp",
                            "image/avif",
                            "image/heic",
                            "image/heif",
                        ]
                        .contains(&m)
                    })
                })
                && items
                    .iter()
                    .enumerate()
                    .all(|(i, v)| !items[..i].contains(v))
        }),
    }
}
fn section(section: &str, value: &Value, complete: bool) -> Result<()> {
    let object = value
        .as_object()
        .ok_or_else(|| Error::invalid("A configuration section must be an object."))?;
    let rules = section_rules(section)
        .ok_or_else(|| Error::invalid("An unknown configuration section is forbidden."))?;
    if object
        .keys()
        .any(|k| !rules.iter().any(|(known, _)| k == known))
        || (complete && rules.iter().any(|(key, _)| !object.contains_key(*key)))
        || object.iter().any(|(key, value)| {
            rules
                .iter()
                .find(|(k, _)| *k == key)
                .is_none_or(|(_, rule)| !check(value, *rule))
        })
    {
        return Err(Error::invalid(
            "A configuration section contains missing, unknown or invalid values.",
        ));
    }
    Ok(())
}
pub fn validate_configuration_document(document: &Value) -> Result<()> {
    let object = document
        .as_object()
        .ok_or_else(|| Error::invalid("Configuration must be an object."))?;
    let version = object
        .get("config_version")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let sections: Vec<&str> = SECTIONS
        .iter()
        .map(|name| {
            if version == 3 && *name == "person_filter" {
                "human_filter"
            } else {
                *name
            }
        })
        .collect();
    if object.len() != sections.len() + 1
        || ![3, CONFIGURATION_VERSION, UNCERTAIN_CONFIGURATION_VERSION].contains(&version)
        || object
            .keys()
            .any(|key| key != "config_version" && !sections.contains(&key.as_str()))
    {
        return Err(Error::invalid(
            "Configuration version and exact section inventory are required.",
        ));
    }
    for key in sections {
        section(rules_name(key, version), &document[key], true)?;
    }
    if version == 3 {
        let human: HumanFilter = serde_json::from_value(document["human_filter"].clone())
            .map_err(|_| Error::invalid("Historical human-analysis policy is invalid."))?;
        human.validate()?;
    } else {
        let person: PersonFilter = serde_json::from_value(document["person_filter"].clone())
            .map_err(|_| Error::invalid("Person-analysis policy is invalid."))?;
        person.validate()?;
    }
    let number = |section: &str, key: &str| document[section][key].as_f64().unwrap_or_default();
    if number("retries", "max_backoff_seconds") < number("retries", "backoff_seconds")
        || number("incremental_sync", "anchor_quorum") > number("incremental_sync", "anchor_window")
        || number("incremental_sync", "known_tail") > number("incremental_sync", "minimum_links")
        || number("timeouts", "poll_seconds")
            >= number("timeouts", "navigation_seconds").min(number("timeouts", "media_seconds"))
    {
        return Err(Error::invalid("Configuration cross-field bounds disagree."));
    }
    let from = &document["selection"]["date_from"];
    let to = &document["selection"]["date_to"];
    if from.is_null() != to.is_null() || (from.as_str().is_some() && from.as_str() > to.as_str()) {
        return Err(Error::invalid("Configuration date window is inconsistent."));
    }
    if canonical::to_string(document)?.len() > 256 * 1024 {
        return Err(Error::invalid(
            "Configuration exceeds its encoded size limit.",
        ));
    }
    Ok(())
}
pub fn validate_profile_overrides(overrides: &Value) -> Result<()> {
    validate_overrides_for_version(overrides, CONFIGURATION_VERSION)
}
fn validate_overrides_for_version(overrides: &Value, version: u64) -> Result<()> {
    let object = overrides
        .as_object()
        .ok_or_else(|| Error::invalid("Profile overrides must be an object."))?;
    for (name, value) in object {
        let processing_section = if version == 3 {
            "human_filter"
        } else {
            "person_filter"
        };
        if name == "browser"
            || !(SECTIONS.contains(&name.as_str()) && name != "person_filter"
                || name == processing_section)
        {
            return Err(Error::invalid(
                "Profile overrides cannot change version or browser and must use current sections.",
            ));
        }
        section(rules_name(name, version), value, false)?;
    }
    Ok(())
}
pub fn upgrade_profile_overrides(overrides: &Value) -> Result<Value> {
    let mut value = overrides.clone();
    let object = value
        .as_object_mut()
        .ok_or_else(|| Error::invalid("Profile overrides must be an object."))?;
    if let Some(historical) = object.remove("human_filter") {
        if object.contains_key("person_filter") {
            return Err(Error::conflict(
                "Profile has conflicting processing overrides.",
            ));
        }
        section("human_filter", &historical, false)?;
        let mut person = Map::new();
        for key in ["device", "max_decode_pixels"] {
            if let Some(value) = historical.get(key) {
                person.insert(
                    key.into(),
                    if key == "max_decode_pixels" {
                        json!(
                            value
                                .as_u64()
                                .unwrap_or(0)
                                .min(crate::media::MAX_PERSON_DECODE_PIXELS)
                        )
                    } else {
                        value.clone()
                    },
                );
            }
        }
        if !person.is_empty() {
            object.insert("person_filter".into(), Value::Object(person));
        }
    }
    validate_profile_overrides(&value)?;
    Ok(value)
}
fn merge_objects(target: &mut Value, source: &Value) {
    if let (Some(left), Some(right)) = (target.as_object_mut(), source.as_object()) {
        for (key, value) in right {
            if value.is_object() && left.get(key).is_some_and(Value::is_object) {
                if let Some(entry) = left.get_mut(key) {
                    merge_objects(entry, value);
                }
            } else {
                left.insert(key.clone(), value.clone());
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_and_creation_policy_are_valid() {
        let config = default_configuration().expect("defaults");
        assert!(
            config
                .analysis_policy()
                .expect("policy")
                .person_filter
                .is_some()
        );
        let overridden = config
            .merge(&json!({"person_filter":{"device":"cpu"}}))
            .expect("override");
        assert_eq!(
            overridden
                .analysis_policy()
                .expect("policy")
                .person_filter
                .unwrap()
                .device,
            "cpu"
        );
    }
    #[test]
    fn only_the_newest_version_has_the_lower_value_for_uncertain_photos() {
        let base = default_configuration().unwrap();
        let mut next = base.as_value().clone();
        next["config_version"] = json!(UNCERTAIN_CONFIGURATION_VERSION);
        // The value has no default. The owner chooses it.
        assert!(ValidatedConfiguration::new(next.clone()).is_err());
        next["person_filter"]["uncertain_threshold"] = json!(0.2);
        let config = ValidatedConfiguration::new(next.clone()).unwrap();
        let policy = config.analysis_policy().unwrap();
        assert_eq!(policy.contract_version, 3);
        assert_eq!(
            config.upgrade_person_processing().unwrap().as_value(),
            &next
        );
        let lower = json!({"person_filter":{"uncertain_threshold":0.1}});
        assert!(config.merge(&lower).is_ok());
        assert!(base.merge(&lower).is_err());
        // Not above the other value, and not in the older version.
        assert!(
            config
                .merge(&json!({"person_filter":{"uncertain_threshold":0.5}}))
                .is_err()
        );
        next["config_version"] = json!(CONFIGURATION_VERSION);
        assert!(ValidatedConfiguration::new(next).is_err());
    }
    #[test]
    fn the_lower_value_is_added_and_changed_without_touching_anything_else() {
        let base = default_configuration().unwrap();
        let config = base.saving_uncertain_photos(0.291).unwrap();
        assert!(base.is_current() && config.is_current());
        let mut expected = base.as_value().clone();
        expected["config_version"] = json!(5);
        expected["person_filter"]["uncertain_threshold"] = json!(0.291);
        assert_eq!(config.as_value(), &expected);
        let changed = config.saving_uncertain_photos(0.3).unwrap();
        expected["person_filter"]["uncertain_threshold"] = json!(0.3);
        assert_eq!(changed.as_value(), &expected);
        assert_eq!(changed.saving_sure_photos().unwrap(), base);
        assert_eq!(config.person_scores(), (Some(0.291), Some(0.4)));
        assert_eq!(base.person_scores(), (None, Some(0.4)));
        for wrong in [0.0, 0.4, 0.5, f64::NAN] {
            assert!(base.saving_uncertain_photos(wrong).is_err(), "{wrong}");
        }
        let mut old = base.into_value();
        old.as_object_mut().unwrap().remove("person_filter");
        old["config_version"] = json!(3);
        old["human_filter"] = serde_json::to_value(HumanFilter::default()).unwrap();
        let old = ValidatedConfiguration::new(old).unwrap();
        assert!(!old.is_current());
        assert!(old.saving_uncertain_photos(0.291).is_err());
    }
    #[test]
    fn strict_unknown_version_and_cross_fields_are_rejected() {
        let base = default_configuration().expect("defaults").into_value();
        for invalid in [json!({"config_version":true}), json!({"history":{}})] {
            assert!(ValidatedConfiguration::new(invalid).is_err());
        }
        let mut changed = base;
        changed["timeouts"]["poll_seconds"] = json!(50.0);
        assert!(ValidatedConfiguration::new(changed).is_err());
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PostSelection {
    Process,
    OutsideWindow,
    DeferredLimit,
}
impl PostSelection {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Process => "process",
            Self::OutsideWindow => "outside_window",
            Self::DeferredLimit => "deferred_limit",
        }
    }
}
impl ValidatedConfiguration {
    pub fn publication_date(&self, timestamp: &chrono::DateTime<chrono::Utc>) -> Result<NaiveDate> {
        let name = self.0["publication"]["calendar_timezone"]
            .as_str()
            .ok_or_else(|| Error::internal("Validated publication timezone is unavailable."))?;
        let timezone = name
            .parse::<Tz>()
            .map_err(|_| Error::internal("Validated publication timezone is invalid."))?;
        Ok(timestamp.with_timezone(&timezone).date_naive())
    }
    pub fn select_post(&self, date: NaiveDate, selected: i64) -> PostSelection {
        let date = date.format("%Y-%m-%d").to_string();
        let from = self.0["selection"]["date_from"].as_str();
        let to = self.0["selection"]["date_to"].as_str();
        if from.is_some_and(|from| date.as_str() < from) || to.is_some_and(|to| date.as_str() > to)
        {
            return PostSelection::OutsideWindow;
        }
        let limit = self.0["run"]["post_limit"].as_i64().unwrap_or_default();
        if limit > 0 && selected >= limit {
            PostSelection::DeferredLimit
        } else {
            PostSelection::Process
        }
    }
}

#[cfg(test)]
mod person_upgrade_tests {
    use super::*;
    #[test]
    fn person_upgrade_preserves_nonprocessing_configuration_and_old_evidence() {
        let mut old = default_configuration().unwrap().into_value();
        old.as_object_mut().unwrap().remove("person_filter");
        old["config_version"] = json!(3);
        old["human_filter"] = serde_json::to_value(HumanFilter {
            device: "cpu".into(),
            ..HumanFilter::default()
        })
        .unwrap();
        old["browsing"]["speed"] = json!(1.75);
        let historical = ValidatedConfiguration::new(old.clone()).unwrap();
        let next = historical.upgrade_person_processing().unwrap();
        assert_eq!(historical.as_value(), &old);
        let mut expected = old;
        expected.as_object_mut().unwrap().remove("human_filter");
        expected["config_version"] = json!(4);
        expected["person_filter"] =
            json!({"confidence_threshold":0.4,"device":"cpu","max_decode_pixels":80000000});
        assert_eq!(next.as_value(), &expected);
        assert_eq!(next.analysis_policy().unwrap().contract_version, 2);
        assert!(
            next.merge(&json!({"human_filter":{"enabled":false}}))
                .is_err()
        );
    }
}

#[cfg(test)]
mod person_pixel_boundary_tests {
    use super::*;
    #[test]
    fn current_pixel_bound_matches_decoder_and_historical_conversion_is_clamped() {
        let max = crate::media::MAX_PERSON_DECODE_PIXELS;
        assert!(
            PersonFilter {
                max_decode_pixels: max,
                ..PersonFilter::default()
            }
            .validate()
            .is_ok()
        );
        assert!(
            PersonFilter {
                max_decode_pixels: max + 1,
                ..PersonFilter::default()
            }
            .validate()
            .is_err()
        );
        let mut old = default_configuration().unwrap().into_value();
        old.as_object_mut().unwrap().remove("person_filter");
        old["config_version"] = json!(3);
        old["human_filter"] = serde_json::to_value(HumanFilter {
            max_decode_pixels: 1_000_000_000,
            ..HumanFilter::default()
        })
        .unwrap();
        let historical = ValidatedConfiguration::new(old).unwrap();
        historical.analysis_policy().unwrap().validate().unwrap();
        assert_eq!(
            historical.upgrade_person_processing().unwrap().as_value()["person_filter"]["max_decode_pixels"],
            max
        );
        assert_eq!(
            upgrade_profile_overrides(&json!({"human_filter":{"max_decode_pixels":1_000_000_000}}))
                .unwrap(),
            json!({"person_filter":{"max_decode_pixels":max}})
        );
        assert!(
            default_configuration()
                .unwrap()
                .merge(&json!({"person_filter":{"max_decode_pixels":max+1}}))
                .is_err()
        );
    }
}
