use super::*;

fn values() -> BTreeMap<String, String> {
    [
        ("MUSELENS_POSTGRES_HOST", "postgres"),
        ("MUSELENS_POSTGRES_DATABASE", "muselens_test"),
        ("MUSELENS_BASE_URL", "http://192.168.0.10:8081"),
        ("MUSELENS_ADMIN_PUBLIC_URL", "https://photos.example.com"),
        ("MUSELENS_ADMIN_USERNAME", "admin"),
        ("MUSELENS_DATABASE_DSN_FILE", "/secrets/database"),
        ("MUSELENS_TOKEN_DERIVATION_SECRET_FILE", "/secrets/token"),
        ("MUSELENS_ADMIN_PASSWORD_FILE", "/secrets/admin"),
        ("MUSELENS_SESSION_SECRET_FILE", "/secrets/session"),
        (
            "MUSELENS_ARCHIVE_UUID",
            "00000000-0000-0000-0000-000000000001",
        ),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value.to_owned()))
    .collect()
}

#[test]
fn the_outside_address_opens_everything_only_when_the_owner_says_so() {
    let read = |said: Option<&str>| {
        let mut map = values();
        map.extend(said.map(|said| ("MUSELENS_ADMIN_OPENS_ALL".into(), said.into())));
        ProfileProcessSettings::from_map(&map).map(|settings| settings.admin_opens_all)
    };
    assert!(!read(None).unwrap());
    assert!(!read(Some("no")).unwrap());
    assert!(read(Some("yes")).unwrap());
    // A wrong word must not open anything, nor look as if it did.
    assert!(read(Some("true")).is_err());
}

#[test]
fn logs_arrive_only_when_somebody_said_so_and_they_take_that_road() {
    for (driver, arrive, known) in [
        ("journald", "yes", true),
        ("journald", "no", false),
        ("journald", "", false),
        ("local", "yes", false),
    ] {
        let mut map = values();
        assert!(!logs_arrive(&map));
        map.insert("MUSELENS_LOG_DRIVER".into(), driver.into());
        map.insert("MUSELENS_LOGS_ARRIVE".into(), arrive.into());
        let api = ApiProcessSettings::from_map(&map).unwrap();
        assert_eq!(api.logs_arrive, known, "{driver} {arrive}");
    }
}

#[test]
fn roles_share_bounds_without_reading_secrets() {
    let map = values();
    assert_eq!(
        ApiProcessSettings::from_map(&map).unwrap().max_upload_bytes,
        MAX_UPLOAD_BYTES
    );
    assert_eq!(
        ProfileProcessSettings::from_map(&map)
            .unwrap()
            .remember_session_days,
        30
    );
    assert_eq!(
        WorkerProcessSettings::from_map(&map).unwrap().worker_name,
        "archive-worker-1"
    );
}

#[test]
fn a_setting_without_a_safe_default_is_named_when_it_is_missing() {
    for key in [
        "MUSELENS_POSTGRES_HOST",
        "MUSELENS_POSTGRES_DATABASE",
        "MUSELENS_BASE_URL",
        "MUSELENS_ADMIN_PUBLIC_URL",
        "MUSELENS_ADMIN_USERNAME",
    ] {
        let mut map = values();
        map.remove(key);
        let failure = ProfileProcessSettings::from_map(&map).unwrap_err();
        assert!(failure.to_string().contains(key));
    }
}

#[test]
fn the_certificate_follows_the_database_computer() {
    let read =
        |map: &BTreeMap<String, String>| DatabaseProcessSettings::from_map(map).unwrap().ca_file;
    let mut map = values();
    assert_eq!(read(&map), PathBuf::from("/run/trust/postgres.crt"));
    map.insert(
        "MUSELENS_POSTGRES_CA_FILE".to_owned(),
        "/run/trust/other.crt".to_owned(),
    );
    assert_eq!(read(&map), PathBuf::from("/run/trust/other.crt"));
}

#[test]
fn invalid_values_are_bounded_and_redacted() {
    for (key, secret) in [
        ("MUSELENS_LEASE_SECONDS", "private-marker"),
        (
            "MUSELENS_BASE_URL",
            "http://user:private-marker@example.com",
        ),
        ("MUSELENS_DATABASE_DSN_FILE", "/safe/../private-marker"),
    ] {
        let mut map = values();
        map.insert(key.to_owned(), secret.to_owned());
        let failure = ApiProcessSettings::from_map(&map).unwrap_err().to_string();
        assert!(!failure.contains("private-marker"));
    }
}

