//! Collection jobs: see them and end them.
use super::{client::Server, routes};
use crate::{
    outcome::{Done, Exit, Failure, Out, agreed},
    shared::show::{self, text},
};
use muselens_terminal::{Consent, Pages};
use serde_json::{Value, json};
use uuid::Uuid;

/// The most waiting jobs that the server ends at once.
const TOGETHER: usize = muselens_core::services::control::MAX_QUEUE_CANCEL_JOBS;

#[derive(clap::Subcommand)]
pub(super) enum Jobs {
    /// 끝나지 않은 작업, 또는 --history로 끝난 작업
    List {
        /// 끝난 작업
        #[arg(long)]
        history: bool,
        /// 이 프로필의 작업만
        #[arg(long)]
        profile: Option<String>,
        #[command(flatten)]
        pages: Pages,
    },
    /// 작업 끝내기. 끝낸 작업은 이어 할 수 없고, 받은 사진은 남습니다
    Cancel {
        /// 작업의 번호, 여럿도 됩니다
        #[arg(
            required_unless_present = "all_waiting",
            conflicts_with = "all_waiting"
        )]
        jobs: Vec<Uuid>,
        /// 기다리거나 멈춘 작업 모두
        #[arg(long)]
        all_waiting: bool,
        /// --all-waiting을 이 프로필만
        #[arg(long, requires = "all_waiting")]
        profile: Option<String>,
        #[command(flatten)]
        yes: Consent,
    },
}

/// The state of a job, and why it is not further. The server says the reason in English, for
/// `--json` too. One of another server is shown as it is.
pub(super) fn state(job: &Value) -> String {
    match job["state"].as_str() {
        Some("queued") => "기다림",
        Some("paused") => "일시정지",
        Some("leased") => "곧 시작",
        Some("running") => "받는 중",
        Some("processing") => "서버가 저장 마무리 중",
        Some("succeeded") => "끝남",
        Some("failed") => "실패",
        Some("cancelled") => "그만둠",
        _ => return text(&job["state"]),
    }
    .into()
}

fn why(job: &Value) -> String {
    match job["wait_reason"].as_str() {
        Some("Cancel requested. Waiting for the attempt to settle.") => "그만두는 중",
        Some("Browser lease expired. Waiting for recovery.") => "컴퓨터가 답하지 않음",
        Some("The profile is unavailable for server jobs.") => "꺼졌거나 뺀 프로필",
        Some("The pinned photo archive is disabled.") => "사진 저장소가 꺼져 있음",
        Some("Waiting for the server to verify the photo archive again.") => "NAS 확인을 기다림",
        Some("Waiting for the next eligible start.") => "다시 시작할 때를 기다림",
        Some("Waiting for a browser client to claim this job.") => "맡을 컴퓨터를 기다림",
        Some("Waiting for the browser client to start.") => "컴퓨터가 시작하는 중",
        Some("Waiting for server processing to settle.") => "사진 저장이 끝나기를 기다림",
        _ => return text(&job["wait_reason"]),
    }
    .into()
}

fn table(jobs: &[Value]) -> String {
    show::table(
        &[
            ("작업", &|row| text(&row["id"])),
            ("프로필", &|row| text(&row["pinned_username"])),
            ("상태", &state),
            ("이유", &why),
            ("다시 시작", &|row| text(&row["retry_at"])),
            ("만든 때", &|row| text(&row["created_at"])),
        ],
        jobs,
    )
}

/// `pages` of jobs, newest first, or every page when it is 0.
async fn read(
    server: &Server,
    history: bool,
    profile: Option<&str>,
    pages: Pages,
) -> Result<Vec<Value>, Failure> {
    let mut query = vec![];
    if history {
        query.push(("view", "history"));
    }
    if let Some(profile) = profile {
        query.push(("profile", profile));
    }
    let mut request = server.to(routes::JOBS).pairs(&query);
    let mut found = Vec::new();
    for _ in pages.each() {
        let mut page = request.done().await?;
        let Value::Array(jobs) = page["jobs"].take() else {
            return Err(Failure::unexpected("작업을 읽지 못했습니다."));
        };
        found.extend(jobs);
        // The next page is known by its whole address.
        let older = page["older_url"]
            .as_str()
            .and_then(|url| url.strip_prefix(routes::JOBS.path));
        match older {
            Some(query) => {
                request = server.to(routes::JOBS).query(query);
            }
            None => break,
        }
    }
    Ok(found)
}

