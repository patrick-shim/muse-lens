//! What only the command of the owner asks for: who may ask, and which questions are known.
use super::*;
use crate::web_v1::{OperatorState, jobs::question, operator_routes};
use muselens_core::services::control::{JobListPosition, JobListView};
use muselens_postgres as pg;

/// The repositories of the server, over this pool.
pub(super) fn state(page: WebV1State, pool: &sqlx::PgPool) -> OperatorState {
    let administration =
        Arc::new(pg::screens::administration::AdministrationReadRepository::new(pool.clone()));
    OperatorState {
        page,
        photos: administration.clone(),
        profiles: Arc::new(pg::profiles::directory::ProfileRepository::new(
            pool.clone(),
        )),
        configurations: Arc::new(pg::profiles::configurations::ConfigurationRepository::new(
            pool.clone(),
        )),
        archives: Arc::new(pg::archive::archives::ArchiveRegistryRepository::new(
            pool.clone(),
        )),
        administration,
        jobs: Arc::new(pg::collection::jobs::JobAdministrationRepository::new(
            pool.clone(),
        )),
    }
}

const JOB: &str = "12345678-1234-1234-1234-123456789abc";

/// No database is there, so whatever reaches it answers 500.
#[tokio::test]
async fn nobody_reads_or_changes_the_records_without_a_session_and_its_token() {
    let pool = sqlx::PgPool::connect_lazy("postgres://localhost/unused").unwrap();
    pool.close().await;
    let page = super::state(Arc::new(Fake::default()), 1).0;
    let router = operator_routes().with_state(state(page, &pool));
    let nobody = || Sent {
        session: false,
        ..Sent::default()
    };
    for path in [
        "/web/v1/overview",
        "/web/v1/profiles/records",
        "/web/v1/jobs",
        "/web/v1/configuration",
        "/web/v1/storage",
        "/web/v1/photos/records",
        "/web/v1/photos/records?before=2",
        "/web/v1/audit",
    ] {
        assert_eq!(send(&router, "GET", path, nobody(), "").await.0, 401);
        let reached = send(&router, "GET", path, Sent::default(), "").await.0;
        assert_eq!(reached, 500, "{path}");
    }
    let chosen = json!({"profiles":[{"id":7,"row_version":3}]});
    let cancel = format!("/web/v1/jobs/{JOB}/cancel");
    for (method, path, good, wrong) in [
        (
            "PUT",
            "/web/v1/profiles/7/settings",
            json!({"username":"fixture","folder":"f","enabled":true,"display_order":1,
                "selection_weight":2,"overrides":{},"row_version":3}),
            json!({"username":"fixture","folder":"f","enabled":true,"display_order":1,
                "selection_weight":0,"overrides":{},"row_version":3}),
        ),
        (
            "POST",
            "/web/v1/profiles/delete/plan",
            chosen.clone(),
            json!({"profiles":[]}),
        ),
        (
            "POST",
            "/web/v1/profiles/delete",
            chosen,
            json!({"profiles":[{"id":7}]}),
        ),
        (
            "POST",
            "/web/v1/jobs/cancel",
            json!({"jobs":[{"job_id":JOB,"state":"queued","latest_run_id":null,
                "configuration_revision_id":4}]}),
            json!({"jobs":[{"job_id":JOB,"state":"running","latest_run_id":null,
                "configuration_revision_id":4}]}),
        ),
        ("POST", &cancel, json!({}), json!({"state":"queued"})),
        (
            "POST",
            "/web/v1/configuration",
            json!({"document":muselens_core::setup::configuration::default_configuration()
                .unwrap().into_value()}),
            json!({"document":{"unknown":1}}),
        ),
        (
            "POST",
            "/web/v1/configuration/4/activate",
            json!({}),
            json!({"note":""}),
        ),
        (
            "POST",
            "/web/v1/storage",
            json!({"location_key":"home","archive_uuid":JOB,"enabled":true}),
            json!({"location_key":"","archive_uuid":JOB,"enabled":true}),
        ),
    ] {
        let ask = async |sent, mut body: Value, named: bool| {
            if named {
                body["request_id"] = json!(REQUEST);
            }
            send(&router, method, path, sent, &body.to_string()).await.0
        };
        let unproven = Sent {
            csrf: None,
            ..Sent::default()
        };
        let foreign = Sent {
            origin: "https://foreign.invalid",
            ..Sent::default()
        };
        assert_eq!(ask(nobody(), good.clone(), true).await, 401, "{path}");
        assert_eq!(ask(unproven, good.clone(), true).await, 403, "{path}");
        assert_eq!(ask(foreign, good.clone(), true).await, 403, "{path}");
        assert_eq!(
            ask(Sent::default(), good.clone(), false).await,
            422,
            "{path}"
        );
        assert_eq!(ask(Sent::default(), wrong, true).await, 422, "{path}");
        assert_eq!(ask(Sent::default(), good, true).await, 500, "{path}");
    }
    for query in [
        "before=0",
        "before=01",
        "before=-1",
        "after=2",
        "before=2&a=b",
    ] {
        let path = format!("/web/v1/photos/records?{query}");
        let status = send(&router, "GET", &path, Sent::default(), "").await.0;
        assert_eq!(status, 422, "{query}");
    }
}

#[test]
fn the_list_of_jobs_takes_known_questions_only() {
    let older = format!("1773741560123456.{JOB}");
    let asked = format!("view=history&profile=%40Owner.Name_&older={older}");
    let read = question(Some(&asked)).unwrap();
    assert_eq!(read.view, JobListView::History);
    assert_eq!(read.pinned_username.as_deref(), Some("owner.name_"));
    assert!(matches!(read.position, JobListPosition::Older(at) if at.id.to_string() == JOB));
    assert_eq!(question(None).unwrap().view, JobListView::Active);
    for wrong in [
        "a=b",
        "view=both",
        "view=history&view=history",
        "profile=a&%70rofile=b",
        "profile=%40..",
        "profile=%FF",
        "profile",
        "profile=a%26b",
        "older=0",
        "older=0.00000000-0000-0000-0000-000000000000",
        "older=-9223372036854775808.12345678-1234-1234-1234-123456789abc",
        "older=01773741560123456.12345678-1234-1234-1234-123456789abc",
        "older=1773741560123456.12345678-1234-1234-1234-123456789ABC",
    ] {
        assert!(question(Some(wrong)).is_err(), "{wrong}");
    }
    assert!(question(Some(&"a".repeat(513))).is_err());
}
