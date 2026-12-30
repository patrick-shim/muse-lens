//! Execute the delivered gateway in an isolated network namespace with real source addresses.

use muselens_ops::base::process;
use std::{ffi::OsString, os::unix::fs::PermissionsExt, path::PathBuf, time::Duration};
use uuid::Uuid;

struct Gateway {
    container: String,
    image: String,
}
impl Drop for Gateway {
    fn drop(&mut self) {
        let _ = std::process::Command::new("docker")
            .args(["rm", "--force", &self.container])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        let _ = std::process::Command::new("docker")
            .args(["image", "rm", &self.image])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}
async fn docker(arguments: Vec<OsString>) -> Vec<u8> {
    process::docker(&arguments, Duration::from_secs(120))
        .await
        .expect("The isolated gateway command must succeed")
}
async fn retain_logs(
    gateway: &Gateway,
    evidence: &muselens_ops::base::filesystem::Directory,
    id: &str,
    phase: &str,
) -> Vec<u8> {
    let logs = docker(process::arguments(&["logs", &gateway.container])).await;
    let path = evidence
        .publish(&format!("gateway-{id}-{phase}.log"), &logs)
        .unwrap();
    println!("gateway-evidence {}", path.display());
    logs
}
async fn request(gateway: &Gateway, source: &str, host: &str, path: &str) -> String {
    gateway_response(gateway, source, host, path, false).await
}
async fn gateway_response(
    gateway: &Gateway,
    source: &str,
    host: &str,
    path: &str,
    headers_only: bool,
) -> String {
    gateway_response_with_headers(gateway, source, host, path, headers_only, &[]).await
}
async fn gateway_response_with_headers(
    gateway: &Gateway,
    source: &str,
    host: &str,
    path: &str,
    headers_only: bool,
    extra_headers: &[(&str, &str)],
) -> String {
    let mut arguments = process::arguments(&[
        "exec",
        "--user",
        "10002:10002",
        &gateway.container,
        "curl",
        "--silent",
        "--show-error",
        "--max-time",
        "5",
        "--interface",
        source,
        "--header",
        &format!("Host: {host}"),
        "--header",
        "X-Forwarded-For: 203.0.113.8",
        "--header",
        "Forwarded: for=198.51.100.9;proto=ftp",
        "--header",
        "X-Real-IP: 198.51.100.10",
        "--header",
        "X-Forwarded-Host: attacker.invalid",
        "--header",
        "X-Forwarded-Proto: ftp",
        "--header",
        "X-Forwarded-Port: 9",
    ]);
    for (name, value) in extra_headers {
        arguments.push("--header".into());
        arguments.push(format!("{name}: {value}").into());
    }
    if headers_only {
        arguments.push("--head".into());
    } else {
        arguments.extend(process::arguments(&["--write-out", "\n%{http_code}"]));
    }
    arguments.push(format!("http://127.0.0.1:8080{path}").into());
    String::from_utf8(docker(arguments).await).expect("The fixture response is ASCII")
}

/// Every value of one header, as `curl --head` prints them.
fn values<'a>(headers: &'a str, wanted: &str) -> Vec<&'a str> {
    (headers.lines())
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| name.eq_ignore_ascii_case(wanted))
        .map(|(_, value)| value.trim())
        .collect()
}

