//! New posts through the real repositories: which posts are covered, when a scan may
//! stop, and that no post is missed. Ignored, explicitly socket-gated synthetic rows.
mod answers;
mod jobs;
mod left_lists;
mod old_work;
mod resuming;
mod scans;
mod strangers;
mod visits;
mod world;
use self::{
    answers::*, jobs::*, left_lists::*, old_work::*, resuming::*, scans::*, strangers::*,
    visits::*, world::*,
};
use chrono::{DateTime, Duration, SecondsFormat, TimeZone, Utc};
use muselens_core::{
    base::refusals::Refusal,
    collection::{
        chosen::ChosenStore,
        coverage::{LoadedPost, NextStep, Pin, ScanMode, next_step},
    },
    contracts::{
        Validate,
        agents::*,
        chosen::{ChosenChange, Every},
        discovery::*,
        jobs::*,
        pace::PaceAskRequest,
    },
    services::control::*,
    setup::configuration::{ValidatedConfiguration, default_configuration},
};
use muselens_postgres::{
    archive::archives::ArchiveRegistryRepository,
    base::schema::BrowserCapacity,
    collection::{
        chosen::ChosenRepository,
        discovery::DiscoveryRepository,
        jobs::{JobAdministrationRepository, JobRepository},
        pace::PaceRepository,
        posts::PostRepository,
        reopened_posts::Reopened,
    },
    computers::agents::{AgentAdministrationRepository, AgentRepository},
    photos::worker::{jobs::JobFinalizer, registry::WorkerRegistry},
    profiles::{configurations::ConfigurationRepository, directory::ProfileRepository},
};
use serde_json::{Value, json};
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

