use super::*;
use std::sync::Mutex;

/// Every session is open and belongs to this name.
pub(crate) struct SessionProbe {
    username: &'static str,
    created: Mutex<Vec<String>>,
    revoked: Mutex<Vec<String>>,
}
impl SessionProbe {
    pub(crate) fn of(username: &'static str) -> Self {
        Self {
            username,
            created: Mutex::default(),
            revoked: Mutex::default(),
        }
    }
}
#[async_trait::async_trait]
impl AdminSessions for SessionProbe {
    async fn create_admin_session(
        &self,
        username: &str,
        session: &str,
        _: chrono::DateTime<Utc>,
    ) -> muselens_core::Result<()> {
        assert_eq!(username, self.username);
        self.created.lock().unwrap().push(session.into());
        Ok(())
    }
    async fn admin_session(&self, _: &str) -> muselens_core::Result<Option<AdminSession>> {
        Ok(Some(AdminSession {
            username: self.username.into(),
            expires_at: Utc::now() + chrono::Duration::hours(1),
        }))
    }
    async fn revoke_admin_session(&self, session: &str) -> muselens_core::Result<()> {
        self.revoked.lock().unwrap().push(session.into());
        Ok(())
    }
    async fn admin_password_changed(&self, _: &str) -> muselens_core::Result<()> {
        Ok(())
    }
}
/// The administrator `name`, whose password is the same word.
pub(crate) fn sign_in(sessions: Arc<dyn AdminSessions>, name: &str) -> SignIn {
    with(sessions, name, name, &[7; 32])
}
pub(crate) fn with(
    sessions: Arc<dyn AdminSessions>,
    username: &str,
    password: &str,
    secret: &[u8],
) -> SignIn {
    let who = Administrator {
        username: username.into(),
        password: AdminPassword::fixed(password, None),
        secret: secret.into(),
    };
    let terms = Terms {
        session_hours: 1,
        remember_days: 1,
        attempts: 4,
        window: Duration::from_secs(30),
        block: Duration::from_secs(30),
    };
    SignIn::new(sessions, who, &terms).unwrap()
}
fn headers(pairs: &[(header::HeaderName, &str)]) -> HeaderMap {
    let pairs = pairs.iter();
    pairs
        .map(|(name, value)| (name.clone(), value.parse().unwrap()))
        .collect()
}

#[test]
fn cookie_binding_rejects_duplicate_or_malformed_session() {
    let mut h = HeaderMap::new();
    h.insert(
        header::COOKIE,
        "ig_control_session=abc; other=def".parse().expect("header"),
    );
    assert_eq!(cookie(&h, SESSION_COOKIE), Some("abc".into()));
    h.append(
        header::COOKIE,
        "ig_control_session=second".parse().expect("header"),
    );
    assert!(cookie(&h, SESSION_COOKIE).is_none());
}

#[tokio::test]
async fn a_session_of_a_replaced_administrator_ends() {
    let h = headers(&[(header::COOKIE, "ig_control_session=browser-token")]);
    let stale = Arc::new(SessionProbe::of("previous-admin"));
    let refused = sign_in(stale.clone(), "current-admin").holder(&h).await;
    assert_eq!(refused.err().unwrap().status, StatusCode::SEE_OTHER);
    assert_eq!(stale.revoked.lock().unwrap().len(), 1);

    let current = Arc::new(SessionProbe::of("current-admin"));
    let door = sign_in(current.clone(), "current-admin");
    let holder = door.holder(&h).await.unwrap();
    assert!(current.revoked.lock().unwrap().is_empty());
    holder.proves(&holder.csrf).unwrap();
    assert!(holder.proves("another").is_err());
    door.close(&holder).await.unwrap();
    assert_eq!(*current.revoked.lock().unwrap(), [holder.session]);
}

#[tokio::test]
async fn a_new_session_is_the_one_that_its_cookie_opens() {
    let sessions = Arc::new(SessionProbe::of("admin"));
    let door = sign_in(sessions.clone(), "admin");
    let (token, lasts) = door.open("admin", false).await.unwrap();
    assert_eq!(lasts, chrono::Duration::hours(1));
    assert_eq!(
        door.open("admin", true).await.unwrap().1,
        chrono::Duration::days(1)
    );
    let h = headers(&[(header::COOKIE, &format!("{SESSION_COOKIE}={token}"))]);
    let holder = door.holder(&h).await.unwrap();
    assert_eq!(sessions.created.lock().unwrap()[0], holder.session);
    assert_ne!(holder.session, token);
}

/// Somebody who is signed in while the server is updated stays so.
#[test]
fn the_name_of_a_session_stays_through_versions_and_hides_the_password() {
    let name = |username, password, secret: &[u8], token| {
        let sessions = Arc::new(SessionProbe::of("admin"));
        with(sessions, username, password, secret)
            .identity(token, password)
            .unwrap()
    };
    let secret = b"owned-session-signing-secret-for-test";
    let session = name("admin", "first-password", secret, "browser-token");
    assert_eq!(
        session,
        "75f7d1f64320b2af8e5115fb2f68c190a07226d2b2177cce77a8f40af73f88d7"
    );
    for other in [
        name("admin", "second-password", secret, "browser-token"),
        name("other-admin", "first-password", secret, "browser-token"),
        name("admin", "first-password", secret, "other-token"),
        name("admin", "first-password", b"other", "browser-token"),
    ] {
        assert_ne!(session, other);
    }
}

