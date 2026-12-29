//! Private native child entrypoint; a standalone flag reports embedded code identity.
use muselens_client_engine::{
    alive, campaign,
    error::{Error, Kind, RateLimitSource, Result},
    lease::Cancellation,
    pipe::NativePipe,
    runtime, trace,
};
use muselens_core::situations::Situation;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    io::Write,
    path::PathBuf,
    sync::Arc,
};
use uuid::Uuid;
struct Arguments {
    mode: String,
    bootstrap: Option<PathBuf>,
    profile: Option<String>,
    campaign: Option<Uuid>,
    expected_campaign: Option<Uuid>,
    expected_job: Option<Uuid>,
    same_profile: Option<String>,
}
fn arguments() -> Result<Arguments> {
    parse_arguments(std::env::args().skip(1))
}
fn parse_arguments(mut input: impl Iterator<Item = String>) -> Result<Arguments> {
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
fn username(value: String) -> Result<String> {
    if muselens_core::profiles::normalize_username(&value)? != value {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(value)
}
fn retry_id(value: &str) -> Result<Uuid> {
    let id = Uuid::parse_str(value).map_err(|_| Error::new(Kind::Protocol))?;
    if id.is_nil() || id.to_string() != value {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(id)
}
fn browser_probe_identity(mut input: impl Iterator<Item = OsString>) -> Result<Option<String>> {
    let flag = OsStr::new("--browser-probe-sha256");
    if input.next().as_deref() == Some(flag) {
        if input.next().is_some() {
            return Err(Error::new(Kind::Protocol));
        }
        return Ok(Some(format!(
            "{}\n",
            muselens_client_engine::browser::scripts::embedded_probe_sha256()
        )));
    }
    if input.any(|argument| argument.as_os_str() == flag) {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(None)
}
mod caption_commands;
mod former_commands;
#[cfg(windows)]
mod host_storage;
mod machine_command;
mod photo_command;
mod profile_command;
mod update_commands;

fn main() {
    muselens_client_engine::platform::with_room(work);
}
fn work() {
    let mut arguments = std::env::args_os().skip(1);
    match arguments.next().as_deref().and_then(OsStr::to_str) {
        Some("caption-home") => std::process::exit(caption_commands::home(arguments)),
        Some("--try-photos") => std::process::exit(photo_command::run()),
        Some("--profile-request") => std::process::exit(profile_command::run()),
        Some("--trace-contract-sha256") => std::process::exit(trace_contract(arguments)),
        // Only an engine of tests/soak knows this. Without this answer those tests start nothing.
        #[cfg(feature = "soak")]
        Some("--soak-site") => {
            println!("{}", muselens_client_engine::media::soak_port());
            return;
        }
        Some("machine") => std::process::exit(machine_command::run(arguments)),
        Some("app-folder") => std::process::exit(former_commands::run(arguments)),
        Some("update-look") => std::process::exit(update_commands::look(arguments)),
        Some("update-install") => std::process::exit(update_commands::install(arguments)),
        #[cfg(windows)]
        Some("update-recover") => std::process::exit(update_commands::repair(arguments)),
        #[cfg(windows)]
        Some("host-storage") => std::process::exit(host_storage::run(arguments)),
        _ => {}
    }
    match browser_probe_identity(std::env::args_os().skip(1)) {
        Ok(Some(identity)) => {
            let mut output = std::io::stdout().lock();
            if output
                .write_all(identity.as_bytes())
                .and_then(|()| output.flush())
                .is_err()
            {
                std::process::exit(1);
            }
        }
        Ok(None) => run(),
        Err(_) => std::process::exit(1),
    }
}
/// Lets the app prove that it carries the diagnostics contract of this engine.
fn trace_contract(mut arguments: impl Iterator<Item = OsString>) -> i32 {
    if arguments.next().is_some() {
        return 1;
    }
    let digest = Sha256::digest(muselens_client_engine::host_files::TRACE_CONTRACT);
    let mut output = std::io::stdout().lock();
    i32::from(
        writeln!(output, "{digest:x}")
            .and_then(|()| output.flush())
            .is_err(),
    )
}
#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn run() {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("muselens-engine {}", muselens_core::CLIENT_VERSION);
        return;
    }
    trace::report_panics();
    let cancellation = Cancellation::default();
    let pipe = match NativePipe::inherited(cancellation.clone()) {
        Ok(pipe) => pipe,
        Err(_) => std::process::exit(1),
    };
    #[cfg(unix)]
    let signal_cancel = cancellation.clone();
    #[cfg(unix)]
    let signal = tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            signal_cancel.cancel();
        }
    });
    let work = execute(pipe.clone(), cancellation);
    let result = alive::while_it_moves(pipe.clone(), work).await;
    let exit = match result {
        Ok((message, summary)) => {
            let ok = summary.get("posts_deferred").copied().unwrap_or(0) == 0;
            let message = if ok {
                message
            } else {
                "Campaign ended with deferred work; completion is not confirmed."
            };
            if pipe
                .result(
                    (!ok).then_some(Situation::PostsUnread),
                    message,
                    None,
                    &summary,
                )
                .await
                .is_err()
            {
                1
            } else if ok {
                0
            } else {
                1
            }
        }
        Err(error) => {
            let mut summary = failure_summary(error.kind, error.rate_limit_source());
            if let Some(hold) = error.hold() {
                hold.report(&mut summary);
            }
            let _ = pipe
                .result(
                    Some(error.situation()),
                    &error.diagnostic(),
                    error.misfit(),
                    &summary,
                )
                .await;
            if error.kind == Kind::Stopped { 130 } else { 1 }
        }
    };
    #[cfg(unix)]
    signal.abort();
    std::process::exit(exit)
}

