//! The computers that write captions, as one setting. An app that learns of a new one here only
//! offers it: photos go there once its owner agreed on that computer. Keys never come here.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeSet, net::Ipv4Addr};
use url::{Host, Url};

/// More than an app uses at once, as a computer may only be offered.
const MOST: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CaptionComputers {
    pub computers: Vec<CaptionComputer>,
    pub mode: CaptionMode,
    /// The addresses that `chosen` uses, the first one first.
    pub order: Vec<String>,
    /// Seconds for one photo above which another computer goes first.
    pub limit: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CaptionComputer {
    /// Empty: nobody named it.
    pub name: String,
    pub address: String,
    pub model: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CaptionMode {
    Auto,
    Own,
    Chosen,
}

impl Default for CaptionComputers {
    fn default() -> Self {
        Self {
            computers: Vec::new(),
            mode: CaptionMode::Auto,
            order: Vec::new(),
            limit: None,
        }
    }
}
impl CaptionComputers {
    /// Whether every app could work with this.
    pub fn good(value: &Value) -> bool {
        let Ok(Self {
            computers,
            order,
            limit,
            ..
        }) = Self::deserialize(value)
        else {
            return false;
        };
        let addresses: BTreeSet<_> = computers.iter().map(|one| &one.address).collect();
        let ordered: BTreeSet<_> = order.iter().collect();
        computers.len() <= MOST
            && addresses.len() == computers.len()
            && ordered.len() == order.len()
            && ordered.is_subset(&addresses)
            && computers.iter().all(CaptionComputer::good)
            && limit.is_none_or(|seconds| (1..=300).contains(&seconds))
    }
}
impl CaptionComputer {
    fn good(&self) -> bool {
        self.name.chars().count() <= 40
            && !self.name.chars().any(char::is_control)
            && model(&self.model)
            && address(&self.address)
    }
}

pub(super) fn model(name: &str) -> bool {
    (1..=128).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._:/-".contains(&byte))
        // Such a model runs somewhere else.
        && !name.to_ascii_lowercase().contains("cloud")
}
/// An origin of the computer that asks.
pub fn here(text: &str) -> bool {
    let own = |url: Url| match url.host() {
        Some(Host::Ipv4(ip)) => ip == Ipv4Addr::LOCALHOST,
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    };
    address(text) && Url::parse(text).is_ok_and(own)
}

/// An origin as the apps write it. Without encryption only one that stays at home.
fn address(text: &str) -> bool {
    let Ok(url) = Url::parse(text) else {
        return false;
    };
    let home = match url.host() {
        // As narrow as the app, which would refuse any other one.
        Some(Host::Ipv4(ip)) => ip == Ipv4Addr::LOCALHOST || ip.is_private(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    };
    (url.scheme() == "https" || (url.scheme() == "http" && home))
        && url.origin().ascii_serialization() == text
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn one(address: &str, model: &str) -> Value {
        json!({"computers":[{"name":"서재 PC","address":address,"model":model}],"mode":"chosen","order":[address],"limit":7})
    }

    #[test]
    fn a_list_is_good_or_refused_as_a_whole() {
        assert!(CaptionComputers::good(&json!(CaptionComputers::default())));
        for right in [
            "http://127.0.0.1:11434",
            "http://192.168.0.20:11434",
            "https://captions.example",
        ] {
            assert!(
                CaptionComputers::good(&one(right, "demo/vision:8b")),
                "{right}"
            );
        }
        for wrong in [
            "http://8.8.8.8:11434",
            "http://captions.example",
            "http://10.0.0.2:11434/",
            "https://name:word@captions.example",
            "ftp://10.0.0.2",
            "",
        ] {
            assert!(!CaptionComputers::good(&one(wrong, "demo")), "{wrong}");
        }
        for wrong in ["", "a model", "large:cloud", &"m".repeat(129)] {
            assert!(
                !CaptionComputers::good(&one("http://10.0.0.2:11434", wrong)),
                "{wrong}"
            );
        }
        for (path, value) in [
            ("/order/0", json!("http://10.0.0.9:1")),
            ("/limit", json!(0)),
            ("/mode", json!("later")),
            ("/computers/0/name", json!("a\nb")),
        ] {
            let mut list = one("http://10.0.0.2:11434", "demo");
            *list.pointer_mut(path).unwrap() = value;
            assert!(!CaptionComputers::good(&list), "{path}");
        }
        let mut twice = one("http://10.0.0.2:11434", "demo");
        let same = twice["computers"][0].clone();
        twice["computers"].as_array_mut().unwrap().push(same);
        assert!(!CaptionComputers::good(&twice));
    }
}