#[test]
fn a_password_that_is_wrong_too_often_waits() {
    let door = sign_in(Arc::new(SessionProbe::of("admin")), "admin");
    for (username, password) in [("admin", "x"), ("x", "admin"), ("", "")] {
        assert!(matches!(
            door.password(username, password).unwrap(),
            Attempt::Wrong
        ));
    }
    assert!(matches!(
        door.password("admin", "admin").unwrap(),
        Attempt::Proven(_)
    ));
    for _ in 0..3 {
        assert!(matches!(
            door.password("admin", "x").unwrap(),
            Attempt::Wrong
        ));
    }
    assert!(matches!(
        door.password("admin", "x").unwrap(),
        Attempt::Held { now: true, .. }
    ));
    // Also the right one, or it could still be guessed.
    assert!(matches!(
        door.password("admin", "admin").unwrap(),
        Attempt::Held { now: false, .. }
    ));
}

#[test]
fn an_address_is_home_or_outside_and_nothing_else() {
    let addresses = |home: &str| Addresses {
        home: home.into(),
        outside: Some("https://photos.example.com".into()),
        all_outside: false,
    };
    let now = addresses("http://192.168.0.10:8081");
    let asked = |host: &str| headers(&[(header::HOST, host)]);
    assert!(now.opens_all(&asked("192.168.0.10:8081")));
    assert!(!now.opens_all(&asked("photos.example.com")));
    assert!(!now.opens_all(&HeaderMap::new()));
    // The owner decides whether the outside address opens as much.
    let everywhere = Addresses {
        all_outside: true,
        ..now.clone()
    };
    for (addresses, opens) in [(&now, false), (&everywhere, true)] {
        assert!(addresses.opens_all(&asked("192.168.0.10:8081")));
        assert_eq!(addresses.opens_all(&asked("photos.example.com")), opens);
    }
    // A cookie for encrypted connections alone would never come back over a plain one.
    assert!(now.encrypted(&asked("photos.example.com")));
    assert!(!now.encrypted(&asked("192.168.0.10:8081")));
    assert!(!now.encrypted(&HeaderMap::new()));
    assert!(addresses("https://home.example.com").encrypted(&asked("home.example.com")));
    // The app shows the pages of the home address encrypted, on the same port.
    let from = |host: &str, page: &str| headers(&[(header::HOST, host), (header::ORIGIN, page)]);
    let app = from("192.168.0.10:8081", "https://192.168.0.10:8081");
    assert!(now.encrypted(&app) && now.same_origin(&app).is_ok());
    assert!(!now.encrypted(&from("192.168.0.10:8081", "http://192.168.0.10:8081")));
    assert!(!now.encrypted(&from("192.168.0.10:8081", "https://192.168.0.10")));
    let short = addresses("http://192.168.0.10");
    assert!(short.encrypted(&from("192.168.0.10:80", "https://192.168.0.10:80")));

    for (name, value, ours) in [
        (header::ORIGIN, "http://192.168.0.10:8081", true),
        (header::ORIGIN, "https://photos.example.com", true),
        (header::ORIGIN, "https://192.168.0.10:8081", true),
        (header::ORIGIN, "https://192.168.0.10", false),
        (header::ORIGIN, "https://evil.invalid", false),
        (header::REFERER, "http://192.168.0.10:8081/app", true),
        (header::REFERER, "https://192.168.0.10:8081/app", true),
        (header::REFERER, "https://evil.invalid/app", false),
        (header::REFERER, "nowhere", false),
    ] {
        let sent = now.same_origin(&headers(&[(name, value)]));
        assert_eq!(sent.is_ok(), ours, "{value}");
    }
    assert!(now.same_origin(&HeaderMap::new()).is_ok());
}

#[tokio::test]
async fn a_new_password_holds_at_once_and_after_a_restart_and_ends_the_sessions() {
    use std::os::unix::fs::PermissionsExt;
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().canonicalize().unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    let kept = root.join("admin_password");
    let sessions = Arc::new(SessionProbe::of("admin"));
    let mut door = sign_in(sessions.clone(), "admin");
    door.who.password = AdminPassword::fixed("the first password", Some(kept.clone()));
    let h = headers(&[(header::COOKIE, "ig_control_session=browser-token")]);
    let holder = door.holder(&h).await.unwrap();

    door.change_password(&holder, "one that is chosen")
        .await
        .unwrap();
    let proven = |password| matches!(door.password("admin", password), Ok(Attempt::Proven(_)));
    assert!(proven("one that is chosen") && !proven("the first password"));
    // The same cookie asks for another session now, and that one was never opened.
    assert_ne!(
        door.identity("browser-token", "one that is chosen")
            .unwrap(),
        holder.session
    );

    let mode = std::fs::metadata(&kept).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let text = std::fs::read_to_string(&kept).unwrap();
    let holds = |installed| muselens_core::setup::admin_password::holding(installed, Some(&text));
    assert_eq!(holds("the first password"), "one that is chosen");
    assert_eq!(holds("one after forgetting"), "one after forgetting");
    // Whoever had proven the one before while it changed gets a session that opens nothing.
    let (late, _) = door.open("the first password", false).await.unwrap();
    let created = sessions.created.lock().unwrap().clone();
    assert_ne!(
        created.last(),
        Some(&door.identity(&late, "one that is chosen").unwrap())
    );
}