#[tokio::test]
#[expect(clippy::too_many_lines, reason = "one story, told in order")]
async fn gateway_strips_untrusted_forwarding_and_requires_the_exact_public_edge() {
    let base = std::env::var("MUSELENS_TEST_GATEWAY_IMAGE")
        .expect("An explicit owned gateway image is required");
    assert!(base.starts_with("muselens-core-gateway:") && !base.chars().any(char::is_whitespace));
    let source = PathBuf::from(
        std::env::var_os("MUSELENS_TEST_PROJECT_ROOT")
            .expect("An explicit private qualification source root is required"),
    )
    .join("Caddyfile");
    let mut config = std::fs::read_to_string(source).unwrap();
    config.push_str("\nhttp://:8000 {\n bind 127.0.0.1\n header Content-Security-Policy \"worker-src 'self'\"\n header Permissions-Policy server\n header Referrer-Policy same-origin\n respond \"{http.request.hostport}|{http.request.header.X-Forwarded-For}|{http.request.header.X-Forwarded-Host}|{http.request.header.X-Forwarded-Proto}|{http.request.header.X-Forwarded-Port}|{http.request.header.Forwarded}|{http.request.header.X-Real-IP}\"\n}\n");
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("Caddyfile"), config).unwrap();
    std::fs::set_permissions(
        directory.path().join("Caddyfile"),
        std::fs::Permissions::from_mode(0o600),
    )
    .unwrap();
    assert_eq!(
        std::fs::metadata(directory.path().join("Caddyfile"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    std::fs::write(directory.path().join("Dockerfile"),format!("FROM {base}\nUSER root\nRUN apk add --no-cache iproute2 util-linux\nCOPY Caddyfile /run/test.Caddyfile\nRUN caddy fmt --overwrite /run/test.Caddyfile && chown 10002:10002 /run/test.Caddyfile && chmod 0400 /run/test.Caddyfile\nENTRYPOINT [\"/bin/sh\",\"-ec\"]\nCMD [\"exec 2>&1; ip address add 192.168.80.25/32 dev lo; exec setpriv --reuid=10002 --regid=10002 --clear-groups --bounding-set=-all --inh-caps=-all --ambient-caps=-all caddy run --config /run/test.Caddyfile --adapter caddyfile\"]\n")).unwrap();
    let id = Uuid::new_v4().simple().to_string();
    let gateway = Gateway {
        container: format!("muselens-gateway-test-{id}"),
        image: format!("muselens-gateway-test:{id}"),
    };
    let evidence = PathBuf::from(
        std::env::var_os("MUSELENS_TEST_EVIDENCE_DIR")
            .expect("A private qualification evidence directory is required"),
    );
    let evidence = muselens_ops::base::filesystem::Directory::open(&evidence, true, true).unwrap();
    let mut build = process::arguments(&["build", "--quiet", "--tag", &gateway.image]);
    build.push(directory.path().as_os_str().to_owned());
    docker(build).await;
    docker(process::arguments(&[
        "run",
        "--detach",
        "--name",
        &gateway.container,
        "--label",
        &format!("com.muselens.fixture.uuid={id}"),
        "--network",
        "none",
        "--read-only",
        "--tmpfs",
        "/tmp:rw,noexec,nosuid,nodev,size=8m,mode=1777",
        "--tmpfs",
        "/data:rw,noexec,nosuid,nodev,size=8m,mode=0700,uid=10002,gid=10002",
        "--tmpfs",
        "/config:rw,noexec,nosuid,nodev,size=8m,mode=0700,uid=10002,gid=10002",
        "--cap-drop",
        "ALL",
        "--cap-add",
        "NET_ADMIN",
        "--cap-add",
        "SETUID",
        "--cap-add",
        "SETGID",
        "--cap-add",
        "SETPCAP",
        "--security-opt",
        "no-new-privileges",
        "--pids-limit",
        "64",
        "--memory",
        "256m",
        "--add-host",
        "apis=127.0.0.1",
        "--add-host",
        "profile-manager=127.0.0.1",
        "--env",
        "MUSELENS_SITE_HOST=192.168.0.10",
        "--env",
        "MUSELENS_SITE_PORT=8081",
        "--env",
        "MUSELENS_ADMIN_FQDN=photos.example.com",
        "--env",
        "MUSELENS_TRUSTED_EDGE_ADDRESS=192.168.80.25",
        &gateway.image,
    ]))
    .await;
    let mut ready = false;
    for _ in 0..30 {
        let probe = process::arguments(&[
            "exec",
            "--user",
            "10002:10002",
            &gateway.container,
            "curl",
            "--silent",
            "--fail",
            "--max-time",
            "1",
            "--header",
            "Host: 192.168.0.10:8081",
            "http://127.0.0.1:8080/healthz",
        ]);
        if process::docker(&probe, Duration::from_secs(2))
            .await
            .is_ok()
        {
            ready = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let identity = docker(process::arguments(&[
        "inspect",
        "--format",
        "{{.Id}}|{{index .Config.Labels \"com.muselens.fixture.uuid\"}}|{{.HostConfig.NetworkMode}}|{{json .State}}",
        &gateway.container,
    ]))
    .await;
    evidence
        .publish(&format!("gateway-{id}-startup-state.txt"), &identity)
        .unwrap();
    retain_logs(&gateway, &evidence, &id, "startup").await;
    assert!(
        ready,
        "The delivered gateway must start in its isolated namespace"
    );
    assert_eq!(
        docker(process::arguments(&[
            "exec",
            "--user",
            "10002:10002",
            &gateway.container,
            "stat",
            "-c",
            "%a|%u|%g",
            "/run/test.Caddyfile",
        ]))
        .await,
        b"400|10002|10002\n"
    );
    let status = String::from_utf8(
        docker(process::arguments(&[
            "exec",
            "--user",
            "10002:10002",
            &gateway.container,
            "cat",
            "/proc/1/status",
        ]))
        .await,
    )
    .unwrap();
    assert!(
        status
            .lines()
            .any(|line| line == "Uid:\t10002\t10002\t10002\t10002")
    );
    for field in ["CapInh:", "CapPrm:", "CapEff:", "CapBnd:", "CapAmb:"] {
        assert!(
            status
                .lines()
                .any(|line| line.starts_with(field) && line.ends_with("0000000000000000"))
        );
    }
    assert_eq!(
        request(&gateway, "127.0.0.1", "192.168.0.10:8081", "/healthz").await,
        "192.168.0.10:8081|127.0.0.1|192.168.0.10|http|8081||\n200"
    );
    assert_eq!(
        request(&gateway, "127.0.0.1", "photos.example.com", "/login").await,
        "\n421"
    );
    let public = request(&gateway, "192.168.80.25", "photos.example.com", "/login").await;
    assert_eq!(
        public,
        "photos.example.com|203.0.113.8, 192.168.80.25|photos.example.com|https|443||\n200"
    );
    for (source, host, path) in [
        ("127.0.0.1", "192.168.0.10:8081", "/login"),
        ("192.168.80.25", "photos.example.com", "/login"),
    ] {
        let headers = gateway_response(&gateway, source, host, path, true).await;
        assert_eq!(
            values(&headers, "referrer-policy"),
            ["same-origin"],
            "Native administration form submissions require a usable same-origin Origin"
        );
        // What the server says about its pages arrives as it is, and once.
        for (name, value) in [
            ("content-security-policy", "worker-src 'self'"),
            ("permissions-policy", "server"),
            ("x-frame-options", "DENY"),
        ] {
            assert_eq!(values(&headers, name), [value], "{name}");
        }
    }
    // The gateway's own answers allow nothing.
    let own = gateway_response(&gateway, "127.0.0.1", "photos.example.com", "/login", true).await;
    for (name, value) in [
        (
            "content-security-policy",
            "default-src 'none'; frame-ancestors 'none'",
        ),
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        ("referrer-policy", "same-origin"),
    ] {
        assert_eq!(values(&own, name), [value], "{name}");
    }
    for path in [
        "/api",
        "/api/v1/health",
        "/healthz",
        "/readyz",
        "/schema",
        "/openapi.json",
        "/docs",
    ] {
        assert_eq!(
            request(&gateway, "192.168.80.25", "photos.example.com", path).await,
            "\n404"
        );
    }
    assert_eq!(
        request(&gateway, "127.0.0.1", "attacker.invalid", "/login").await,
        "\n421"
    );
    let private_path = format!(
        "/api/v1/jobs/{}/status?search=query-private-marker",
        Uuid::new_v4()
    );
    let _ = gateway_response_with_headers(
        &gateway,
        "127.0.0.1",
        "192.168.0.10:8081",
        &private_path,
        false,
        &[("X-Lease-Token", "lease-private-marker")],
    )
    .await;
    let logs = String::from_utf8(retain_logs(&gateway, &evidence, &id, "complete").await).unwrap();
    assert!(
        !logs.contains("lease-private-marker") && !logs.contains("query-private-marker"),
        "Gateway logs must not retain request headers, raw paths or query text"
    );
    let warnings = logs
        .lines()
        .map(|line| {
            serde_json::from_str::<serde_json::Value>(line)
                .expect("Captured gateway logs must be complete structured records")
        })
        .filter(|record| record["level"] == "warn")
        .collect::<Vec<_>>();
    assert!(
        warnings.len() == 1
            && warnings[0]["logger"] == "admin"
            && warnings[0]["message"] == "admin endpoint disabled",
        "Only the exact expected admin-disabled security state may be logged as a warning"
    );
}