#[test]
fn trailing_paths_and_unknown_origin_schemes_are_rejected() {
    for raw in [
        "https://192.168.0.10:8081",
        "http://192.168.0.10:8081/",
        "http://192.168.0.10:8081/a",
    ] {
        let mut map = values();
        map.insert("MUSELENS_BASE_URL".to_owned(), raw.to_owned());
        assert!(ApiProcessSettings::from_map(&map).is_err());
    }
}

#[test]
fn browser_lease_bounds_match_the_repository_contract() {
    for seconds in [30, 900] {
        let mut map = values();
        map.insert("MUSELENS_LEASE_SECONDS".to_owned(), seconds.to_string());
        assert_eq!(
            ApiProcessSettings::from_map(&map).unwrap().lease_seconds,
            seconds
        );
    }
    for seconds in [29, 901, 3600] {
        let mut map = values();
        map.insert("MUSELENS_LEASE_SECONDS".to_owned(), seconds.to_string());
        assert!(ApiProcessSettings::from_map(&map).is_err());
    }
}

#[test]
fn database_endpoint_is_one_shared_value_across_roles() {
    let mut map = values();
    map.insert(
        "MUSELENS_POSTGRES_HOST".to_owned(),
        "postgres-test".to_owned(),
    );
    map.insert("MUSELENS_POSTGRES_PORT".to_owned(), "5544".to_owned());
    map.insert(
        "MUSELENS_POSTGRES_DATABASE".to_owned(),
        "muselens_test".to_owned(),
    );
    let api = ApiProcessSettings::from_map(&map).unwrap();
    let profiles = ProfileProcessSettings::from_map(&map).unwrap();
    let worker = WorkerProcessSettings::from_map(&map).unwrap();
    for database in [&api.database, &profiles.database, &worker.database] {
        assert_eq!(database.host, "postgres-test");
        assert_eq!(database.port, 5544);
        assert_eq!(database.database, "muselens_test");
    }
}

#[test]
fn operational_deadlines_and_worker_retry_controls_are_bounded() {
    let defaults = values();
    let api = ApiProcessSettings::from_map(&defaults).unwrap();
    let profiles = ProfileProcessSettings::from_map(&defaults).unwrap();
    let worker = WorkerProcessSettings::from_map(&defaults).unwrap();
    assert_eq!(api.database.statement_timeout_ms, 120_000);
    assert_eq!(api.database.lock_timeout_ms, 10_000);
    assert_eq!(api.request_timeout_seconds, 110);
    assert_eq!(api.upload_timeout_seconds, 660);
    assert_eq!(profiles.request_timeout_seconds, 110);
    assert_eq!(profiles.login_attempt_limit, 5);
    assert_eq!(profiles.login_window_seconds, 300);
    assert_eq!(profiles.login_block_seconds, 900);
    assert_eq!(worker.binding_check_seconds, 60);
    assert_eq!(worker.retry_max_seconds, 60);

    for (key, invalid) in [
        ("MUSELENS_POSTGRES_STATEMENT_TIMEOUT_MS", "999"),
        ("MUSELENS_POSTGRES_LOCK_TIMEOUT_MS", "60001"),
        ("MUSELENS_HTTP_REQUEST_TIMEOUT_SECONDS", "4"),
        ("MUSELENS_HTTP_UPLOAD_TIMEOUT_SECONDS", "901"),
        ("MUSELENS_ADMIN_LOGIN_ATTEMPT_LIMIT", "1"),
        ("MUSELENS_ADMIN_LOGIN_WINDOW_SECONDS", "9"),
        ("MUSELENS_ADMIN_LOGIN_BLOCK_SECONDS", "86401"),
        ("MUSELENS_WORKER_BINDING_CHECK_SECONDS", "9"),
        ("MUSELENS_WORKER_RETRY_MAX_SECONDS", "601"),
    ] {
        let mut map = values();
        map.insert(key.to_owned(), invalid.to_owned());
        let rejected = match key {
            "MUSELENS_WORKER_BINDING_CHECK_SECONDS" | "MUSELENS_WORKER_RETRY_MAX_SECONDS" => {
                WorkerProcessSettings::from_map(&map).is_err()
            }
            "MUSELENS_HTTP_REQUEST_TIMEOUT_SECONDS" => {
                ApiProcessSettings::from_map(&map).is_err()
                    && ProfileProcessSettings::from_map(&map).is_err()
            }
            "MUSELENS_ADMIN_LOGIN_ATTEMPT_LIMIT"
            | "MUSELENS_ADMIN_LOGIN_WINDOW_SECONDS"
            | "MUSELENS_ADMIN_LOGIN_BLOCK_SECONDS" => {
                ProfileProcessSettings::from_map(&map).is_err()
            }
            _ => ApiProcessSettings::from_map(&map).is_err(),
        };
        assert!(rejected, "{key} must reject an out-of-range value");
    }
}
