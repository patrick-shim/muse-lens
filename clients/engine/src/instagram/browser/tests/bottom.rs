//! The end of a profile, and rows that arrive late.
use super::*;

#[derive(Clone, Copy)]
enum DiscoveryBottomCase {
    DelayedRows,
    FinalReadRows,
    IntermediateScrollRows,
    Stable,
    Cancelled,
    Budget,
    CountOnly,
    CoverageOnly,
}

#[expect(clippy::too_many_lines, reason = "one story, told in order")]
async fn discovery_bottom_case(case: DiscoveryBottomCase) {
    use crate::{
        records::journal::Journal,
        server::lease::Lease,
        test_http::{Peer, Reply as HttpReply, claim},
    };
    use std::os::unix::fs::PermissionsExt;
    use uuid::Uuid;

    let job = claim(Uuid::new_v4());
    let root = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let journal = Arc::new(Journal::open(root.path().join("journal.json")).unwrap());
    journal
        .begin(job.campaign_id, Some(PROFILE.into()), &"a".repeat(64))
        .unwrap();
    journal
        .checkpoint(
            job.campaign_id,
            job.job_id,
            job.run_id,
            job.lease_expires_at.utc(),
        )
        .unwrap();
    let accepted = |code: &str, id: i64| {
        json!({"accepted":[{"shortcode":code,"post_id":id,
            "disposition":"new","frontier_member":false}],"scan_state":"accepting","duplicate":false})
    };
    let has_rows = matches!(
        case,
        DiscoveryBottomCase::DelayedRows
            | DiscoveryBottomCase::FinalReadRows
            | DiscoveryBottomCase::IntermediateScrollRows
    );
    let succeeds = has_rows
        || matches!(
            case,
            DiscoveryBottomCase::Stable
                | DiscoveryBottomCase::CountOnly
                | DiscoveryBottomCase::CoverageOnly
        );
    let mut replies = vec![
        HttpReply::Json(
            200,
            json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
        ),
        HttpReply::Json(200, accepted("First", 1)),
    ];
    if has_rows {
        replies.push(HttpReply::Json(200, accepted("Late", 2)));
    }
    if succeeds {
        replies.push(HttpReply::Json(
            200,
            json!({"accepted":[],"scan_state":"accepting","duplicate":false}),
        ));
        let codes = if has_rows {
            vec!["First", "Late"]
        } else {
            vec!["First"]
        };
        replies.push(HttpReply::Json(
            200,
            json!({
                "job_id":job.job_id,"run_id":job.run_id,"fence_generation":job.fence_generation,
                "scope_total":codes.len(),"history_terminal_count":0,"ownership_skipped_count":0,"acquisition_skipped_count":0,"next_after_post_id":null,
                "coverage_closed":false,"unresolved_count":0,
                "posts":codes.iter().enumerate().map(|(index,code)|json!({
                    "post_id":index+1,"shortcode":code,
                    "canonical_url":format!("https://www.instagram.com/p/{code}/"),
                    "discovery_position":index+1,"membership_state":"verified"})).collect::<Vec<_>>()
            }),
        ));
    }
    let peer = Peer::start(replies, Uuid::new_v4()).await;
    let cancellation = Cancellation::default();
    let mut lease = Lease::start(
        peer.client.clone(),
        job.clone(),
        journal.clone(),
        cancellation.clone(),
        0,
        0.0,
        0.0,
    )
    .await
    .unwrap();
    let cancel_at_read = cancellation.clone();
    let grid_script = scripts::grid(PROFILE).unwrap();
    let scroll_script = scripts::scroll(PROFILE).unwrap();
    let expected_scroll = scroll_script.clone();
    let mut reads = 0;
    let driver = Driver::new(move |request| {
        let script = request["args"]["script"].as_str().unwrap_or("");
        if script == *scripts::STATUS {
            Some(Reply::json(status("/fixture_profile/")))
        } else if script == scripts::search(PROFILE, "up").unwrap() {
            Some(Reply::text("edge"))
        } else if script == expected_scroll {
            Some(Reply::text(
                if matches!(case, DiscoveryBottomCase::IntermediateScrollRows) && reads == 1 {
                    "scrolled"
                } else {
                    "bottom"
                },
            ))
        } else if script == grid_script {
            reads += 1;
            let late = match case {
                DiscoveryBottomCase::DelayedRows => reads >= 4,
                DiscoveryBottomCase::FinalReadRows | DiscoveryBottomCase::Budget => reads >= 3,
                DiscoveryBottomCase::IntermediateScrollRows => (2..=3).contains(&reads),
                _ => false,
            };
            if matches!(case, DiscoveryBottomCase::Cancelled) && reads == 3 {
                cancel_at_read.cancel();
            }
            let mut grid = if matches!(case, DiscoveryBottomCase::IntermediateScrollRows) {
                // Both movement samples contain the newly mounted tile.
                // The fresh post-dwell read has already lost it.
                let mut grid = sized_grid(if reads == 1 { 0.0 } else { 680.0 }, 1480.0);
                grid["profilePostCount"] = json!(2);
                grid
            } else {
                sized_grid(0.0, 800.0)
            };
            let codes = if late {
                vec!["First", "Late"]
            } else {
                vec!["First"]
            };
            grid["links"] = json!(
                codes
                    .iter()
                    .map(|code| format!("https://www.instagram.com/p/{code}/"))
                    .collect::<Vec<_>>()
            );
            grid["observations"] = json!(
                codes
                    .iter()
                    .map(|code| json!({
                "url":format!("https://www.instagram.com/p/{code}/"),"pin_state":"unpinned",
                "owner":PROFILE,"ownership":"exact_profile_grid"}))
                    .collect::<Vec<_>>()
            );
            grid["postObservationCount"] = json!(codes.len());
            if matches!(case, DiscoveryBottomCase::CountOnly) && reads == 3 {
                grid["profilePostCount"] = json!(2);
            }
            if matches!(case, DiscoveryBottomCase::CoverageOnly) && reads >= 3 {
                grid["coverageIncomplete"] = json!(true);
            }
            let mut reply = Reply::json(grid);
            if matches!(
                case,
                DiscoveryBottomCase::FinalReadRows | DiscoveryBottomCase::CountOnly
            ) && reads == 3
            {
                reply.delay = Duration::from_millis(35);
            }
            Some(reply)
        } else {
            None
        }
    });
    let mut configured = unpaced();
    configured.automation = 0.2;
    configured.navigation = 0.2;
    configured.media = 0.02;
    configured.idle_checks = 1;
    if matches!(case, DiscoveryBottomCase::IntermediateScrollRows) {
        configured.scroll_delay = 0.035;
    }
    configured.max_scrolls = if matches!(case, DiscoveryBottomCase::Budget) {
        2
    } else {
        10
    };
    let mut browser = Browser::begin(
        driver.pipe.clone(),
        configured,
        lease.browser_cancellation(),
    )
    .await
    .unwrap();
    let result = discovery::discover(
        &mut browser,
        &peer.client,
        &job,
        &journal,
        &lease,
        (None, false),
        &async |_, _| Ok(()),
    )
    .await
    .map(|(work, _)| work);
    let result = if matches!(case, DiscoveryBottomCase::CoverageOnly) {
        let mut observed = result.unwrap();
        assert_eq!(
            discovery::close(
                &mut observed,
                &peer.client,
                &job,
                &journal,
                &browser.settings,
                &lease,
                &driver.pipe
            )
            .await
            .unwrap_err()
            .kind,
            Kind::IncompleteWork
        );
        Ok(observed)
    } else {
        result
    };
    lease.stop().await.unwrap();
    match case {
        DiscoveryBottomCase::Cancelled => assert_eq!(result.err().unwrap().kind, Kind::Stopped),
        DiscoveryBottomCase::Budget => assert_eq!(result.err().unwrap().kind, Kind::Grid),
        DiscoveryBottomCase::CountOnly => {
            let observed = result.unwrap();
            assert!(!observed.coverage_closed);
            assert_eq!(observed.shortcodes, vec!["First"]);
            assert_eq!(browser.known_profile_post_count(), Some(2));
            // Later unknown header reads retain context; they do not
            // manufacture a new scope denominator or coverage closure.
            assert_eq!(browser.grid().await.unwrap().profile_post_count, None);
            assert_eq!(browser.known_profile_post_count(), Some(2));
        }
        _ => {
            let observed = result.unwrap();
            assert_eq!(observed.scope_total, if has_rows { 2 } else { 1 });
            assert_eq!(
                observed.shortcodes,
                if has_rows {
                    vec!["Late", "First"]
                } else {
                    vec!["First"]
                }
            );
        }
    }
    let captured = peer.finish().await;
    let final_batches = captured
        .iter()
        .filter(|record| record.body["scan"]["final_batch"] == true)
        .collect::<Vec<_>>();
    assert!(final_batches.is_empty());
    if let Some(final_batch) = final_batches.first() {
        assert_eq!(final_batch.body["scan"]["reached_end"], true);
    }
    assert!(
        driver
            .messages()
            .iter()
            .any(|message| message.starts_with("Waiting for discovery grid:"))
    );
    assert_eq!(driver.count_op("reload"), 0);
    if matches!(case, DiscoveryBottomCase::Budget) {
        assert_eq!(driver.count_script(&scroll_script), 1);
    }
    if matches!(case, DiscoveryBottomCase::IntermediateScrollRows) {
        let registered: Vec<_> = captured
            .iter()
            .filter(|record| record.body["scan"]["final_batch"] == false)
            .flat_map(|record| record.body["posts"].as_array().unwrap())
            .map(|post| {
                (
                    post["shortcode"].as_str().unwrap(),
                    post["position"].as_i64().unwrap(),
                )
            })
            .collect();
        assert_eq!(registered, vec![("First", 1), ("Late", 2)]);
        assert_eq!(
            driver.count_script(&scroll_script),
            2,
            "new intermediate membership resets idle"
        );
    }
    if !matches!(case, DiscoveryBottomCase::Cancelled) {
        browser.close().await.unwrap();
    }
}