fn failure_summary(kind: Kind, source: Option<RateLimitSource>) -> BTreeMap<String, u64> {
    let key = match source {
        Some(RateLimitSource::BrowserResponse) => "rate_limit_browser_response",
        Some(RateLimitSource::PageNotice | RateLimitSource::UnclearNotice) => {
            "rate_limit_page_notice"
        }
        Some(RateLimitSource::Photo { .. }) => "rate_limit_photo",
        Some(RateLimitSource::Server) => "rate_limit_server",
        None => match kind {
            Kind::RateLimited => "rate_limited",
            Kind::PreclaimWait => "preclaim_wait",
            // The app resumes the run by itself, after its update or without it.
            Kind::AppUpdate => {
                return BTreeMap::from([
                    ("app_update".to_owned(), 1),
                    ("pace_wait_seconds".to_owned(), 60),
                ]);
            }
            _ => return BTreeMap::new(),
        },
    };
    let mut summary = BTreeMap::from([(key.to_owned(), 1)]);
    if let Some(RateLimitSource::Photo {
        retry_after_at_ms: Some(at),
    }) = source
    {
        summary.insert("retry_after_at_ms".to_owned(), at);
    }
    summary
}

async fn execute(
    pipe: Arc<NativePipe>,
    cancel: Cancellation,
) -> Result<(&'static str, BTreeMap<String, u64>)> {
    let args = arguments()?;
    let config = pipe.configuration().await?;
    if args.mode != "enroll" && config.enrollment_code.is_some() {
        return Err(Error::new(Kind::Pipe));
    }
    let path = args.bootstrap.unwrap_or_default();
    match args.mode.as_str() {
        "check" => Ok((
            "Authenticated Docker API connection is ready.",
            runtime::check(&path, &pipe).await?,
        )),
        "profiles" => Ok((
            "Eligible server profiles are ready.",
            runtime::profiles(&path, &pipe).await?,
        )),
        "save-run" | "restore-run" => Ok((
            if args.mode == "save-run" {
                "Run saved for later. Choose another profile when ready."
            } else {
                "Run restored. No download started."
            },
            runtime::move_run(
                &path,
                muselens_client_engine::saved_runs::Identity {
                    campaign_id: args
                        .expected_campaign
                        .ok_or_else(|| Error::new(Kind::Protocol))?,
                    job_id: args.expected_job,
                },
                args.mode == "restore-run",
            )?,
        )),
        "enroll" => Ok((
            "Chromium client enrollment is ready.",
            campaign::enroll(
                &path,
                pipe,
                config.enrollment_code.as_deref(),
                config.agent_name.as_deref(),
                &cancel,
            )
            .await?,
        )),
        "fixture" => Ok((
            "Native worker pipe and session fixture passed.",
            fixture(pipe, cancel).await?,
        )),
        "run" => Ok((
            "Campaign and terminal server processing completed.",
            campaign::run(
                &path,
                pipe,
                campaign::Going {
                    profile: args.profile,
                    campaign: args.campaign,
                    expected_job: args.expected_job,
                    same_profile: args.same_profile,
                },
                config.agent_name.as_deref(),
                cancel,
            )
            .await?,
        )),
        "retry" => Ok((
            "Campaign and terminal server processing completed.",
            campaign::retry(
                &path,
                pipe,
                muselens_client_engine::recovery::RetryIdentity {
                    campaign_id: args
                        .expected_campaign
                        .ok_or_else(|| Error::new(Kind::Protocol))?,
                    job_id: args
                        .expected_job
                        .ok_or_else(|| Error::new(Kind::Protocol))?,
                },
                config.agent_name.as_deref(),
                cancel,
            )
            .await?,
        )),
        _ => Err(Error::new(Kind::Protocol)),
    }
}
/// Two sessions in a row on the lines to the app, with nothing of Instagram or the server.
async fn fixture(pipe: Arc<NativePipe>, cancel: Cancellation) -> Result<BTreeMap<String, u64>> {
    use muselens_client_engine::browser::{Browser, settings::Settings};
    runtime::Runtime::detect(&pipe, Some("Native fixture")).await?;
    pipe.begin_progress("fixture_profile", None).await?;
    let mut first = Browser::begin(pipe.clone(), Settings::fixture(), cancel.clone()).await?;
    let answer = first.evaluate("String(6*7)").await;
    first.close().await?;
    if answer? != "42" {
        return Err(Error::new(Kind::Protocol));
    }
    let mut second = Browser::begin(pipe, Settings::fixture(), cancel).await?;
    second.close().await?;
    Ok(BTreeMap::from([("sessions".to_owned(), 2)]))
}