fn is(job: &Value, states: &[&str]) -> bool {
    job["state"]
        .as_str()
        .is_some_and(|state| states.contains(&state))
}

fn id(job: &Value) -> &str {
    job["id"].as_str().unwrap_or_default()
}

pub(super) async fn run(server: &Server, command: Jobs, out: &Out) -> Done {
    match command {
        Jobs::List {
            history,
            profile,
            pages,
        } => {
            let jobs = read(server, history, profile.as_deref(), pages).await?;
            out.tell(&json!({"jobs": jobs}), || table(&jobs));
            Ok(())
        }
        Jobs::Cancel {
            jobs,
            all_waiting,
            profile,
            yes,
        } => {
            let active = read(server, false, profile.as_deref(), Pages { pages: 0 }).await?;
            let chosen = if all_waiting {
                active
                    .into_iter()
                    .filter(|job| is(job, &["queued", "paused"]) && !blocked(job))
                    .collect()
            } else {
                jobs.iter()
                    .map(|wanted| {
                        let wanted = wanted.to_string();
                        active
                            .iter()
                            .find(|job| id(job) == wanted)
                            .cloned()
                            .ok_or_else(|| {
                                Failure::new(
                                    Exit::Refused,
                                    "unknown_job",
                                    format!("끝나지 않은 작업 가운데 {wanted}이(가) 없습니다."),
                                )
                            })
                    })
                    .collect::<Result<Vec<_>, _>>()?
            };
            cancel(server, &chosen, yes, out).await
        }
    }
}

fn blocked(job: &Value) -> bool {
    job["can_cancel"] != true || !job["queue_cancel_blocker"].is_null()
}

async fn cancel(server: &Server, jobs: &[Value], yes: Consent, out: &Out) -> Done {
    let stuck: Vec<_> = jobs.iter().filter(|job| blocked(job)).cloned().collect();
    if !stuck.is_empty() {
        return Err(Failure::new(
            Exit::Refused,
            "jobs_blocked",
            "아직 저장이나 확인이 끝나지 않아 끝낼 수 없는 작업이 있습니다.",
        )
        .with(json!({"jobs": stuck})));
    }
    if jobs.is_empty() {
        out.tell(&json!({"cancelled": []}), || "끝낼 작업이 없습니다.".into());
        return Ok(());
    }
    agreed(
        yes,
        format!("작업 {}개를 끝냅니다. 이어 할 수 없게 됩니다.", jobs.len()),
        json!({"jobs": jobs}),
    )?;
    let (running, waiting): (Vec<_>, Vec<_>) =
        jobs.iter().partition(|job| is(job, &["leased", "running"]));
    let nothing: [(&str, &str); 0] = [];
    for job in running {
        server
            .to(routes::JOB_CANCEL)
            .id(id(job))
            .form(nothing)
            .done()
            .await?;
        ended(out, job);
    }
    for jobs in waiting.chunks(TOGETHER) {
        let plan = server
            .to(routes::QUEUE_CANCEL_PLAN)
            .form(jobs.iter().map(|job| ("job_id", id(job))))
            .send()
            .await?;
        let plan = changed_meanwhile(plan)?;
        let known = |name: &str| plan[name].as_str().unwrap_or_default().to_owned();
        let done = server
            .to(routes::QUEUE_CANCEL)
            .form([
                ("selection_json", known("selection_json")),
                ("review_proof", known("review_proof")),
                ("confirm", "cancel_queued_jobs".into()),
            ])
            .send()
            .await?;
        changed_meanwhile(done)?;
        jobs.iter().for_each(|job| ended(out, job));
    }
    Ok(())
}

fn ended(out: &Out, job: &Value) {
    let facts = json!({"cancelled": job["id"], "profile": job["pinned_username"]});
    out.tell(&facts, || {
        format!("끝냄: {} {}", id(job), text(&job["pinned_username"]))
    });
}

fn changed_meanwhile(reply: super::client::Reply) -> Result<Value, Failure> {
    if reply.status == 409 && reply.facts["blocked"] == true {
        return Err(Failure::new(
            Exit::Refused,
            "jobs_changed",
            "그 사이에 작업이 바뀌어 끝내지 않았습니다. jobs list로 다시 확인하세요.",
        ));
    }
    reply.done()
}
