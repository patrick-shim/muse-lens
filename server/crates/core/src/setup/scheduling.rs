//! Truthful OS/browser capability selection. The order of a run is in [`crate::collection::pace`].
use crate::{Error, Result, base::refusals::Refusal};
use serde_json::Value;

pub fn resolve_claim_browser(
    os_name: &str,
    configured: &str,
    preference: &str,
    agent: &Value,
    request: &Value,
) -> Result<String> {
    let mut chosen = preference;
    if configured != "auto" {
        if preference != "auto" && preference != configured {
            return Err(Error::refused(
                Refusal::BrowserDiffers,
                "Client browser preference conflicts with pinned configuration.",
            ));
        }
        chosen = configured;
    }
    if chosen == "auto" {
        chosen = match os_name {
            "macos" => "webkit",
            "linux" => "chrome",
            _ => "edge",
        };
    }
    if !matches!(
        (os_name, chosen),
        ("macos", "webkit" | "chrome") | ("windows", "edge" | "chrome") | ("linux", "chrome")
    ) {
        return Err(Error::refused(
            Refusal::BrowserDiffers,
            "The selected browser is unavailable for this client OS.",
        ));
    }
    for capabilities in [agent, request] {
        if os_name != "macos"
            && (capabilities["browser"] == "webkit"
                || capabilities["browsers"]
                    .as_array()
                    .is_some_and(|items| items.iter().any(|item| item == "webkit")))
        {
            return Err(Error::refused(
                Refusal::BrowserDiffers,
                "WebKit is available only on macOS.",
            ));
        }
        if capabilities.get("browsers").is_some_and(|value| {
            value.as_array().is_none_or(|items| {
                !items.iter().any(|v| v.as_str() == Some(chosen))
                    || items.iter().any(|item| {
                        item.as_str()
                            .is_none_or(|name| !["webkit", "edge", "chrome"].contains(&name))
                    })
            })
        }) {
            return Err(Error::refused(
                Refusal::BrowserDiffers,
                "The selected browser is not advertised by this client.",
            ));
        }
        if capabilities
            .get("browser")
            .is_some_and(|value| value.as_str() != Some(chosen))
        {
            return Err(Error::refused(
                Refusal::BrowserDiffers,
                "The selected browser is not the client's active browser.",
            ));
        }
    }
    Ok(chosen.into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chromium_macos_claim_preserves_pinned_provider_and_truthful_capabilities() {
        let chrome = serde_json::json!({"browser":"chrome","browsers":["chrome"]});
        assert_eq!(
            resolve_claim_browser("macos", "auto", "chrome", &chrome, &chrome).unwrap(),
            "chrome"
        );
        assert_eq!(
            resolve_claim_browser("macos", "chrome", "auto", &chrome, &chrome).unwrap(),
            "chrome"
        );
        assert!(resolve_claim_browser("macos", "webkit", "chrome", &chrome, &chrome).is_err());
        assert!(resolve_claim_browser("macos", "edge", "auto", &chrome, &chrome).is_err());
        assert!(resolve_claim_browser("macos", "auto", "chromium", &chrome, &chrome).is_err());
        let webkit = serde_json::json!({"browser":"webkit","browsers":["webkit"]});
        assert_eq!(
            resolve_claim_browser("macos", "auto", "auto", &webkit, &webkit).unwrap(),
            "webkit"
        );
        assert!(resolve_claim_browser("macos", "auto", "chrome", &chrome, &webkit).is_err());
        assert!(resolve_claim_browser("macos", "auto", "chrome", &webkit, &chrome).is_err());
        assert!(resolve_claim_browser("windows", "auto", "webkit", &webkit, &webkit).is_err());
        // An app for Linux that comes later needs no other server.
        let linux = serde_json::json!({"browser":"chrome"});
        assert_eq!(
            resolve_claim_browser("linux", "auto", "chrome", &linux, &linux).unwrap(),
            "chrome"
        );
        assert!(resolve_claim_browser("linux", "auto", "edge", &linux, &linux).is_err());
        assert_eq!(
            resolve_claim_browser("windows", "auto", "chrome", &chrome, &chrome).unwrap(),
            "chrome"
        );
    }
}
