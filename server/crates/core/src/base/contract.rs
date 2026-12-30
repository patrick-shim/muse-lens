//! Whether this client and this server understand each other. Their versions do not say it: each
//! is raised alone. Each side has a number for what it speaks, which is raised only when the
//! other side can no longer do without the change. `VERSIONS.md` has the rules.
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The number of the app, with every request it signs. One from before it was sent speaks 1.
pub const HEADER: &str = "x-muselens-contract";
/// The version of the app, with every request it signs. An app that rests shows it by this alone.
pub const VERSION: &str = "x-muselens-version";
/// Beside the capabilities of a claim, in `/healthz` and in `GET /api/v1/updates`.
pub const FIELD: &str = "contract";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Contract {
    /// What this side speaks.
    pub number: u32,
    /// The oldest number of the other side that it still understands.
    pub accepts_from: u32,
}

/// Programs from before the number was told.
impl Default for Contract {
    fn default() -> Self {
        Self {
            number: 1,
            accepts_from: 1,
        }
    }
}

/// Who has to be updated before the two can work together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Behind {
    Client,
    Server,
}

impl Contract {
    pub const CLIENT: Self = crate::CLIENT_CONTRACT;
    pub const SERVER: Self = crate::SERVER_CONTRACT;

    /// What the other side told. One that tells nothing, or nothing that can be read, is old.
    pub fn told(value: &Value) -> Self {
        serde_json::from_value(value[FIELD].clone()).unwrap_or_default()
    }
    /// What an app wrote into [`HEADER`].
    pub fn sent(header: Option<&str>) -> Self {
        let number = header.and_then(|number| number.parse().ok());
        Self {
            number: number.unwrap_or(Self::default().number),
            ..Self::default()
        }
    }
}

pub fn behind(client: Contract, server: Contract) -> Option<Behind> {
    if client.number < server.accepts_from {
        Some(Behind::Client)
    } else if server.number < client.accepts_from {
        Some(Behind::Server)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const fn speaks(number: u32, accepts_from: u32) -> Contract {
        Contract {
            number,
            accepts_from,
        }
    }

    #[test]
    fn only_a_number_that_the_other_side_gave_up_keeps_them_apart() {
        for (client, server, expected) in [
            ((1, 1), (1, 1), None),
            // Either one alone may be newer.
            ((4, 1), (2, 1), None),
            ((2, 1), (4, 2), None),
            ((2, 1), (4, 3), Some(Behind::Client)),
            ((4, 3), (2, 1), Some(Behind::Server)),
        ] {
            let (client, server) = (speaks(client.0, client.1), speaks(server.0, server.1));
            assert_eq!(behind(client, server), expected, "{client:?} {server:?}");
        }
        assert_eq!(behind(Contract::CLIENT, Contract::SERVER), None);
    }

    #[test]
    fn who_tells_nothing_is_from_before_the_number() {
        for old in [
            json!({}),
            json!(null),
            json!({"contract":"2"}),
            json!({"contract":{"number":-1}}),
        ] {
            assert_eq!(Contract::told(&old), Contract::default());
        }
        assert_eq!(Contract::sent(Some("3")).number, 3);
        for old in [None, Some(""), Some("-1"), Some("two")] {
            assert_eq!(Contract::sent(old), Contract::default());
        }
        let later = json!({"contract":{"number":7,"accepts_from":5,"more":true}});
        assert_eq!(Contract::told(&later), speaks(7, 5));
    }
}