struct Random(u64);
impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % limit
    }
}
/// The histories of the design simulation with everything that ends a scan early:
/// interruptions, late posts, skips, post limits, moved ranges and older jobs resumed.
async fn random_histories_miss_no_post(world: &World) {
    let (mut heads, mut to_the_end) = (0, 0);
    let (mut published_late, mut seen_as_late) = (0, 0);
    for seed in 1..=8_u64 {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut profile = world.profile(&format!("random_{seed}")).await;
        profile.reads_anew = seed % 2 == 1;
        let length = 40 + random.below(40);
        let mut feed = posts(&format!("Random{seed}x"), length);
        let mut added = 0;
        let mut campaign = Uuid::new_v4();
        let mut resumed = false;
        let mut setting = json!({});
        // Seen by a scan that closed, while its job stopped before it opened all of them or left
        // them because of its limit.
        let mut unopened = HashSet::new();
        for round in 0..=10 {
            // The last run has no limit and no range, so every post has to be there.
            let last = round == 10;
            if last && resumed {
                let claim = profile.claim(campaign).await;
                profile.give_up(&claim).await;
                (campaign, resumed) = (Uuid::new_v4(), false);
            }
            let per_load = [12, 24, 48][random.below(3)];
            let mut fresh = |count: usize, random: &mut Random, skips: &mut HashSet<String>| {
                (0..count)
                    .map(|_| {
                        added += 1;
                        let code = format!("Random{seed}n{added}");
                        if random.below(8) == 0 {
                            skips.insert(code.clone());
                        }
                        Post {
                            code,
                            pin: Pin::Unpinned,
                            published: Utc::now(),
                        }
                    })
                    .collect::<Vec<_>>()
            };
            let count = random.below(20);
            for post in fresh(count, &mut random, &mut profile.skips) {
                feed.insert(0, post);
            }
            for _ in 0..random.below(3) {
                let at = random.below(feed.len());
                feed.remove(at);
            }
            if !resumed {
                setting = json!({});
                if !last && random.below(6) == 0 {
                    let from = feed[random.below(feed.len())].published;
                    let to = Utc::now() + Duration::days([-1, 2][random.below(2)]);
                    let day = |time| world.config.publication_date(&time).unwrap().to_string();
                    if day(from) <= day(to) {
                        setting["selection"] = json!({"date_from":day(from),"date_to":day(to)});
                    }
                }
                if !last && random.below(5) == 0 {
                    setting["run"] = json!({"post_limit":1+random.below(12)});
                }
                profile.overrides(setting.clone()).await;
            }
            let until = match random.below(6) {
                0 => Until::Loading,
                1 | 2 => Until::Worked(random.below(20)),
                _ => Until::Done,
            };
            let until = if last { Until::Done } else { until };
            let late = if random.below(3) == 0 {
                random.below(5)
            } else {
                0
            };
            let mut skips = std::mem::take(&mut profile.skips);
            // The posts have to be known before the run, so publish them ahead of time.
            let mut published = Utc::now();
            for mut post in fresh(late, &mut random, &mut skips) {
                post.published += Duration::milliseconds(300);
                published = post.published;
                feed.insert(0, post);
            }
            profile.skips = skips;
            let mut shown = feed.clone();
            for _ in 0..random.below(4) {
                let at = random.below(shown.len());
                let mut post = shown.remove(at);
                post.pin = Pin::Pinned;
                shown.insert(0, post);
            }
            let before = profile.handled.clone();
            let run = profile
                .run_on(campaign, per_load, until, || shown.clone())
                .await;
            // The next run may see them.
            if let Ok(left) = (published + Duration::milliseconds(50) - Utc::now()).to_std() {
                tokio::time::sleep(left).await;
            }
            // Covered means collected, skipped or older than the start that applies now.
            let mut merged = world.config.as_value().clone();
            if setting["selection"].is_object() {
                merged["selection"] = setting["selection"].clone();
            }
            let config = ValidatedConfiguration::new(merged).unwrap();
            let from = config.as_value()["selection"]["date_from"].as_str();
            for code in covered(&run.claim).unwrap().difference(&before) {
                let day = config.publication_date(&profile.published[code]).unwrap();
                assert!(
                    unopened.contains(code) || from.is_some_and(|from| *day.to_string() < *from),
                    "seed {seed}, round {round}: {code} is not covered"
                );
            }
            if run.mode == "head" && matches!(until, Until::Worked(_)) {
                unopened.extend(shown[..run.loaded].iter().map(|post| post.code.clone()));
            }
            unopened.extend(profile.unopened.drain());
            if until != Until::Done {
                resumed = random.below(2) == 0;
                if !resumed {
                    let claim = profile.claim(campaign).await;
                    profile.give_up(&claim).await;
                    campaign = Uuid::new_v4();
                }
                continue;
            }
            campaign = Uuid::new_v4();
            let continued = std::mem::take(&mut resumed);
            if run.mode == "head" {
                heads += 1;
                to_the_end += usize::from(run.loaded == shown.len());
            }
            let cutoff = run
                .claim
                .scope
                .as_ref()
                .unwrap()
                .published_at_or_before
                .utc();
            if late > 0 && !continued {
                published_late += 1;
                seen_as_late += usize::from(published > cutoff);
            }
            let limited = setting["run"]["post_limit"].is_number();
            let missed: Vec<_> = feed
                .iter()
                .filter(|post| {
                    let day = config.publication_date(&post.published).unwrap();
                    post.published <= cutoff
                        && config.select_post(day, 0).as_str() == "process"
                        && !profile.handled.contains(&post.code)
                })
                .map(|post| &post.code)
                .collect();
            assert!(
                limited || missed.is_empty(),
                "seed {seed}, round {round}: {} missed {missed:?}",
                run.mode
            );
        }
    }
    println!("{heads} runs for new posts, {to_the_end} of them to the end");
    println!("{seen_as_late} of {published_late} runs met a post that came after their start");
    assert!(
        seen_as_late * 2 > published_late,
        "The runs start too late to meet a post that comes during a run"
    );
    assert!(heads > 5 && to_the_end * 2 < heads);
}

