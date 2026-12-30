//! Public native command contracts, including argument redaction before configuration IO.

use std::process::Command;

fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_muselens-ops"))
}
fn project_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

#[test]
fn invalid_arguments_do_not_echo_controlled_values() {
    let marker = "PRIVATE_MARKER_DO_NOT_ECHO".repeat(180);
    for arguments in [
        vec![format!("--{marker}")],
        vec!["backup".to_owned(), format!("--{marker}")],
        vec![
            "init-secrets".to_owned(),
            "--directory".to_owned(),
            "/tmp/not-created-by-invalid-arguments".to_owned(),
            "--database-port".to_owned(),
            marker.clone(),
        ],
    ] {
        let output = binary().args(arguments).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert_eq!(
            String::from_utf8(output.stderr).unwrap(),
            "The operator command arguments are invalid. Add --help to see them. (usage)\n"
        );
    }
    let output = binary().args(["--json", &marker]).output().unwrap();
    let told: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(told["error"]["code"], "usage");
    assert!(!told.to_string().contains(&marker));
}

#[test]
fn public_setup_commands_do_not_require_an_operator_environment() {
    let output = binary()
        .args(["--project-root"])
        .arg(project_root())
        .arg("verify-contracts")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"contracts-ok 3\n");
    assert!(output.stderr.is_empty());
}

#[test]
fn credential_initialization_refuses_a_noninteractive_process_without_echo() {
    let temporary = tempfile::tempdir().unwrap();
    let output = binary()
        .args(["init-secrets", "--directory"])
        .arg(temporary.path().join("private"))
        .args([
            "--database-host",
            "fixture-db",
            "--database-port",
            "5544",
            "--database-name",
            "muselens_fixture_test",
            "--database-ca-path",
            "/run/trust/fixture-ca.crt",
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(output.stderr.len() < 200);
    assert_eq!(
        std::fs::read_dir(temporary.path().join("private"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn invalid_bootstrap_policy_is_refused_before_creating_a_directory() {
    let temporary = tempfile::tempdir().unwrap();
    let directory = temporary.path().join("must-not-exist");
    let output = binary()
        .args(["init-secrets", "--directory"])
        .arg(&directory)
        .args(["--database-host", "postgres"])
        .args(["--database-name", "muselens_fixture_test"])
        .args(["--database-ca-path", "relative-private-marker"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(!directory.exists());
    assert_eq!(
        output.stderr,
        b"The secret initialization database policy is invalid. (invalid_request)\n"
    );
}

#[test]
fn the_help_is_in_the_language_that_was_asked_for() {
    let help = |arguments: &[&str]| {
        let told = binary().args(arguments).output().unwrap();
        assert!(told.status.success());
        String::from_utf8(told.stdout).unwrap()
    };
    let korean = |text: &str| text.chars().any(|one| ('가'..='힣').contains(&one));
    for written in [
        &["--language", "en", "setup", "--help"][..],
        &["setup", "--language=en", "--help"],
    ] {
        assert!(!korean(&help(written)), "{written:?}");
    }
    assert!(korean(&help(&["setup", "--help", "--language", "ko"])));
}
