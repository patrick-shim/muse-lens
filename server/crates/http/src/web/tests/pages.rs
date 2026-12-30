//! What the pages show and what their forms accept.
use super::*;

#[test]
fn administrative_controls_only_offer_supported_revocation_and_cancellation() {
    let env = templates().unwrap();
    let clients = env
        .get_template("clients.html")
        .unwrap()
        .render(template_value(&json!({
            "title":"Clients","username":"fixture","csrf":"fixture",
            "agents":[{"id":"active","name":"Active","enabled":true},
                      {"id":"revoked","name":"Revoked","enabled":false}]
        })))
        .unwrap();
    assert!(clients.contains("action=\"/clients/active/revoke\""));
    assert!(clients.contains("Revoke access"));
    assert!(!clients.contains("/clients/revoked/revoke"));
    assert!(!clients.contains("Enable client"));
    assert!(clients.contains("Enroll this client again"));
    assert!(clients.contains("unique client name"));
    for state in [
        "queued",
        "paused",
        "leased",
        "running",
        "processing",
        "succeeded",
        "failed",
        "cancelled",
    ] {
        let cancellable = ["queued", "paused", "leased", "running"].contains(&state);
        let queue_eligible = ["queued", "paused"].contains(&state);
        let jobs = env
            .get_template("jobs.html")
            .unwrap()
            .render(template_value(&json!({
                "title":"Jobs","username":"fixture","csrf":"fixture",
                "jobs":[{
                    "id":"owned","state":state,"can_cancel":cancellable,
                    "phase":"Fixture phase","created_at":"2026-11-15T12:00:00Z",
                    "pinned_username":"fixture","configuration_revision_id":7,
                    "configuration_revision_number":4
                }],
                "query_suffix":"?profile=fixture",
                "queue_cleanup_available":queue_eligible
            })))
            .unwrap();
        assert_eq!(
            jobs.contains("action=\"/jobs/owned/cancel?profile=fixture\""),
            ["leased", "running"].contains(&state)
        );
        assert_eq!(
            jobs.contains("action=\"/jobs/queue-cancel/confirm?profile=fixture\""),
            queue_eligible
        );
        assert_eq!(
            jobs.contains("name=\"job_id\" value=\"owned\""),
            queue_eligible
        );
    }
}

#[test]
fn storage_distinguishes_database_connectivity_and_archive_proof() {
    let page = templates().unwrap();
    let page = page.get_template("storage.html").unwrap();
    let html=page.render(template_value(&json!({
        "title":"Storage","username":"fixture","csrf":"test",
        "diagnostics":{"encrypted_connection":true,"control_version":9},
        "archives":[{"location_name":"<nas>","verification_status":"unavailable","enabled":true}]
    }))).unwrap();
    assert!(html.contains("TLS connected"));
    assert!(html.contains("unavailable") && html.contains("Never verified"));
    assert!(html.contains("&lt;nas&gt;") && !html.contains("<nas>"));
    assert!(!html.contains("name=\"scanner_source_id\""));
}

#[test]
fn every_page_template_compiles_and_escapes_profile_fields() {
    let env = templates().expect("templates");
    let text=env.get_template("profiles.html").expect("page").render(template_value(&json!({"title":"Profiles","username":"fixture","csrf":"test-csrf","profiles":[{"id":1,"username":"<script>fixture</script>","folder":"a\" autofocus=\"true","enabled":true,"row_version":1,"display_order":1,"selection_weight":1,"overrides":{"sample":"</textarea><script>fixture</script>"}}]}))).expect("render");
    assert!(!text.contains("<script>fixture</script>"));
    assert!(text.contains("&lt;script&gt;"));
    assert!(text.contains("name=\"row_version\" value=\"1\""));
    assert!(text.contains("name=\"csrf_token\" value=\"test-csrf\""));
    let login = json!({"title":"로그인","lang":"ko","words":login::words(30)});
    let text = env
        .get_template("login.html")
        .expect("page")
        .render(template_value(&login))
        .expect("render");
    for words in [
        "본문으로 가기",
        "사용자 이름<input",
        "비밀번호<input",
        "30일 동안",
    ] {
        assert!(text.contains(words), "{words}");
    }
    for name in [
        "dashboard.html",
        "configuration.html",
        "clients.html",
        "enrollment.html",
        "storage.html",
        "jobs.html",
        "queue_cancel.html",
        "audit.html",
    ] {
        env.get_template(name).expect("compiled").render(template_value(&json!({"title":"Fixture","username":"fixture","csrf":"fixture","stats":{},"document":"{}"}))).expect("render");
    }
}