#[tokio::test]
async fn finite_scope_bottom_growth_preserves_primary_coverage_refusal() {
    discovery_bottom_case(DiscoveryBottomCase::CoverageOnly).await;
}

#[tokio::test]
async fn finite_scope_bottom_header_context_allows_early_verified_worklist() {
    discovery_bottom_case(DiscoveryBottomCase::CountOnly).await;
}

#[tokio::test]
async fn discovery_bottom_wait_registers_delayed_rows_in_the_same_pass() {
    discovery_bottom_case(DiscoveryBottomCase::DelayedRows).await;
}

#[tokio::test]
async fn discovery_bottom_wait_keeps_growth_from_the_final_admitted_read() {
    discovery_bottom_case(DiscoveryBottomCase::FinalReadRows).await;
}

#[tokio::test]
async fn discovery_scroll_registers_a_validated_tile_missing_after_dwell() {
    discovery_bottom_case(DiscoveryBottomCase::IntermediateScrollRows).await;
}

#[tokio::test]
async fn discovery_bottom_wait_confirms_stable_bottom_before_closing() {
    discovery_bottom_case(DiscoveryBottomCase::Stable).await;
}

#[tokio::test]
async fn discovery_bottom_wait_cancellation_does_not_close_discovery() {
    discovery_bottom_case(DiscoveryBottomCase::Cancelled).await;
}