/// The tests share one database with one active configuration.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
macro_rules! database_tests {
    ($($name:ident: $check:ident),+ $(,)?) => {$(
        #[tokio::test]
        #[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
        async fn $name() {
            let _turn = ONE_AT_A_TIME.lock().await;
            let world = World::connect().await;
            $check(&world).await;
            world.pool.close().await;
        }
    )+};
}
database_tests! {
    visits: a_profile_is_taken_in_visits,
    visit_cut: a_visit_that_was_cut_goes_on,
    visit_fails: a_post_that_fails_does_not_hold_the_visits,
    visit_list_left: a_visit_ends_before_its_list,
    visit_list_kept: only_a_list_that_nobody_read_yet_is_left,
    visit_late: a_post_of_the_next_visit_is_not_opened,
    visit_range: old_dates_are_opened_once,
    visit_apps: an_app_that_knows_no_visits_takes_all,
    visit_loading: a_visit_cut_while_its_list_loads_reads_the_top_again,
    visit_fifty: a_visit_cut_after_its_last_post_opens_no_more,
    visit_ending: a_visit_cut_before_its_end_only_ends,
    visit_given_up: a_visit_that_is_given_up_loses_nothing,
    visit_dark: a_computer_that_went_dark_opens_one_page_again,
    visit_two: two_computers_take_a_profile_one_after_the_other,
    visit_gone: a_post_that_cannot_be_opened_counts_in_the_visit,
    visit_again: a_post_that_is_opened_again_has_its_place_in_the_visit,
    visit_dates: the_dates_change_between_visits,
    visit_rescan: a_full_rescan_between_two_visits_takes_everything,
    visit_rescan_limit: a_full_rescan_with_a_limit_ends_and_leaves_the_rest,
    visit_again_fails: a_post_that_is_opened_again_in_vain_holds_no_visit,
    visit_limits: the_share_is_the_smaller_of_the_limit_and_fifty,
    visit_order: the_order_of_a_run_stays_the_same,
    visit_short_fails: a_post_that_fails_does_not_hold_a_short_visit,
    visit_others: a_post_of_somebody_else_counts_in_the_visit,
    visit_others_late: a_post_of_somebody_else_is_thrown_away_after_the_others_were_left,
    visit_soak: a_profile_survives_every_cut,
    visit_thousand: a_thousand_posts_survive_every_cut,
    stop_rule: the_server_checks_the_stop_rule,
    interrupted: an_interrupted_scan_covers_nothing,
    open_list: a_list_without_an_end_gives_its_posts,
    skipped: a_skipped_post_is_covered,
    undated: a_finished_post_without_a_date_stays_closed,
    cutoff: a_post_after_the_cutoff_is_collected_next,
    post_limit: a_post_limit_leaves_no_gap,
    limited_twice: a_limited_job_scans_twice,
    date_range: a_date_range_can_move,
    requested: a_requested_full_pass_is_repeated_until_one_closes,
    random_histories: random_histories_miss_no_post,
    begins: a_job_begins_when_it_starts,
    off: a_profile_that_is_off_is_skipped,
    chosen: a_run_of_all_leaves_out_what_a_computer_chose,
    cancelled: a_cancelled_job_leaves_no_post_behind,
    skipped_elsewhere: a_skip_of_another_job_is_of_a_verified_post,
    broken_answer: an_answer_that_breaks_the_contract_changes_nothing,
    others_post: a_post_of_another_account_only_waits,
    known_posts: known_posts_come_without_a_closed_list,
    named: a_computer_has_a_name_that_can_be_read,
    old_work: old_work_stands_in_nobodys_way,
    old_list: an_old_list_is_finished,
    old_run_of_all: a_run_of_all_leaves_out_nobody,
    old_shapes: today_leaves_no_new_shape,
    run_order: a_run_starts_with_profiles_that_need_only_new_posts,
    kept_place: every_end_of_a_run_keeps_the_place_in_the_list,
    taken_by_name: a_claim_by_name_ends_the_job_that_another_computer_started,
}
