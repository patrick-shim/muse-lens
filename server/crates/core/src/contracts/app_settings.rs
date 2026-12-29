//! The settings of the apps on the wire. `core::app_settings` says which there are.
use super::Timestamp;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use uuid::Uuid;

/// Where the value of a setting comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AppSettingFrom {
    Default,
    All,
    Computer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AppSettingValue {
    pub value: Value,
    pub from: AppSettingFrom,
}

/// `GET /api/v1/settings`, and the answer to a change of them: every setting that this server
/// knows, as it holds for the computer that asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AppSettings {
    /// The computer that asks. A computer that was connected anew has another one.
    pub computer: Uuid,
    pub settings: BTreeMap<String, AppSettingValue>,
    /// Settings or values of the change that this server does not know. The app keeps them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refused: Vec<String>,
    /// Another address of this server, with the certificates that may answer there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secure: Option<SecureAddress>,
}

/// For an app that is connected already, so that it can move there without being connected anew.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SecureAddress {
    /// The whole address, as `https://nas.home:8443`.
    pub address: String,
    /// The SHA-256 of each certificate that may answer there, in small hex letters. Two while
    /// one takes the place of the other.
    pub certificates: Vec<String>,
}

/// One wish of an app for its own computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AppSettingWish {
    /// Of this one change. An app that got no answer sends the same one again, and it counts
    /// once, also when somebody else changed the setting meanwhile.
    pub request_id: Uuid,
    /// `null`: follow the value for all computers, or the default.
    pub value: Option<Value>,
}

/// `PUT /api/v1/settings`. It changes the computer that asks and no other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AppSettingsChange {
    pub settings: BTreeMap<String, AppSettingWish>,
    /// What an app had before it knew this server. It counts only where nothing was ever set
    /// for this computer, and where it differs from what would hold anyway.
    #[serde(default)]
    pub first: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ComputerSettings {
    pub id: Uuid,
    pub name: String,
    /// A computer that was replaced is still listed while it has settings, to copy them.
    pub connected: bool,
    pub settings: BTreeMap<String, AppSettingValue>,
}

/// `GET /web/v1/app-settings`, and the answer to a change of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SettingsOfComputers {
    /// What holds for a computer without settings of its own.
    pub all: BTreeMap<String, AppSettingValue>,
    pub computers: Vec<ComputerSettings>,
}

/// `POST /web/v1/app-settings`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SettingsChange {
    pub request_id: Uuid,
    /// Without one it is for all computers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computer: Option<Uuid>,
    /// `null`: follow the value for all computers, or the default.
    pub settings: BTreeMap<String, Option<Value>>,
}

/// One change of one setting in one place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AppSettingChange {
    pub number: i64,
    /// `null`: from then on it followed the next place.
    pub value: Option<Value>,
    /// The number of a computer or the name of an administrator.
    pub by: String,
    pub at: Timestamp,
}

/// `GET /web/v1/app-settings/history`, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AppSettingHistory {
    pub changes: Vec<AppSettingChange>,
}