#[test]
fn deletion_confirmation_escapes_targets_and_only_offers_allowed_commit() {
    let env = templates().unwrap();
    for (allowed, completed, offers_commit) in [
        (true, false, true),
        (false, false, false),
        (true, true, false),
    ] {
        let text = env
            .get_template("profile_delete.html")
            .unwrap()
            .render(template_value(&json!({
                "title":"Delete profiles","username":"fixture","csrf":"fixture",
                "profiles":[{"id":1,"username":"<script>fixture</script>","row_version":2,"unfinished_jobs":if allowed {0} else {1}}],
                "selection_json":"[{\"id\":1,\"row_version\":2}]",
                "count":1,"can_delete":allowed,"completed":completed
            })))
            .unwrap();
        // MiniJinja's HTML formatter also encodes '/' as '&#x2f;'. Both
        // slash spellings are safe; the complete tag brackets must escape.
        let escaped_targets = text.replace("&#x2f;", "/");
        assert!(escaped_targets.contains("&lt;script&gt;fixture&lt;/script&gt;"));
        assert!(!text.contains("<script>fixture</script>"));
        assert_eq!(text.contains("action=\"/profiles/delete\""), offers_commit);
        assert_eq!(
            text.contains("name=\"confirm\" value=\"delete_profiles\""),
            offers_commit
        );
        if offers_commit {
            assert!(text.contains(
                "name=\"selection_json\" value=\"[{&quot;id&quot;:1,&quot;row_version&quot;:2}]\""
            ));
            assert!(!text.contains("value=\"[{\"id\":1"));
        }
        if !allowed {
            assert!(text.contains("Nothing was deleted"));
            assert!(text.contains("1 unfinished job"));
        }
        if completed {
            assert!(text.contains("Photos and download history remain saved"));
        }
    }
}

#[tokio::test]
async fn forms_reject_duplicates_unknown_fields_and_bad_numeric_types() {
    let req = Request::builder()
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(axum::body::Body::from(
            "csrf_token=fixture&enabled=1&unknown=bad",
        ))
        .expect("request");
    assert!(form(req, 1024, &["csrf_token", "enabled"]).await.is_err());
    let req = Request::builder()
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(axum::body::Body::from("csrf_token=first&csrf_token=second"))
        .expect("request");
    assert!(form(req, 1024, &["csrf_token"]).await.is_err());
    let f = Form(BTreeMap::from([("number".into(), "1.5".into())]));
    assert!(f.number("number", 1, 10, None).is_err());

    let req = Request::builder()
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(axum::body::Body::from("csrf_token=too-large"))
        .expect("request");
    let response = form(req, 8, &["csrf_token"])
        .await
        .err()
        .expect("size rejection")
        .into_response();
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    let body = to_bytes(response.into_body(), 1024).await.expect("body");
    assert!(String::from_utf8_lossy(&body).contains("8 bytes"));
}

#[test]
fn admin_policy_json_rejects_ambiguous_object_keys() {
    for text in [
        r#"{"browser":{},"browser":{}}"#,
        r#"{"processing":{"threshold":0.25,"threshold":0.75}}"#,
        r#"{"processing":{"threshold":0.25,"\u0074hreshold":0.75}}"#,
        "[]",
        "{} {}",
    ] {
        let f = Form(BTreeMap::from([("policy".into(), text.into())]));
        assert!(f.json("policy", None).is_err());
    }
    let f = Form(BTreeMap::from([(
        "policy".into(),
        r#"{"processing":{"threshold":0.25}}"#.into(),
    )]));
    assert_eq!(
        f.json("policy", None).unwrap(),
        json!({"processing":{"threshold":0.25}})
    );
    assert_eq!(f.json("absent", Some("{}")).unwrap(), json!({}));
}