#[cfg(test)]
mod argument_tests {
    use super::*;

    #[test]
    fn only_typed_preclaim_wait_emits_automatic_resume_readiness_marker() {
        assert_eq!(
            failure_summary(Kind::PreclaimWait, None),
            BTreeMap::from([("preclaim_wait".to_owned(), 1)])
        );
        assert_eq!(
            failure_summary(Kind::RateLimited, None),
            BTreeMap::from([("rate_limited".to_owned(), 1)])
        );
        for kind in [
            Kind::RecoveryStatus,
            Kind::Service,
            Kind::Transport,
            Kind::Busy,
            Kind::Protocol,
            Kind::Authentication,
            Kind::Stopped,
        ] {
            assert!(failure_summary(kind, None).is_empty());
        }
    }
    #[test]
    fn failure_summary_identifies_rate_limit_source_without_open_text() {
        for (kind, source, key) in [
            (
                Kind::RateLimited,
                RateLimitSource::BrowserResponse,
                "rate_limit_browser_response",
            ),
            (
                Kind::RateLimited,
                RateLimitSource::PageNotice,
                "rate_limit_page_notice",
            ),
            (Kind::Service, RateLimitSource::Server, "rate_limit_server"),
        ] {
            assert_eq!(
                failure_summary(kind, Some(source)),
                BTreeMap::from([(key.to_owned(), 1)])
            );
        }
        assert_eq!(
            failure_summary(
                Kind::RateLimited,
                Some(RateLimitSource::Photo {
                    retry_after_at_ms: Some(1_900_000_000_000)
                }),
            ),
            BTreeMap::from([
                ("rate_limit_photo".to_owned(), 1),
                ("retry_after_at_ms".to_owned(), 1_900_000_000_000)
            ]),
        );
    }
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
            muselens_client_engine::browser::scripts::embedded_probe_sha256()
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
