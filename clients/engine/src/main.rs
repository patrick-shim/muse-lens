//! Private native child entrypoint; a standalone flag reports embedded code identity.
use muselens_client_engine::{
    app::pipe::{NativePipe, alive},
    base::{
        error::{Error, Kind, RateLimitSource, Result},
        trace,
    },
    campaign,
    campaign::runtime,
    waiting::cancellation::Cancellation,
};
use muselens_core::base::situations::Situation;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    io::Write,
    sync::Arc,
};
mod commands;
use commands::arguments::*;

fn main() {
    muselens_client_engine::platform::with_room(work);
}
fn work() {
    let mut arguments = std::env::args_os().skip(1);
    match arguments.next().as_deref().and_then(OsStr::to_str) {
        Some("caption-home") => std::process::exit(commands::captions::home(arguments)),
        Some("--try-photos") => std::process::exit(commands::photos::run()),
        Some("--profile-request") => std::process::exit(commands::profiles::run()),
        Some("--trace-contract-sha256") => std::process::exit(trace_contract(arguments)),
        // Only an engine of tests/soak knows this. Without this answer those tests start nothing.
        #[cfg(feature = "soak")]
        Some("--soak-site") => {
            println!("{}", muselens_client_engine::photos::media::soak_port());
            return;
        }
        Some("machine") => std::process::exit(commands::machine::run(arguments)),
        Some("app-folder") => std::process::exit(commands::app_folder::run(arguments)),
        Some("update-look") => std::process::exit(commands::update::look(arguments)),
        Some("update-install") => std::process::exit(commands::update::install(arguments)),
        #[cfg(windows)]
        Some("update-recover") => std::process::exit(commands::update::repair(arguments)),
        #[cfg(windows)]
        Some("host-storage") => std::process::exit(commands::storage::run(arguments)),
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
    let digest = Sha256::digest(muselens_client_engine::base::host_files::TRACE_CONTRACT);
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
                muselens_client_engine::records::saved_runs::Identity {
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
                    asked: args.asked,
                    visit: args.visit,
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
                muselens_client_engine::records::journal::RetryIdentity {
                    campaign_id: args
                        .expected_campaign
                        .ok_or_else(|| Error::new(Kind::Protocol))?,
                    job_id: args
                        .expected_job
                        .ok_or_else(|| Error::new(Kind::Protocol))?,
                },
                (args.asked, args.visit),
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
    use muselens_client_engine::{instagram::browser::Browser, pace::settings::Settings};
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
mod tests {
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
}
