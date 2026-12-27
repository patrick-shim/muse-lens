//! Private native child entrypoint; a standalone flag reports embedded code identity.
use muselens_client_engine::{
    campaign,
    error::{Error, Kind, RateLimitSource, Result},
    lease::Cancellation,
    pipe::NativePipe,
    runtime, trace,
};
use muselens_core::situations::Situation;
use serde_json::json;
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
    };
    while let Some(key) = input.next() {
        let value = input.next().ok_or_else(|| Error::new(Kind::Protocol))?;
        match key.as_str() {
            "--bootstrap" if a.bootstrap.is_none() => a.bootstrap = Some(PathBuf::from(value)),
            "--profile" if a.profile.is_none() => {
                let normalized = muselens_core::profiles::normalize_username(&value)?;
                if normalized != value {
                    return Err(Error::new(Kind::Protocol));
                }
                a.profile = Some(value);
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
    let mut arguments = std::env::args_os().skip(1);
    match arguments.next().as_deref().and_then(OsStr::to_str) {
        Some("caption-home") => std::process::exit(caption_commands::home(arguments)),
        Some("--caption-model") => std::process::exit(caption_commands::model()),
        Some("--caption-plan") => std::process::exit(caption_commands::plan()),
        Some("--try-photos") => std::process::exit(photo_command::run()),
        Some("--profile-request") => std::process::exit(profile_command::run()),
        Some("--trace-contract-sha256") => std::process::exit(trace_contract(arguments)),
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
        println!("muselens-engine {}", muselens_core::PRODUCT_VERSION);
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
    let result = execute(pipe.clone(), cancellation).await;
    let exit = match result {
        Ok((message, summary)) => {
            let ok = summary.get("posts_deferred").copied().unwrap_or(0) == 0;
            let message = if ok {
                message
            } else {
                "Campaign ended with deferred work; completion is not confirmed."
            };
            if pipe
                .result((!ok).then_some(Situation::PostsUnread), message, &summary)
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
                .result(Some(error.situation()), &error.diagnostic(), &summary)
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
        Some(RateLimitSource::PageNotice) => "rate_limit_page_notice",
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
            )
            .await?,
        )),
        "enroll" => Ok((
            "Chromium client enrollment is ready.",
            campaign::enroll(
                &path,
                pipe,
                config.enrollment_code.as_deref(),
                config.agent_name.as_deref(),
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
                args.profile,
                config.agent_name.as_deref(),
                args.campaign,
                args.expected_job,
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
async fn fixture(pipe: Arc<NativePipe>, cancel: Cancellation) -> Result<BTreeMap<String, u64>> {
    use muselens_client_engine::browser::{Browser, settings::Settings};
    muselens_client_engine::runtime::Runtime::detect(&pipe, Some("Native fixture")).await?;
    pipe.begin_progress("fixture_profile", None).await?;
    let mut first = Browser::begin(pipe.clone(), Settings::fixture(), cancel.clone()).await?;
    let result = exercise_fixture(&mut first).await;
    let _ = first.evaluate(RESTORE_FIXTURE).await;
    let close = first.close().await;
    let checks = result?;
    close?;
    let mut second = Browser::begin(pipe, Settings::fixture(), cancel).await?;
    second.close().await?;
    Ok(BTreeMap::from([("checks".to_owned(), checks + 1)]))
}
enum FixtureStage {
    CountsBegin,
    CountCase(usize),
    CountStaleHeader,
    CountsComplete,
    MediaInitial,
    NextStale,
    NextCurrent,
    OpaqueOverlay,
    HiddenAncestor(usize),
    ScrollBegin,
    ScrollCase(usize),
    WrongOwnerReturn(bool),
    WrongOwnerOrigin(bool),
    GridReturnBegin,
    GridReturn(bool),
    ShortViewport(bool),
    Complete,
}
async fn fixture_stage(
    browser: &muselens_client_engine::browser::Browser,
    stage: FixtureStage,
) -> Result<()> {
    let name = match stage {
        FixtureStage::CountsBegin => "counts_begin".into(),
        FixtureStage::CountCase(index) if index < 20 => format!("count_case_{index}"),
        FixtureStage::CountStaleHeader => "count_stale_header".into(),
        FixtureStage::CountsComplete => "counts_complete".into(),
        FixtureStage::MediaInitial => "media_initial".into(),
        FixtureStage::NextStale => "next_stale".into(),
        FixtureStage::NextCurrent => "next_current".into(),
        FixtureStage::OpaqueOverlay => "opaque_overlay".into(),
        FixtureStage::HiddenAncestor(index) if index < 3 => format!("hidden_ancestor_{index}"),
        FixtureStage::ScrollBegin => "scroll_begin".into(),
        FixtureStage::ScrollCase(index) if index < 4 => format!("scroll_case_{index}"),
        FixtureStage::WrongOwnerReturn(true) => "scroll_wrong_owner_refused".into(),
        FixtureStage::WrongOwnerReturn(false) => "scroll_wrong_owner_unexpected_return".into(),
        FixtureStage::WrongOwnerOrigin(true) => "scroll_wrong_owner_at_origin".into(),
        FixtureStage::WrongOwnerOrigin(false) => "scroll_wrong_owner_displaced".into(),
        FixtureStage::GridReturnBegin => "grid_return_begin".into(),
        FixtureStage::GridReturn(hidden) => format!("grid_return_{}", usize::from(hidden)),
        FixtureStage::ShortViewport(false) => "short_viewport_inside".into(),
        FixtureStage::ShortViewport(true) => "short_viewport_outside".into(),
        FixtureStage::Complete => "fixture_complete".into(),
        _ => return Err(Error::new(Kind::Protocol)),
    };
    browser
        .pipe
        .event(&format!("Offline fixture stage: {name}."), false)
        .await
}
async fn exercise_fixture(browser: &mut muselens_client_engine::browser::Browser) -> Result<u64> {
    use muselens_client_engine::browser::scripts;
    if browser.evaluate("String(6*7)").await? != "42" {
        return Err(Error::new(Kind::Protocol));
    }
    let available = browser
        .evaluate("window.__narrowTailFixture === true && typeof window.fixtureNarrowTail === 'function' ? 'narrow_tail' : (window.__shortViewportFixture === true && typeof window.fixtureShortLayout === 'function' ? 'short_viewport' : (typeof window.fixtureRender === 'function' ? 'available' : 'unavailable'))")
        .await?;
    if available == "narrow_tail" {
        return exercise_narrow_tail(browser).await;
    }
    if available == "short_viewport" {
        return exercise_short_viewport(browser).await;
    }
    if available != "available" {
        return Ok(5);
    }
    fixture_stage(browser, FixtureStage::CountsBegin).await?;
    browser.evaluate(PREPARE_FIXTURE).await?;
    let profile_count_checks = exercise_profile_counts(browser).await?;
    fixture_stage(browser, FixtureStage::CountsComplete).await?;
    fixture_stage(browser, FixtureStage::MediaInitial).await?;
    browser.evaluate(PREPARE_FIXTURE).await?;
    let media = browser.media("FixtureOne", None).await?;
    if media.kind != "photo" || !media.next {
        return Err(Error::new(Kind::Protocol));
    }
    let stale = json!({"v":2,"kind":"photo","strong":["/other.jpg"],"fallback":[]}).to_string();
    fixture_stage(browser, FixtureStage::NextStale).await?;
    if browser.next("FixtureOne", &stale).await? != "already_changed" {
        return Err(Error::new(Kind::Protocol));
    }
    fixture_stage(browser, FixtureStage::NextCurrent).await?;
    if browser.next("FixtureOne", &media.signature).await? != "clicked" {
        return Err(Error::new(Kind::Protocol));
    }
    fixture_stage(browser, FixtureStage::OpaqueOverlay).await?;
    browser.evaluate("window.fixtureRender('opaqueOverlay'); document.querySelector('article header a').href='/fixture_profile/'; 'ready'").await?;
    let blocked = browser
        .json(&scripts::media("fixture_profile", "FixtureOne")?)
        .await?;
    if blocked["kind"] != "loading" {
        return Err(Error::new(Kind::Protocol));
    }
    for (index, flag) in ["aria-hidden", "inert", "content-visibility"]
        .into_iter()
        .enumerate()
    {
        fixture_stage(browser, FixtureStage::HiddenAncestor(index)).await?;
        browser.evaluate(PREPARE_FIXTURE).await?;
        browser.evaluate(&format!("(()=>{{const main=document.querySelector('main');const wrapper=document.createElement('div');const flag={};if(flag==='content-visibility')wrapper.style.contentVisibility='hidden';else wrapper.setAttribute(flag,'true');main.replaceWith(wrapper);wrapper.append(main);window.__hiddenNextClicks=0;document.querySelector('.next').addEventListener('click',()=>window.__hiddenNextClicks++);return 'ready';}})()", json!(flag))).await?;
        if browser
            .json(&scripts::media("fixture_profile", "FixtureOne")?)
            .await?["kind"]
            != "loading"
            || browser.next("FixtureOne", &media.signature).await? != "missing"
            || browser
                .evaluate("String(window.__hiddenNextClicks === 0)")
                .await?
                != "true"
        {
            return Err(Error::new(Kind::Protocol));
        }
    }
    fixture_stage(browser, FixtureStage::ScrollBegin).await?;
    exercise_scroll_guards(browser).await?;
    fixture_stage(browser, FixtureStage::GridReturnBegin).await?;
    exercise_grid_return(browser).await?;
    fixture_stage(browser, FixtureStage::Complete).await?;
    Ok(20 + profile_count_checks)
}

/// The mounted Swift fixture supplies only inert geometry and records clicks.
/// Every readiness/grid/anchor/scroll observation below uses production scripts.
async fn exercise_short_viewport(
    browser: &mut muselens_client_engine::browser::Browser,
) -> Result<u64> {
    use muselens_client_engine::browser::scripts;
    let mut checks = 0;
    for outside in [false, true] {
        fixture_stage(browser, FixtureStage::ShortViewport(outside)).await?;
        browser
            .evaluate(&format!("window.fixtureShortLayout({outside})"))
            .await?;
        settle_fixture_scroll(browser, 0.0).await?;
        let snapshot = browser
            .json("JSON.stringify(window.InstagramProbe.snapshot())")
            .await?;
        let facts = &snapshot["diagnostics"];
        let status = browser.status().await?;
        if snapshot["width"] != 1362
            || snapshot["height"] != 333
            || snapshot["postLinks"]
                .as_array()
                .is_none_or(|links| !links.is_empty())
            || facts["firstPostTop"] != 530
            || facts["firstPostLeft"] != 175
            || facts["firstPostWidth"] != 331
            || facts["firstPostHeight"] != 441
            || facts["documentHeight"] != 7729
            || facts["renderedPostAnchors"] != 1
            || facts["visiblePostAnchors"] != 0
            || facts["mainTop"] != if outside { 530 } else { 0 }
            || facts["mainRendered"] != 1
            || facts["mainViewportVisible"] != i64::from(!outside)
            || facts["statusDocumentReady"] != 1
            || facts["statusHasMain"] != i64::from(!outside)
            || facts["statusHasArticle"] != 0
            || status["ready"] != "complete"
            || status["hasMain"] != !outside
            || status["hasArticle"] != false
        {
            return Err(Error::new(Kind::Protocol));
        }
        checks += 1;
        let grid = browser.json(&scripts::grid("fixture_profile")?).await?;
        if grid["kind"] != "grid"
            || grid["links"]
                .as_array()
                .is_none_or(|links| links.len() != 1)
            || grid["links"][0] != "https://www.instagram.com/p/ShortViewport/"
        {
            return Err(Error::new(Kind::Protocol));
        }
        checks += 1;
        if browser
            .evaluate(&scripts::anchor("fixture_profile", "ShortViewport", false)?)
            .await?
            != "below"
        {
            return Err(Error::new(Kind::Protocol));
        }
        checks += 1;

        browser.evaluate("document.querySelector('link[rel=canonical]').href='https://www.instagram.com/other_profile/'; 'ready'").await?;
        if browser.json(&scripts::grid("fixture_profile")?).await?["kind"] != "wrong_page"
            || browser
                .evaluate(&scripts::anchor("fixture_profile", "ShortViewport", true)?)
                .await?
                != "wrong_page"
            || browser
                .evaluate(&scripts::search("fixture_profile", "down")?)
                .await?
                != "wrong_page"
            || browser
                .evaluate("String(window.scrollY===0 && window.__shortViewportClicks===0)")
                .await?
                != "true"
        {
            return Err(Error::new(Kind::Protocol));
        }
        browser.evaluate("document.querySelector('link[rel=canonical]').href='https://www.instagram.com/fixture_profile/'; 'ready'").await?;
        checks += 1;
        for attribute in ["aria-hidden", "inert"] {
            browser.evaluate(&format!("(()=>{{const main=document.querySelector('main');const wrapper=document.createElement('div');wrapper.id='shortHidden';wrapper.setAttribute({},'true');main.replaceWith(wrapper);wrapper.append(main);return 'ready'}})()", json!(attribute))).await?;
            if browser.json(&scripts::grid("fixture_profile")?).await?["kind"] != "loading"
                || browser
                    .evaluate(&scripts::anchor("fixture_profile", "ShortViewport", true)?)
                    .await?
                    != "loading"
                || browser
                    .evaluate(&scripts::search("fixture_profile", "down")?)
                    .await?
                    != "loading"
                || browser
                    .evaluate("String(window.scrollY===0 && window.__shortViewportClicks===0)")
                    .await?
                    != "true"
            {
                return Err(Error::new(Kind::Protocol));
            }
            browser.evaluate("(()=>{const wrapper=document.querySelector('#shortHidden');wrapper.replaceWith(wrapper.firstElementChild);return 'ready'})()").await?;
        }
        checks += 1;

        let target = 333.0 * 0.85;
        if browser
            .evaluate(&scripts::search("fixture_profile", "down")?)
            .await?
            != "scrolled"
        {
            return Err(Error::new(Kind::Protocol));
        }
        settle_fixture_scroll(browser, target).await?;
        if browser
            .evaluate(&scripts::anchor("fixture_profile", "ShortViewport", false)?)
            .await?
            != "found"
        {
            return Err(Error::new(Kind::Protocol));
        }
        checks += 1;
        browser.evaluate("(()=>{const cover=document.createElement('div');cover.id='shortCover';document.body.append(cover);return 'ready'})()").await?;
        if browser
            .evaluate(&scripts::anchor("fixture_profile", "ShortViewport", true)?)
            .await?
            != "below"
            || browser
                .evaluate("String(window.__shortViewportClicks===0)")
                .await?
                != "true"
            || browser
                .evaluate(&scripts::search("fixture_profile", "down")?)
                .await?
                != "scrolled"
        {
            return Err(Error::new(Kind::Protocol));
        }
        settle_fixture_scroll(browser, target * 2.0).await?;
        if browser
            .evaluate(&scripts::anchor("fixture_profile", "ShortViewport", true)?)
            .await?
            != "not_visible"
            || browser
                .evaluate("String(window.__shortViewportClicks===0)")
                .await?
                != "true"
        {
            return Err(Error::new(Kind::Protocol));
        }
        browser
            .evaluate("document.querySelector('#shortCover').remove(); 'ready'")
            .await?;
        checks += 1;
        if browser.evaluate(&scripts::anchor("fixture_profile", "ShortViewport", true)?).await? != "clicked"
            || browser.evaluate("String(window.__shortViewportClicks===1 && location.href==='https://www.instagram.com/fixture_profile/')").await? != "true"
        {
            return Err(Error::new(Kind::Protocol));
        }
        checks += 1;
    }
    Ok(checks)
}

async fn narrow_tail_mode(
    browser: &muselens_client_engine::browser::Browser,
    mode: &str,
) -> Result<()> {
    if browser
        .evaluate(&format!("window.fixtureNarrowTail({})", json!(mode)))
        .await?
        != "ready"
    {
        return Err(Error::new(Kind::Protocol));
    }
    settle_fixture_scroll(browser, 18048.0).await
}

/// Real mounted WebKit geometry; production scripts own every admission and
/// Browser::open_post owns the final bounded scroll, fresh click and navigation.
async fn exercise_narrow_tail(
    browser: &mut muselens_client_engine::browser::Browser,
) -> Result<u64> {
    use muselens_client_engine::browser::scripts;
    let probe = scripts::anchor("fixture_profile", "Tail24", false)?;
    let click = scripts::anchor("fixture_profile", "Tail24", true)?;
    let up = scripts::search("fixture_profile", "up")?;
    let down = scripts::search("fixture_profile", "down")?;
    let grid_script = scripts::grid("fixture_profile")?;
    let unchanged = "String(window.scrollY===18048 && window.__narrowTailClicks===0 && location.href==='https://www.instagram.com/fixture_profile/')";
    let mut checks = 0;
    narrow_tail_mode(browser, "baseline").await?;
    let snapshot = browser
        .json("JSON.stringify(window.InstagramProbe.snapshot())")
        .await?;
    let facts = &snapshot["diagnostics"];
    let grid = browser.json(&grid_script).await?;
    if snapshot["width"] != 636
        || snapshot["height"] != 294
        || facts["scrollY"] != 18048
        || facts["documentHeight"] != 18342
        || facts["mainTop"] != -18003
        || facts["mainBottom"] != 294
        || facts["mainWidth"] != 619
        || facts["mainHeight"] != 18297
        || facts["renderedPostAnchors"] != 30
        || facts["visiblePostAnchors"] != 6
        || facts["hitPostAnchors"] != 3
        || facts["firstPostTop"] != -2452
        || facts["firstPostWidth"] != 205
        || facts["firstPostHeight"] != 274
        || facts["statusHasMain"] != 1
        || grid["kind"] != "grid"
        || grid["links"]
            .as_array()
            .is_none_or(|links| links.len() != 30)
    {
        return Err(Error::new(Kind::Protocol));
    }
    checks += 1;
    let clipped = browser.evaluate("(()=>{const a=document.querySelector('a[href=\"/p/Tail24/\"]');const r=a.getBoundingClientRect();const hit=document.elementFromPoint(102.5,7);return String(r.top===-260 && r.bottom===14 && r.width===205 && r.height===274 && !(hit===a || a.contains(hit)))})()").await?;
    if clipped != "true"
        || browser.evaluate(&probe).await? != "above"
        || browser.evaluate(&click).await? != "above"
        || browser.evaluate(unchanged).await? != "true"
    {
        return Err(Error::new(Kind::Protocol));
    }
    checks += 1;
    let exposed_scroll = 18048.0 - 294.0 * 0.85;
    if browser.evaluate(&up).await? != "scrolled" {
        return Err(Error::new(Kind::Protocol));
    }
    settle_fixture_scroll(browser, exposed_scroll).await?;
    if browser.evaluate(&probe).await? != "found"
        || browser
            .evaluate("String(window.__narrowTailClicks===0)")
            .await?
            != "true"
    {
        return Err(Error::new(Kind::Protocol));
    }
    checks += 1;

    narrow_tail_mode(browser, "covered").await?;
    if browser.evaluate(&click).await? != "above" || browser.evaluate(&up).await? != "scrolled" {
        return Err(Error::new(Kind::Protocol));
    }
    settle_fixture_scroll(browser, exposed_scroll).await?;
    if browser.evaluate(&click).await? != "not_visible"
        || browser.open_post("Tail24").await.err().map(|error| error.kind)
            != Some(Kind::Validation)
        || browser.evaluate(&format!("String(Math.abs(window.scrollY-{exposed_scroll})<=1 && window.__narrowTailClicks===0)")).await? != "true"
    {
        return Err(Error::new(Kind::Protocol));
    }
    checks += 1;
    narrow_tail_mode(browser, "wrong_owner").await?;
    if browser.json(&grid_script).await?["kind"] != "wrong_page"
        || browser.evaluate(&probe).await? != "wrong_page"
        || browser.evaluate(&click).await? != "wrong_page"
        || browser.evaluate(&up).await? != "wrong_page"
        || browser.evaluate(unchanged).await? != "true"
    {
        return Err(Error::new(Kind::Protocol));
    }
    checks += 1;
    for (mode, attribute) in [("hidden", "hidden"), ("inert", "inert")] {
        narrow_tail_mode(browser, mode).await?;
        if browser.json(&grid_script).await?["kind"] != "loading"
            || browser.evaluate(&click).await? != "loading"
            || browser.evaluate(&up).await? != "loading"
            || browser.evaluate(unchanged).await? != "true"
        {
            return Err(Error::new(Kind::Protocol));
        }
        narrow_tail_mode(browser, "baseline").await?;
        browser
            .evaluate(&format!(
                "document.querySelector('a[href=\"/p/Tail24/\"]').setAttribute({},''); 'ready'",
                json!(attribute)
            ))
            .await?;
        if browser.evaluate(&probe).await? != "not_visible"
            || browser.evaluate(&click).await? != "not_visible"
            || browser.evaluate(unchanged).await? != "true"
        {
            return Err(Error::new(Kind::Protocol));
        }
        checks += 1;
    }
    narrow_tail_mode(browser, "duplicate").await?;
    if browser.evaluate(&probe).await? != "ambiguous"
        || browser.evaluate(&click).await? != "ambiguous"
    {
        return Err(Error::new(Kind::Protocol));
    }
    browser.evaluate("(()=>{const cover=document.createElement('div');cover.style.cssText='position:fixed;inset:0;z-index:9999;background:#222';document.body.append(cover);return 'ready'})()").await?;
    if browser.evaluate(&probe).await? != "ambiguous"
        || browser.evaluate(&click).await? != "ambiguous"
        || browser.evaluate(unchanged).await? != "true"
    {
        return Err(Error::new(Kind::Protocol));
    }
    checks += 1;
    narrow_tail_mode(browser, "clear").await?;
    if browser.evaluate(&probe).await? != "found"
        || browser.evaluate(&click).await? != "clicked"
        || browser.evaluate("String(window.scrollY===18048 && window.__narrowTailClicks===1 && location.href==='https://www.instagram.com/fixture_profile/')").await? != "true"
    {
        return Err(Error::new(Kind::Protocol));
    }
    checks += 1;
    narrow_tail_mode(browser, "baseline").await?;
    if browser
        .evaluate(&scripts::anchor("fixture_profile", "Tail00", false)?)
        .await?
        != "above"
    {
        return Err(Error::new(Kind::Protocol));
    }
    browser
        .evaluate("window.scrollTo({top:0,behavior:'instant'}); 'ready'")
        .await?;
    settle_fixture_scroll(browser, 0.0).await?;
    if browser.evaluate(&probe).await? != "below" {
        return Err(Error::new(Kind::Protocol));
    }
    checks += 1;

    for stale_owner in [false, true] {
        narrow_tail_mode(browser, "baseline").await?;
        if browser.evaluate(&up).await? != "scrolled" {
            return Err(Error::new(Kind::Protocol));
        }
        settle_fixture_scroll(browser, exposed_scroll).await?;
        if browser.evaluate(&probe).await? != "found" {
            return Err(Error::new(Kind::Protocol));
        }
        browser.evaluate(if stale_owner {
            "document.querySelector('link[rel=canonical]').href='https://www.instagram.com/other_profile/'; 'ready'"
        } else {
            "(()=>{const cover=document.createElement('div');cover.style.cssText='position:fixed;inset:0;z-index:9999;background:#222';document.body.append(cover);return 'ready'})()"
        }).await?;
        if browser.evaluate(&click).await?
            != if stale_owner {
                "wrong_page"
            } else {
                "not_visible"
            }
            || browser
                .evaluate("String(window.__narrowTailClicks===0)")
                .await?
                != "true"
        {
            return Err(Error::new(Kind::Protocol));
        }
        checks += 1;
    }
    for style in ["transform:translateX(700px)", "width:0px"] {
        narrow_tail_mode(browser, "baseline").await?;
        browser
            .evaluate(&format!(
                "document.querySelector('a[href=\"/p/Tail24/\"]').style.cssText={}; 'ready'",
                json!(style)
            ))
            .await?;
        if browser.evaluate(&probe).await? != "not_visible"
            || browser.evaluate(&click).await? != "not_visible"
            || browser.evaluate(unchanged).await? != "true"
        {
            return Err(Error::new(Kind::Protocol));
        }
        checks += 1;
    }
    narrow_tail_mode(browser, "baseline").await?;
    browser.evaluate("(()=>{const cover=document.createElement('div');cover.style.cssText='position:fixed;bottom:0;left:0;right:0;height:45px;z-index:9999;background:#222';document.body.append(cover);window.scrollTo({top:17508,behavior:'instant'});return 'ready'})()").await?;
    settle_fixture_scroll(browser, 17508.0).await?;
    if browser.evaluate(&probe).await? != "below"
        || browser.evaluate(&click).await? != "below"
        || browser.evaluate(&down).await? != "scrolled"
    {
        return Err(Error::new(Kind::Protocol));
    }
    settle_fixture_scroll(browser, 17508.0 + 294.0 * 0.85).await?;
    if browser.evaluate(&probe).await? != "found"
        || browser
            .evaluate("String(window.__narrowTailClicks===0)")
            .await?
            != "true"
    {
        return Err(Error::new(Kind::Protocol));
    }
    checks += 1;
    narrow_tail_mode(browser, "baseline").await?;
    browser
        .evaluate("window.__narrowTailOpen=true; 'ready'")
        .await?;
    browser.open_post("Tail24").await?;
    if browser.evaluate("String(location.href==='https://www.instagram.com/p/Tail24/' && window.__narrowTailPost===true && !!document.querySelector('article'))").await? != "true"
    {
        return Err(Error::new(Kind::Protocol));
    }
    checks += 1;
    // Isolated final-success fixtures exercise the serialized failure-evidence
    // cleanup seam without turning this intentional event into an actual error.
    browser
        .pipe
        .event("Post browser failure: post_open.", true)
        .await?;
    Ok(checks)
}

/// Real same-document history leaves a carousel modal behind; a new profile
/// document is served only by the isolated WebKit fixture's navigation adapter.
async fn exercise_grid_return(
    browser: &mut muselens_client_engine::browser::Browser,
) -> Result<()> {
    let previous = browser.settings.clone();
    browser.settings.navigation = 0.4;
    browser.settings.poll = 0.025;
    browser.settings.navigation_retries = 1;
    browser.settings.backoff = 0.0;
    let result = async {
      for hidden_main in [false, true] {
        fixture_stage(browser, FixtureStage::GridReturn(hidden_main)).await?;
        browser.evaluate(&format!("window.__gridRecoveryHideMain={}; 'ready'", json!(hidden_main))).await?;
        browser.evaluate(GRID_RETURN_FIXTURE).await?;
        browser.open_post("PreviousFixture").await?;
        if browser.evaluate("String(location.pathname === '/p/PreviousFixture/' && !!document.querySelector('main[hidden]') && !!document.querySelector('[data-fixture-carousel]'))").await? != "true" {
            return Err(Error::new(Kind::Protocol));
        }
        browser.open_post("NextFixture").await?;
        if browser.evaluate("String(window.__gridRecoveryFresh === true && window.__gridRecoveryClicked === true && location.pathname === '/p/NextFixture/')").await? != "true" {
            return Err(Error::new(Kind::Protocol));
        }
      }
        Ok(())
    }.await;
    browser.settings = previous;
    result
}

const GRID_RETURN_FIXTURE: &str = r#"(() => {
    history.replaceState({}, '', '/fixture_profile/');
    document.head.innerHTML = '<meta http-equiv="Content-Security-Policy" content="default-src \'none\'; style-src \'unsafe-inline\'; script-src \'unsafe-inline\'"><link rel="canonical" href="https://www.instagram.com/fixture_profile/"><style>body{margin:0}main{min-height:900px;padding:12px}header{height:40px}a[data-grid]{display:block;width:240px;height:100px}</style>';
    document.body.innerHTML = '<main><header><a href="/fixture_profile/">fixture_profile</a></header><a data-grid href="/p/PreviousFixture/">Previous</a><a data-grid href="/p/NextFixture/">Next</a></main>';
    const ready = document.createElement('script');
    ready.textContent = `window.__gridRecoveryFresh=true; document.querySelectorAll('a[data-grid]').forEach(anchor=>anchor.onclick=event=>{event.preventDefault();window.__gridRecoveryClicked=true;history.pushState({},'',anchor.getAttribute('href'));});`;
    document.body.append(ready);
    window.__gridRecoveryHTML = '<!doctype html>' + document.documentElement.outerHTML;
    window.__gridRecoveryFresh = false;
    const hiddenMain = window.__gridRecoveryHideMain === true;
    document.querySelector('a[data-grid]').onclick = event => {
        event.preventDefault(); history.pushState({}, '', '/p/PreviousFixture/');
        document.querySelector('link[rel="canonical"]').href='https://www.instagram.com/p/PreviousFixture/';
        const article = '<article><div data-fixture-carousel>Open carousel<button>Next slide</button></div></article>';
        document.body.innerHTML=hiddenMain
            ? '<main hidden><header><a href="/fixture_profile/">fixture_profile</a></header></main><div role="dialog">'+article+'</div>'
            : '<main>'+article+'</main><main hidden><header><a href="/fixture_profile/">fixture_profile</a></header></main>';
    };
    return 'ready';
})()"#;

async fn exercise_scroll_guards(
    browser: &mut muselens_client_engine::browser::Browser,
) -> Result<()> {
    use muselens_client_engine::browser::scripts;
    for (index, mode) in ["visible", "wrong_owner", "aria_hidden", "inert"]
        .into_iter()
        .enumerate()
    {
        fixture_stage(browser, FixtureStage::ScrollCase(index)).await?;
        let setup = format!(
            "({PROFILE_COUNT_FIXTURE})({});",
            json!({"stats":"<li>123 posts</li>","owner":if mode=="wrong_owner"{"other_profile"}else{"fixture_profile"},"route":"/fixture_profile/","headerless":false})
        );
        browser.evaluate(&setup).await?;
        settle_fixture_scroll(browser, 0.0).await?;
        if matches!(mode, "aria_hidden" | "inert") {
            let attribute = if mode == "inert" {
                "inert"
            } else {
                "aria-hidden"
            };
            browser.evaluate(&format!("(()=>{{const main=document.querySelector('main');const wrapper=document.createElement('div');wrapper.setAttribute({},'true');main.replaceWith(wrapper);wrapper.append(main);return 'ready';}})()", json!(attribute))).await?;
        }
        let target = if mode == "visible" {
            Some(fixture_number(&browser.evaluate("String(Math.min(Math.max(0,document.scrollingElement.scrollHeight-innerHeight),Math.max(0,window.scrollY)+innerHeight*0.85))").await?)?)
        } else {
            None
        };
        let observed = browser
            .evaluate(&scripts::scroll("fixture_profile")?)
            .await?;
        if mode == "visible" {
            if observed != "scrolled" {
                return Err(Error::new(Kind::Protocol));
            }
            let target = target.ok_or_else(|| Error::new(Kind::Protocol))?;
            if target <= 0.0 {
                return Err(Error::new(Kind::Protocol));
            }
            settle_fixture_scroll(browser, target).await?;
        } else {
            let at_origin = browser.evaluate("String(window.scrollY === 0)").await? == "true";
            if mode == "wrong_owner" {
                fixture_stage(
                    browser,
                    FixtureStage::WrongOwnerReturn(observed == "wrong_page"),
                )
                .await?;
                fixture_stage(browser, FixtureStage::WrongOwnerOrigin(at_origin)).await?;
            }
            if observed
                != if mode == "wrong_owner" {
                    "wrong_page"
                } else {
                    "loading"
                }
                || !at_origin
            {
                return Err(Error::new(Kind::Protocol));
            }
        }
    }
    Ok(())
}
fn fixture_number(value: &str) -> Result<f64> {
    let number = value
        .parse::<f64>()
        .map_err(|_| Error::new(Kind::Protocol))?;
    if !number.is_finite() || !(0.0..=1_000_000.0).contains(&number) {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(number)
}
/// Isolate fixture cases by proving completion, rather than observing only the
/// first pixel of a previously admitted smooth scroll. No production pace changes.
async fn settle_fixture_scroll(
    browser: &muselens_client_engine::browser::Browser,
    target: f64,
) -> Result<()> {
    let mut previous = None;
    for _ in 0..40 {
        let position = fixture_number(&browser.evaluate("String(window.scrollY)").await?)?;
        let reached = if target == 0.0 {
            position == 0.0
        } else {
            position > 0.0 && (position - target).abs() <= 1.0
        };
        if reached && previous == Some(position) {
            return Ok(());
        }
        previous = reached.then_some(position);
        browser.wait(0.025).await?;
    }
    Err(Error::new(Kind::Protocol))
}
async fn exercise_profile_counts(
    browser: &mut muselens_client_engine::browser::Browser,
) -> Result<u64> {
    use muselens_client_engine::browser::{scripts, validate_grid};
    use muselens_client_engine::progress::Update;
    let cases = [
        ("<li>123 posts</li>", Some(123), false, false, false),
        ("<li>12,345 posts</li>", Some(12345), false, false, false),
        ("<li>게시물 12,345</li>", Some(12345), false, false, false),
        ("<li>게시물 0개</li>", Some(0), false, false, false),
        ("<li>0 posts</li>", Some(0), false, false, false),
        (
            "<li><span>123</span><span>posts</span></li>",
            Some(123),
            false,
            false,
            false,
        ),
        (
            "<li><span>게시물</span><span>123</span></li>",
            Some(123),
            false,
            false,
            false,
        ),
        (
            "<div><span>게시물</span><span>1,234</span></div>",
            Some(1234),
            false,
            false,
            false,
        ),
        (
            "<li>12,345 followers</li><li>100 following</li>",
            None,
            false,
            false,
            false,
        ),
        (
            "<li>12.3K posts</li><li>게시물 1.2만</li>",
            None,
            false,
            false,
            false,
        ),
        ("<li>12.3 posts</li>", None, false, false, false),
        (
            "<li>12,34 posts</li><li>1,234.567 posts</li>",
            None,
            false,
            false,
            false,
        ),
        (
            "<li hidden>123 posts</li><li style='opacity:0'>456 posts</li><li aria-hidden='true'>789 posts</li>",
            None,
            false,
            false,
            false,
        ),
        (
            "<li>123 posts</li><li><span>123</span> posts</li>",
            Some(123),
            false,
            false,
            false,
        ),
        (
            "<li>123 posts</li><li>124 posts</li>",
            None,
            false,
            false,
            false,
        ),
        (
            "<li>123 posts 456 followers</li><span>321 posts</span>",
            None,
            false,
            false,
            false,
        ),
        ("<li>1,000,000,001 posts</li>", None, false, false, false),
        ("<li>123 posts</li>", None, true, false, false),
        ("<li>123 posts</li>", None, false, true, false),
        ("<li>123 posts</li>", None, false, false, true),
    ];
    for (index, (markup, expected, wrong_owner, wrong_route, headerless)) in
        cases.into_iter().enumerate()
    {
        fixture_stage(browser, FixtureStage::CountCase(index)).await?;
        let setup = format!(
            "({PROFILE_COUNT_FIXTURE})({});",
            json!({"stats":markup,"owner":if wrong_owner{"other_profile"}else{"fixture_profile"},"route":if wrong_route{"/other_profile/"}else{"/fixture_profile/"},"headerless":headerless})
        );
        if browser.evaluate(&setup).await? != "ready" {
            return Err(Error::new(Kind::Protocol));
        }
        let observed = browser.json(&scripts::grid("fixture_profile")?).await?;
        if wrong_owner || wrong_route {
            if observed["kind"] != "wrong_page" {
                return Err(Error::new(Kind::Protocol));
            }
            continue;
        }
        let grid = validate_grid(&observed, "fixture_profile")?;
        if grid.profile_post_count != expected {
            return Err(Error::new(Kind::Protocol));
        }
        browser
            .pipe
            .progress(Update::ProfileTotal(grid.profile_post_count))
            .await?;
    }
    fixture_stage(browser, FixtureStage::CountStaleHeader).await?;
    let stale_header = format!(
        "({PROFILE_COUNT_FIXTURE})({});",
        json!({"stats":"<li>123 posts</li>","owner":"fixture_profile","route":"/fixture_profile/","headerless":false,"header_owner":"other_profile"})
    );
    browser.evaluate(&stale_header).await?;
    let stale_observation = browser.json(&scripts::grid("fixture_profile")?).await?;
    if validate_grid(&stale_observation, "fixture_profile")?
        .profile_post_count
        .is_some()
    {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(cases.len() as u64 + 1)
}
const PROFILE_COUNT_FIXTURE: &str = r#"config => {
    document.head.replaceChildren();
    const canonical = document.createElement('link');
    canonical.rel = 'canonical'; canonical.href = 'https://www.instagram.com/' + config.owner + '/';
    const style = document.createElement('style');
    style.textContent = 'body{margin:0}main{display:block;min-height:1200px;padding:20px}header,section{display:block;width:450px}li,div{min-height:24px}';
    document.head.append(canonical,style);
    document.documentElement.lang = 'en';
    const tag = config.headerless ? 'section' : 'header';
    const headerOwner = config.header_owner || 'fixture_profile';
    document.body.innerHTML = '<main><'+tag+'><a href="/'+headerOwner+'/">'+headerOwner+'</a><ul>'+config.stats+'</ul></'+tag+'></main>';
    history.replaceState({},'',config.route);
    window.scrollTo(0,0);
    return 'ready';
}"#;
const PREPARE_FIXTURE: &str = r#"(() => {
    if (!window.__nativeWorkerFixture) {
        window.__nativeWorkerFixture = {
            nodes: Array.from(document.body.childNodes),
            headNodes: Array.from(document.head.childNodes),
            language: document.documentElement.getAttribute('lang'),
            route: location.href,
            scrollX: window.scrollX,
            scrollY: window.scrollY,
            probe: window.InstagramProbe
        };
    }
    const saved = window.__nativeWorkerFixture;
    document.head.replaceChildren(...saved.headNodes);
    if (saved.language === null) document.documentElement.removeAttribute('lang');
    else document.documentElement.setAttribute('lang',saved.language);
    history.replaceState({},'',saved.route);
    window.fixtureRender('transparentOverlay');
    document.querySelector('article header a').href = '/fixture_profile/';
    const image = document.querySelector('#mainPhoto');
    Object.defineProperty(image, 'currentSrc', {
        get: () => 'https://scontent.cdninstagram.com/offline-fixture.jpg'
    });
    return 'ready';
})()"#;
const RESTORE_FIXTURE: &str = r#"(() => {
    const saved = window.__nativeWorkerFixture;
    if (saved) {
        document.body.replaceChildren(...saved.nodes);
        document.head.replaceChildren(...saved.headNodes);
        if (saved.language === null) document.documentElement.removeAttribute('lang');
        else document.documentElement.setAttribute('lang',saved.language);
        history.replaceState({}, '', saved.route);
        window.scrollTo(saved.scrollX,saved.scrollY);
        if (saved.probe) window.InstagramProbe = saved.probe;
        else delete window.InstagramProbe;
        delete window.__nativeWorkerFixture;
    }
    return 'restored';
})()"#;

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
