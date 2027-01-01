//! Collection jobs: see them and end them.
use super::{client::Server, routes};
use crate::{
    outcome::{Done, Failure, Out, agreed},
    shared::show::{self, text},
};
use muselens_language::say;
use muselens_terminal::{Consent, Pages};
use serde_json::{Value, json};
use uuid::Uuid;

/// The most waiting jobs that the server ends at once.
const TOGETHER: usize = muselens_core::services::control::MAX_QUEUE_CANCEL_JOBS;

#[derive(clap::Subcommand)]
pub(super) enum Jobs {
    /// Collections that have not ended, or with --history those that have
    List {
        /// Those that have ended
        #[arg(long)]
        history: bool,
        /// Only those of this profile
        #[arg(long)]
        profile: Option<String>,
        #[command(flatten)]
        pages: Pages,
    },
    /// End collections. They cannot continue afterwards. The saved photos stay
    Cancel {
        /// Numbers of collections, also several
        #[arg(
            required_unless_present = "all_waiting",
            conflicts_with = "all_waiting"
        )]
        jobs: Vec<Uuid>,
        /// All that wait or are paused
        #[arg(long)]
        all_waiting: bool,
        /// With --all-waiting, only those of this profile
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
        Some("queued") => say!("In line"),
        Some("paused") => say!("Paused"),
        Some("leased") => say!("Starts soon"),
        Some("running") => say!("Collecting"),
        Some("processing") => say!("The server is saving the rest"),
        Some("succeeded") => match job["posts_left"].as_u64() {
            Some(count) => {
                return say!(
                    "Done, {count} post left for the next turn|Done, {count} posts left for the next turn",
                    count
                );
            }
            None => say!("Done"),
        },
        Some("failed") => say!("Failed"),
        Some("cancelled") => say!("Cancelled"),
        _ => return text(&job["state"]),
    }
    .into()
}

fn why(job: &Value) -> String {
    match job["wait_reason"].as_str() {
        Some("Cancel requested. Waiting for the attempt to settle.") => say!("Being cancelled"),
        Some("Browser lease expired. Waiting for recovery.") => {
            say!("The computer does not answer")
        }
        Some("The profile is unavailable for server jobs.") => {
            say!("The profile is off or was removed")
        }
        Some("The pinned photo archive is disabled.") => say!("The photo storage is turned off"),
        Some("Waiting for the server to verify the photo archive again.") => {
            say!("Waits for the check of the NAS")
        }
        Some("Waiting for the next eligible start.") => say!("Waits for the time to start again"),
        Some("Waiting for a browser client to claim this job.") => {
            say!("Waits for a computer to take it")
        }
        Some("Waiting for the browser client to start.") => say!("The computer is starting"),
        Some("Waiting for server processing to settle.") => {
            say!("Waits until the photos are saved")
        }
        _ => return text(&job["wait_reason"]),
    }
    .into()
}

fn table(jobs: &[Value]) -> String {
    show::table(
        &[
            (say!("Collection"), &|row| text(&row["id"])),
            (say!("Profile"), &|row| text(&row["pinned_username"])),
            (say!("State"), &state),
            (say!("Reason"), &why),
            (say!("Starts again"), &|row| text(&row["retry_at"])),
            (say!("Made at"), &|row| text(&row["created_at"])),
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
            return Err(Failure::unexpected(say!(
                "The collections could not be read."
            )));
        };
        found.extend(jobs);
        let Some(older) = page["older"].as_str() else {
            break;
        };
        let next = [&query[..], &[("older", older)]].concat();
        request = server.to(routes::JOBS).pairs(&next);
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
                                Failure::refused("unknown_job",
                                    say!("{wanted} is not among the collections that have not ended.", wanted),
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
        return Err(Failure::refused("jobs_blocked",
            say!("Some collections cannot be ended yet, because photos are still being saved or checked."),
        )
        .with(json!({"jobs": stuck})));
    }
    if jobs.is_empty() {
        out.tell(&json!({"cancelled": []}), || {
            say!("There is no collection to end.").into()
        });
        return Ok(());
    }
    agreed(
        yes,
        say!(
            "This ends {count} collection, which cannot continue afterwards.|This ends {count} collections, which cannot continue afterwards.",
            count = jobs.len()
        ),
        json!({"jobs": jobs}),
    )?;
    let (running, waiting): (Vec<_>, Vec<_>) =
        jobs.iter().partition(|job| is(job, &["leased", "running"]));
    for job in running {
        server
            .to(routes::JOB_CANCEL)
            .id(id(job))
            .json(json!({"request_id": Uuid::new_v4()}))
            .done()
            .await?;
        ended(out, job);
    }
    for jobs in waiting.chunks(TOGETHER) {
        // Each as it was shown: when one of them has changed since, none of them ends.
        let shown: Vec<_> = jobs
            .iter()
            .map(|job| {
                json!({"job_id": job["id"], "state": job["state"],
                    "latest_run_id": job["latest_run_id"],
                    "configuration_revision_id": job["configuration_revision_id"]})
            })
            .collect();
        let reply = server
            .to(routes::JOBS_CANCEL)
            .json(json!({"request_id": Uuid::new_v4(), "jobs": shown}))
            .send()
            .await?;
        if reply.status == 409 {
            return Err(Failure::refused(
                "jobs_changed",
                say!(
                    "The collections changed meanwhile, so none was ended. Look again with jobs list."
                ),
            ));
        }
        reply.done()?;
        jobs.iter().for_each(|job| ended(out, job));
    }
    Ok(())
}

fn ended(out: &Out, job: &Value) {
    let facts = json!({"cancelled": job["id"], "profile": job["pinned_username"]});
    out.tell(&facts, || {
        say!(
            "Ended: {number} {profile}",
            number = id(job),
            profile = text(&job["pinned_username"])
        )
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_visit_says_how_many_posts_it_left() {
        for (job, words) in [
            (json!({"state":"succeeded"}), "끝남"),
            (
                json!({"state":"succeeded","posts_left":120}),
                "끝남, 남은 120개는 다음 차례에",
            ),
            (json!({"state":"cancelled","posts_left":3}), "그만둠"),
        ] {
            assert_eq!(state(&job), words);
        }
    }
}
