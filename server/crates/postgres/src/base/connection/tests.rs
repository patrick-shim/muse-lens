use super::*;
use std::os::unix::fs::{PermissionsExt, symlink};

fn private_directory() -> (tempfile::TempDir, PathBuf) {
    let directory = tempfile::tempdir().expect("owned temporary directory");
    let path = directory
        .path()
        .canonicalize()
        .expect("owned canonical path");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))
        .expect("private directory");
    (directory, path)
}
fn private_file(path: &Path, bytes: &[u8]) {
    std::fs::write(path, bytes).expect("owned fixture file");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        .expect("private fixture file");
}
fn valid_credential() -> &'static str {
    "host=postgres port=5432 dbname=media user=muselens_runtime password=owned-test-value sslmode=verify-full sslrootcert=/run/trust/postgres.crt"
}

#[test]
fn process_policy_preserves_the_explicit_endpoint_and_ca_path() {
    let settings =
        muselens_core::setup::settings::DatabaseProcessSettings::from_map(&BTreeMap::from([
            (
                "MUSELENS_DATABASE_DSN_FILE".into(),
                "/private/database.dsn".into(),
            ),
            ("MUSELENS_POSTGRES_HOST".into(), "fixture-db".into()),
            ("MUSELENS_POSTGRES_PORT".into(), "5433".into()),
            (
                "MUSELENS_POSTGRES_DATABASE".into(),
                "muselens_fixture_test".into(),
            ),
            (
                "MUSELENS_POSTGRES_CA_FILE".into(),
                "/private/fixture-ca.crt".into(),
            ),
        ]))
        .expect("Explicit database process policy");
    let policy = DatabasePolicy::from(&settings);
    assert_eq!(policy.host, "fixture-db");
    assert_eq!(policy.port, 5433);
    assert_eq!(policy.database, "muselens_fixture_test");
    assert_eq!(policy.ca_file, PathBuf::from("/private/fixture-ca.crt"));
    assert_eq!(policy.expected_ca_path, policy.ca_file);
}

#[test]
fn protected_text_enforces_encoding_permissions_and_bounds() {
    let (_directory, path) = private_directory();
    let secret = path.join("credential");
    private_file(&secret, b"  owned test value\n");
    assert_eq!(
        read_protected_text(&secret, 8, 32).expect("bounded private text"),
        "owned test value"
    );
    assert!(read_protected_text(&secret, 32, 64).is_err());
    assert!(read_protected_text(&secret, 0, 8).is_err());
    private_file(&secret, b"value\0invalid");
    assert!(read_protected_text(&secret, 1, 32).is_err());
    private_file(&secret, &[0xff]);
    assert!(read_protected_text(&secret, 1, 32).is_err());
    private_file(&secret, b"owner only");
    std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o640))
        .expect("fixture permission mutation");
    assert!(read_protected_text(&secret, 1, 32).is_err());
    assert!(read_protected_text(&path, 1, 32).is_err());
}

#[test]
fn protected_text_refuses_symlink_ancestors_and_leafs() {
    let (_directory, path) = private_directory();
    let parent = path.join("real");
    std::fs::create_dir(&parent).expect("owned ancestor");
    private_file(&parent.join("credential"), b"owned test value");
    symlink(&parent, path.join("linked")).expect("owned ancestor link");
    symlink(parent.join("credential"), path.join("credential-link")).expect("owned leaf link");
    assert!(read_protected_text(&path.join("linked/credential"), 1, 32).is_err());
    assert!(read_protected_text(&path.join("credential-link"), 1, 32).is_err());
    assert!(read_protected_text(&parent.join("../real/credential"), 1, 32).is_err());
}

#[test]
fn service_publication_is_private_durable_and_never_overwrites() {
    let (_directory, path) = private_directory();
    let secret = path.join("database.dsn");
    private_file(&secret, valid_credential().as_bytes());
    let config = ProtectedDatabaseConfig::from_secret_file(
        &secret,
        DatabasePolicy::default(),
        DatabaseRole::Runtime,
    )
    .expect("valid synthetic policy");
    let service = path.join("pg_service.conf");
    config
        .write_service_file(&service, "owned_test")
        .expect("new service file");
    let original = std::fs::read(&service).expect("published service file");
    assert_eq!(
        std::fs::metadata(&service)
            .expect("service metadata")
            .mode()
            & 0o777,
        0o600
    );
    assert!(config.write_service_file(&service, "owned_test").is_err());
    assert_eq!(
        std::fs::read(&service).expect("same service file"),
        original
    );
    let shared = path.join("shared");
    std::fs::create_dir(&shared).expect("owned shared fixture");
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o755))
        .expect("shared fixture permissions");
    assert!(
        config
            .write_service_file(&shared.join("service"), "owned_test")
            .is_err()
    );
    symlink(&path, path.join("linked")).expect("owned directory link");
    assert!(
        config
            .write_service_file(&path.join("linked/service"), "owned_test")
            .is_err()
    );
}

#[test]
fn a_kept_text_closes_the_folder_that_others_could_look_into() {
    let (_directory, path) = private_directory();
    let folder = path.join("settings");
    std::fs::create_dir(&folder).unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    let kept = folder.join("server_key");
    super::keep_protected_text(&kept, "a private text").unwrap();
    assert_eq!(folder.metadata().unwrap().mode() & 0o777, 0o700);
    assert_eq!(read_protected_text(&kept, 1, 64).unwrap(), "a private text");
}

#[test]
fn database_credentials_enforce_exact_role_tls_and_unique_fields() {
    let (_directory, path) = private_directory();
    let secret = path.join("database.dsn");
    for invalid in [
        valid_credential().replace("verify-full", "require"),
        valid_credential().replace("muselens_runtime", "muselens_backup"),
        valid_credential().replace("postgres", "unowned-host"),
        format!("{} host=postgres", valid_credential()),
        format!("{} unknown=value", valid_credential()),
        valid_credential().replace("port=5432", "port=5433"),
    ] {
        private_file(&secret, invalid.as_bytes());
        assert!(
            ProtectedDatabaseConfig::from_secret_file(
                &secret,
                DatabasePolicy::default(),
                DatabaseRole::Runtime
            )
            .is_err()
        );
    }
}
