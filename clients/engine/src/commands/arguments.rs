//! What the app asked for on the command line of this program.
use muselens_client_engine::base::error::{Error, Kind, Result};
use std::{
    ffi::{OsStr, OsString},
    path::PathBuf,
};
use uuid::Uuid;

pub(crate) struct Arguments {
    pub(crate) mode: String,
    pub(crate) bootstrap: Option<PathBuf>,
    pub(crate) profile: Option<String>,
    pub(crate) campaign: Option<Uuid>,
    pub(crate) expected_campaign: Option<Uuid>,
    pub(crate) expected_job: Option<Uuid>,
    pub(crate) same_profile: Option<String>,
    /// The owner asked for this run just now.
    pub(crate) asked: bool,
    /// The app collects several profiles in turn, and this run is one visit to one of them.
    pub(crate) visit: bool,
}
pub(crate) fn arguments() -> Result<Arguments> {
    parse_arguments(std::env::args().skip(1))
}
pub(crate) fn parse_arguments(mut input: impl Iterator<Item = String>) -> Result<Arguments> {
    let mode = input
        .next()
        .filter(|m| {
            matches!(
                m.as_str(),
                "check"
                    | "profiles"
                    | "run"
                    | "retry"
                    | "enroll"
                    | "fixture"
                    | "save-run"
                    | "restore-run"
            )
        })
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    let mut a = Arguments {
        mode,
        bootstrap: None,
        profile: None,
        campaign: None,
        expected_campaign: None,
        expected_job: None,
        same_profile: None,
        asked: false,
        visit: false,
    };
    while let Some(key) = input.next() {
        let value = input.next().ok_or_else(|| Error::new(Kind::Protocol))?;
        match key.as_str() {
            "--bootstrap" if a.bootstrap.is_none() => a.bootstrap = Some(PathBuf::from(value)),
            "--profile" if a.profile.is_none() => a.profile = Some(username(value)?),
            "--same-profile" if a.same_profile.is_none() => {
                a.same_profile = Some(username(value)?);
            }
            "--campaign-id" if a.campaign.is_none() => {
                let id = Uuid::parse_str(&value).map_err(|_| Error::new(Kind::Protocol))?;
                if id.to_string() != value {
                    return Err(Error::new(Kind::Protocol));
                }
                a.campaign = Some(id);
            }
            "--expected-campaign-id" if a.expected_campaign.is_none() => {
                a.expected_campaign = Some(retry_id(&value)?);
            }
            "--expected-job-id" if a.expected_job.is_none() => {
                a.expected_job = Some(retry_id(&value)?);
            }
            "--asked-by" if value == "owner" && !a.asked => a.asked = true,
            "--as" if value == "visit" && !a.visit => a.visit = true,
            _ => return Err(Error::new(Kind::Protocol)),
        }
    }
    let movement = matches!(a.mode.as_str(), "save-run" | "restore-run");
    let run = a.mode == "run";
    if a.mode != "fixture" && a.bootstrap.is_none()
        || (a.campaign.is_some() || a.profile.is_some()) && !run
        || run
            && (a.expected_campaign.is_some()
                || a.expected_job.is_some() && a.campaign.is_none_or(|id| id.is_nil()))
        // It is the owner's word about work that was stopped, so nothing that goes on by itself has it.
        || a.same_profile.is_some() && (!run || a.campaign.is_none() || a.expected_job.is_some())
        || a.asked && a.mode != "retry" && (!run || a.expected_job.is_some())
        || a.visit && !run && a.mode != "retry"
        || a.mode == "retry" && (a.expected_campaign.is_none() || a.expected_job.is_none())
        || movement && a.expected_campaign.is_none()
        || !movement
            && !run
            && a.mode != "retry"
            && (a.expected_campaign.is_some() || a.expected_job.is_some())
    {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(a)
}
pub(crate) fn username(value: String) -> Result<String> {
    if muselens_core::names::profiles::normalize_username(&value)? != value {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(value)
}
pub(crate) fn retry_id(value: &str) -> Result<Uuid> {
    let id = Uuid::parse_str(value).map_err(|_| Error::new(Kind::Protocol))?;
    if id.is_nil() || id.to_string() != value {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(id)
}
pub(crate) fn browser_probe_identity(
    mut input: impl Iterator<Item = OsString>,
) -> Result<Option<String>> {
    let flag = OsStr::new("--browser-probe-sha256");
    if input.next().as_deref() == Some(flag) {
        if input.next().is_some() {
            return Err(Error::new(Kind::Protocol));
        }
        return Ok(Some(format!(
            "{}\n",
            muselens_client_engine::instagram::browser::scripts::embedded_probe_sha256()
        )));
    }
    if input.any(|argument| argument.as_os_str() == flag) {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(arguments: &[&str]) -> Result<Arguments> {
        parse_arguments(arguments.iter().map(|value| (*value).to_owned()))
    }
    #[test]
    fn browser_probe_identity_is_standalone_with_exact_closed_output() {
        let identity =
            browser_probe_identity([OsString::from("--browser-probe-sha256")].into_iter())
                .unwrap()
                .unwrap();
        assert_eq!(identity.len(), 65);
        assert!(identity.ends_with('\n'));
        assert!(
            identity.as_bytes()[..64]
                .iter()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(byte))
        );
        assert_eq!(
            identity.trim_end(),
            muselens_client_engine::instagram::browser::scripts::embedded_probe_sha256()
        );
        for invalid in [
            vec!["--browser-probe-sha256", "extra"],
            vec!["--browser-probe-sha256", "--bootstrap", "/unopened"],
            vec!["--browser-probe-sha256", "--version"],
            vec!["--version", "--browser-probe-sha256"],
            vec!["run", "--browser-probe-sha256"],
        ] {
            assert!(browser_probe_identity(invalid.into_iter().map(OsString::from)).is_err());
        }
        for ordinary in [vec![], vec!["--version"], vec!["run", "--profile", "test"]] {
            assert!(
                browser_probe_identity(ordinary.into_iter().map(OsString::from))
                    .unwrap()
                    .is_none()
            );
        }
    }
    #[test]
    fn retry_requires_both_exact_identities_and_forbids_selector_overrides() {
        const CAMPAIGN: &str = "6bd61ccb-6cfa-4b6d-adf3-20ba03f14b01";
        const JOB: &str = "6bd61ccb-6cfa-4b6d-adf3-20ba03f14b02";
        let valid = [
            "retry",
            "--bootstrap",
            "/private/tmp/fixture.toml",
            "--expected-campaign-id",
            CAMPAIGN,
            "--expected-job-id",
            JOB,
        ];
        let parsed = parse(&valid).unwrap();
        assert_eq!(parsed.expected_campaign.unwrap().to_string(), CAMPAIGN);
        assert_eq!(parsed.expected_job.unwrap().to_string(), JOB);
        for suffix in [
            ["--profile", "another_profile"],
            ["--campaign-id", CAMPAIGN],
            ["--expected-job-id", JOB],
        ] {
            let mut arguments = valid.to_vec();
            arguments.extend(suffix);
            assert!(parse(&arguments).is_err());
        }
        assert!(parse(&valid[..5]).is_err());
        assert!(
            parse(&[
                "run",
                "--bootstrap",
                "/private/tmp/fixture.toml",
                "--expected-job-id",
                JOB
            ])
            .is_err()
        );
        let mut uppercase = valid;
        uppercase[4] = "6BD61CCB-6CFA-4B6D-ADF3-20BA03F14B01";
        assert!(parse(&uppercase).is_err());
    }
    #[test]
    fn automatic_resume_requires_campaign_and_job_without_retry_authority() {
        const CAMPAIGN: &str = "6bd61ccb-6cfa-4b6d-adf3-20ba03f14b01";
        const JOB: &str = "6bd61ccb-6cfa-4b6d-adf3-20ba03f14b02";
        let valid = [
            "run",
            "--bootstrap",
            "/private/tmp/fixture.toml",
            "--campaign-id",
            CAMPAIGN,
            "--expected-job-id",
            JOB,
            "--profile",
            "fixture_profile",
        ];
        let parsed = parse(&valid).unwrap();
        assert_eq!(parsed.campaign.unwrap().to_string(), CAMPAIGN);
        assert_eq!(parsed.expected_job.unwrap().to_string(), JOB);
        assert!(parse(&valid[..5]).unwrap().expected_job.is_none());
        // A run over all profiles has none.
        assert!(parse(&valid[..7]).unwrap().profile.is_none());
        assert!(parse(&[&valid[..3], &valid[5..7]].concat()).is_err());
        let mut invalid = valid.to_vec();
        invalid.extend(["--expected-campaign-id", CAMPAIGN]);
        assert!(parse(&invalid).is_err());
        let mut nil_campaign = valid;
        nil_campaign[4] = "00000000-0000-0000-0000-000000000000";
        assert!(parse(&nil_campaign).is_err());
        // Whose a profile is says only the owner, about work that they saw stop.
        let word = ["--same-profile", "fixture_profile"];
        let said = parse(&[&valid[..5], &word].concat()).unwrap();
        assert_eq!(said.same_profile.as_deref(), Some("fixture_profile"));
        assert!(parse(&[&valid[..], &word].concat()).is_err());
        assert!(parse(&[&valid[..3], &word].concat()).is_err());
        assert!(parse(&[&["profiles"], &valid[1..3], &word].concat()).is_err());
        assert!(parse(&[&valid[..5], &["--same-profile", "Not A Name"]].concat()).is_err());
        // Without that word nobody asked for it.
        let asked = ["--asked-by", "owner"];
        assert!(!parse(&valid[..5]).unwrap().asked);
        assert!(parse(&[&valid[..5], &asked].concat()).unwrap().asked);
        assert!(parse(&[&valid[..], &asked].concat()).is_err());
        assert!(parse(&[&["profiles"], &valid[1..3], &asked].concat()).is_err());
        assert!(parse(&[&valid[..5], &["--asked-by", "app"]].concat()).is_err());
    }
    /// The app that collects its profiles in turn says so for a run and for one that is tried again.
    #[test]
    fn a_visit_is_said_for_a_run_and_for_a_retry_only() {
        const CAMPAIGN: &str = "6bd61ccb-6cfa-4b6d-adf3-20ba03f14b01";
        const JOB: &str = "6bd61ccb-6cfa-4b6d-adf3-20ba03f14b02";
        let file = ["--bootstrap", "/private/tmp/fixture.toml"];
        let visit = ["--as", "visit"];
        let run = [&["run"], &file[..], &["--profile", "fixture_profile"]].concat();
        assert!(!parse(&run).unwrap().visit);
        assert!(parse(&[&run[..], &visit].concat()).unwrap().visit);
        // Also one that goes on by itself, and one that the owner asked for.
        let going = ["--campaign-id", CAMPAIGN, "--expected-job-id", JOB];
        assert!(parse(&[&run[..], &going, &visit].concat()).unwrap().visit);
        let asked = ["--asked-by", "owner"];
        let both = parse(&[&run[..], &visit, &asked].concat()).unwrap();
        assert!(both.visit && both.asked);
        let retry = [
            &["retry"],
            &file[..],
            &["--expected-campaign-id", CAMPAIGN, "--expected-job-id", JOB],
        ]
        .concat();
        assert!(!parse(&retry).unwrap().visit);
        assert!(parse(&[&retry[..], &visit].concat()).unwrap().visit);
        // Nothing else is a visit, it is said once, and there is no other way to collect.
        assert!(parse(&[&run[..], &visit, &visit].concat()).is_err());
        assert!(parse(&[&run[..], &["--as", "all"]].concat()).is_err());
        assert!(parse(&[&run[..], &["--as"]].concat()).is_err());
        for mode in ["check", "profiles", "enroll"] {
            assert!(parse(&[&[mode], &file[..]].concat()).is_ok(), "{mode}");
            assert!(
                parse(&[&[mode], &file[..], &visit].concat()).is_err(),
                "{mode}"
            );
        }
        for mode in ["save-run", "restore-run"] {
            let moved = [&[mode], &file[..], &["--expected-campaign-id", CAMPAIGN]].concat();
            assert!(parse(&[&moved[..], &visit].concat()).is_err());
        }
    }
    #[test]
    fn moving_a_run_requires_exact_campaign_and_optional_exact_job_without_run_overrides() {
        const CAMPAIGN: &str = "6bd61ccb-6cfa-4b6d-adf3-20ba03f14b01";
        const JOB: &str = "6bd61ccb-6cfa-4b6d-adf3-20ba03f14b02";
        for mode in ["save-run", "restore-run"] {
            let arguments = [
                mode,
                "--bootstrap",
                "/private/tmp/fixture.toml",
                "--expected-campaign-id",
                CAMPAIGN,
            ];
            let parsed = parse(&arguments).unwrap();
            assert!(parsed.expected_job.is_none());
            for suffix in [
                ["--profile", "another_profile"],
                ["--campaign-id", CAMPAIGN],
            ] {
                let mut invalid = arguments.to_vec();
                invalid.extend(suffix);
                assert!(parse(&invalid).is_err());
            }
            let mut exact = arguments.to_vec();
            exact.extend(["--expected-job-id", JOB]);
            assert_eq!(
                parse(&exact).unwrap().expected_job.unwrap().to_string(),
                JOB
            );
            assert!(parse(&arguments[..3]).is_err());
        }
    }
}
