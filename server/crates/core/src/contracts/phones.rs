//! Phones that are notified. Each is a browser that the owner allowed to show notifications.
use super::Timestamp;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Phone {
    pub id: Uuid,
    pub name: String,
    pub added_at: Timestamp,
    /// When the last notification was taken for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reached_at: Option<Timestamp>,
    /// The last notification did not get through.
    pub failed: bool,
}

/// `GET /web/v1/phones`, and the answer to every change of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Phones {
    /// What a browser needs to allow the notifications of this server: a public key.
    pub key: String,
    pub phones: Vec<Phone>,
}

/// `POST /web/v1/phones`. The same browser again changes its name and is not added twice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PhoneAdd {
    pub request_id: Uuid,
    pub name: String,
    /// The address that the browser gave, at the service of its maker.
    pub endpoint: String,
    /// The public key of the browser.
    pub p256dh: String,
    /// The secret that the browser shares with this server.
    pub auth: String,
}

/// `POST /web/v1/phones/{id}/remove` and `POST /web/v1/phones/{id}/try`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PhoneChange {
    pub request_id: Uuid,
}
