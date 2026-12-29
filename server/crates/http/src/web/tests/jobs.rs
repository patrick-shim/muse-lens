//! The list of jobs and cancelling them.
use super::*;

#[test]
fn jobs_show_all_enabled_skips_even_when_no_jobs_were_scheduled() {
    let context = jobs_page_context(
        &parse_jobs_query(None).unwrap(),
        JobListPage {
            jobs: Vec::new(),
            all_enabled_schedule: Some(muselens_core::services::control::AllEnabledSchedule {
                campaign_id: Uuid::new_v4(),
                created_at: Utc::now(),
                scheduled_count: 0,
                skipped_profiles: vec!["existing.fixture".into()],
            }),
            newer: None,
            older: None,
        },
    );
    let html = templates()
        .unwrap()
        .get_template("jobs.html")
        .unwrap()
        .render(template_value(&context))
        .unwrap();
    assert!(html.contains("0 scheduled · 1 skipped"));
    assert!(html.contains("<li>@existing.fixture</li>"));
    assert!(!html.contains("id=\"queue-cleanup\""));
}

#[test]
fn jobs_show_queue_blockers_beside_selectable_jobs() {
    let env = templates().unwrap();
    let jobs = env.get_template("jobs.html").unwrap();
    let reasons = [
        (
            "browser_reserved",
            "A browser slot is still reserved for this job.",
        ),
        (
            "unsettled_assets",
            "Photo upload or receipt work is still unsettled.",
        ),
        (
            "unsettled_processing",
            "Server verification or publication is still pending.",
        ),
        (
            "state_changed",
            "This job is unavailable for queue cancellation.",
        ),
    ];
    let mut rows: Vec<_> = reasons
        .iter()
        .map(|(blocker, _)| {
            json!({
                "id": blocker,
                "state": "queued",
                "phase": "Waiting to start",
                "can_cancel": false,
                "pinned_username": "fixture",
                "created_at": "2026-11-17T00:00:00Z",
                "configuration_revision_number": 4,
                "configuration_revision_id": 7,
                "queue_cancel_blocker": blocker,
            })
        })
        .collect();
    rows.push(json!({
        "id": "selectable",
        "state": "queued",
        "phase": "Waiting to start",
        "can_cancel": true,
        "pinned_username": "fixture",
        "created_at": "2026-11-17T00:00:00Z",
        "configuration_revision_number": 4,
        "configuration_revision_id": 7,
    }));
    let html = jobs
        .render(template_value(&json!({
            "title":"Jobs","username":"fixture","csrf":"fixture",
            "jobs":rows,"active":true,"queue_cleanup_available":true,
            "query_suffix":"?profile=fixture",
        })))
        .unwrap();
    assert!(html.contains("action=\"/jobs/queue-cancel/confirm?profile=fixture\""));
    assert!(html.contains("name=\"job_id\" value=\"selectable\""));
    for (blocker, explanation) in reasons {
        assert!(html.contains(explanation));
        assert!(!html.contains(&format!("name=\"job_id\" value=\"{blocker}\"")));
    }
}

#[test]
fn queue_cancel_review_accepts_only_unique_bounded_canonical_job_ids() {
    let mut form = url::form_urlencoded::Serializer::new(String::new());
    form.append_pair("csrf_token", "fixture");
    let ids: Vec<_> = (1..=MAX_QUEUE_CANCEL_JOBS)
        .map(|i| Uuid::from_u128(i as u128))
        .collect();
    for id in &ids {
        form.append_pair("job_id", &id.to_string());
    }
    let full_form = form.finish();
    let (csrf, selection) = queue_cancel_review_fields(full_form.as_bytes()).unwrap();
    assert_eq!(csrf.required("csrf_token", 64).unwrap(), "fixture");
    assert_eq!(selection, ids);
    let id = "12345678-1234-1234-1234-123456789abc";
    for body in [
        "csrf_token=fixture".into(),
        "job_id=00000000-0000-0000-0000-000000000000".into(),
        format!("job_id={}", id.to_uppercase()),
        format!("job_id={id}&job_id={id}"),
        format!("job_id={id}&csrf_token=one&csrf_token=two"),
        format!("job_id={id}&state=queued"),
        format!("{full_form}&job_id={id}"),
    ] {
        assert!(queue_cancel_review_fields(body.as_bytes()).is_err());
    }
    assert!(queue_cancel_query(Some("view=history")).is_err());
}

#[test]
fn jobs_query_is_bounded_canonical_and_preserved_in_keyset_links() {
    let cursor = "1773741560123456.12345678-1234-1234-1234-123456789abc";
    let oldest = format!("view=history&profile=%40Owner.Name_&older={cursor}");
    let parsed = parse_jobs_query(Some(&oldest)).unwrap();
    assert_eq!(parsed.pinned_username.as_deref(), Some("owner.name_"));
    let url = jobs_url(
        parsed.view,
        parsed.pinned_username.as_deref(),
        parsed.position,
    );
    let canonical = url.strip_prefix("/jobs?").unwrap();
    assert_eq!(
        canonical,
        format!("view=history&profile=owner.name_&older={cursor}")
    );
    assert_eq!(parse_jobs_query(Some(canonical)).unwrap(), parsed);
    assert_eq!(parse_jobs_query(None).unwrap().view, JobListView::Active);
    assert!(
        parse_jobs_query(Some("profile="))
            .unwrap()
            .pinned_username
            .is_none()
    );
    for invalid in [
        "a=b",
        "view=both",
        "view=active&view=history",
        "profile=a&%70rofile=b",
        "profile=%40..",
        "profile=%zz",
        "profile=a%0a",
        "profile=%FF",
        "profile",
        "profile=owner&&view=active",
        "profile=a%26b",
        "older=0",
        "older=0.00000000-0000-0000-0000-000000000000",
        "older=-9223372036854775808.12345678-1234-1234-1234-123456789abc",
        "older=01773741560123456.12345678-1234-1234-1234-123456789abc",
        "older=1773741560123456.12345678-1234-1234-1234-123456789ABC",
    ] {
        assert!(parse_jobs_query(Some(invalid)).is_err(), "{invalid}");
    }
    assert!(parse_jobs_query(Some(&format!("older={cursor}&newer={cursor}"))).is_err());
    assert!(parse_jobs_query(Some(&"a".repeat(513))).is_err());
}

#[test]
fn jobs_refresh_preserves_the_view_and_cursor_without_reloading_automatically() {
    let cursor =
        parse_jobs_cursor("1773741560123456.12345678-1234-1234-1234-123456789abc").unwrap();
    for query in [
        None,
        Some("profile=fixture"),
        Some("view=history&profile=fixture"),
        Some("profile=fixture&older=1773741560123456.12345678-1234-1234-1234-123456789abc"),
    ] {
        let context = jobs_page_context(
            &parse_jobs_query(query).unwrap(),
            JobListPage {
                jobs: Vec::new(),
                all_enabled_schedule: None,
                older: Some(cursor),
                newer: None,
            },
        );
        let rendered = templates()
            .unwrap()
            .get_template("jobs.html")
            .unwrap()
            .render(template_value(&context))
            .unwrap();
        assert!(!rendered.contains("data-refresh"));
        let suffix = query.unwrap_or_default();
        let url = if suffix.is_empty() {
            "/jobs".into()
        } else {
            format!("/jobs?{suffix}")
        };
        assert_eq!(context["refresh_url"], url);
        assert!(rendered.contains(">Refresh</a>"));
    }
}