#[tokio::test]
async fn discovery_bottom_wait_does_not_extend_the_scan_budget() {
    discovery_bottom_case(DiscoveryBottomCase::Budget).await;
}

#[tokio::test]
async fn final_bottom_read_can_make_target_available_without_a_reload() {
    let grid_script = scripts::grid(PROFILE).unwrap();
    let anchor = scripts::anchor(PROFILE, "Target", false).unwrap();
    let click = scripts::anchor(PROFILE, "Target", true).unwrap();
    let expected_click = click.clone();
    let mut reads = 0;
    let mut appeared = false;
    let mut clicked = false;
    let driver = Driver::new(move |request| {
        let script = request["args"]["script"].as_str().unwrap_or("");
        if script == *scripts::STATUS {
            Some(Reply::json(status(if clicked {
                "/p/Target/"
            } else {
                "/fixture_profile/"
            })))
        } else if script == grid_script {
            reads += 1;
            let mut reply = Reply::json(sized_grid(0.0, if appeared { 2000.0 } else { 800.0 }));
            if reads == 2 {
                appeared = true;
                reply = Reply::json(sized_grid(0.0, 2000.0));
                reply.delay = Duration::from_millis(30);
            }
            Some(reply)
        } else if script == anchor {
            Some(Reply::text(if appeared { "found" } else { "not_found" }))
        } else if script == expected_click {
            assert!(
                appeared,
                "The final read must still be followed by a verified click"
            );
            clicked = true;
            Some(Reply::text("clicked"))
        } else {
            None
        }
    });
    let mut configured = settings();
    configured.navigation = 0.2;
    configured.media = 0.02;
    let mut browser = Browser::begin(driver.pipe.clone(), configured, Cancellation::default())
        .await
        .unwrap();
    browser.open_post("Target").await.unwrap();
    assert_eq!(driver.count_script(&click), 1);
    assert_eq!(driver.count_op("reload"), 0);
    assert_eq!(driver.count_op("navigate"), 0);
    assert!(driver.messages().iter().all(|message| {
        !message.starts_with("Waiting for profile grid: reloading the exact profile once")
    }));
    browser.close().await.unwrap();
}
