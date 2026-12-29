//! The owner stops all work for a while, for example to restart the NAS, and starts it again.
use super::Timestamp;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Where the work stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MaintenanceState {
    /// Nothing is held back.
    Working,
    /// Nothing new begins. What has begun is still being finished.
    Stopping,
    /// Nothing runs. The computers and the NAS may be switched off.
    Stopped,
    /// The owner wants to go on. The work begins as soon as the NAS can be written.
    Starting,
}

/// What has begun and has not ended yet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorkLeft {
    /// Computers that still collect.
    pub computers: i64,
    /// Photos that are being sent, looked for or stored.
    pub photos: i64,
    /// Captions that are being written.
    pub captions: i64,
}
impl WorkLeft {
    pub fn none(&self) -> bool {
        *self == Self::default()
    }
}

/// `GET /web/v1/maintenance`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Maintenance {
    pub state: MaintenanceState,
    /// When the owner stopped the work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Timestamp>,
    pub left: WorkLeft,
}

/// `POST /web/v1/maintenance`. The same wish again changes nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MaintenanceChange {
    pub request_id: uuid::Uuid,
    /// True stops the work, false starts it again.
    pub stop: bool,
}

/// What the owner decided, as it is kept in the database. It outlasts every restart.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Standstill {
    /// Seconds of the database's clock.
    pub since: i64,
    /// The owner wants to go on, once the NAS can be written.
    pub start: bool,
}

impl Maintenance {
    pub fn new(standstill: Option<Standstill>, left: WorkLeft) -> Self {
        let state = match standstill {
            None => MaintenanceState::Working,
            Some(Standstill { start: true, .. }) => MaintenanceState::Starting,
            Some(_) if left.none() => MaintenanceState::Stopped,
            Some(_) => MaintenanceState::Stopping,
        };
        Self {
            state,
            since: standstill
                .and_then(|standstill| chrono::DateTime::from_timestamp(standstill.since, 0))
                .map(Into::into),
            left,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_work_stands_still_only_when_all_of_it_has_ended() {
        let state = |standstill, photos| {
            let left = WorkLeft {
                photos,
                ..WorkLeft::default()
            };
            Maintenance::new(standstill, left).state
        };
        let stop = Standstill::default();
        let start = Standstill {
            start: true,
            ..stop
        };
        assert_eq!(state(None, 1), MaintenanceState::Working);
        assert_eq!(state(Some(stop), 1), MaintenanceState::Stopping);
        assert_eq!(state(Some(stop), 0), MaintenanceState::Stopped);
        assert_eq!(state(Some(start), 0), MaintenanceState::Starting);
    }
}
