use super::{
    book::{Choice, Mode},
    *,
};
fn book() -> Book {
    Book {
        slots: std::array::from_fn(|_| None),
        threshold: None,
        choice: None,
    }
}
#[test]
fn the_owner_says_who_writes_and_who_comes_first() {
    let mut b = book();
    for (id, origin) in [
        None,
        Some("http://10.1.2.3:11434"),
        Some("http://10.1.2.4:11434"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut config = Config {
            archive: Uuid::nil(),
            provider: Some("ollama".into()),
            keyed: false,
            model: "fixture".into(),
            digest: "a".repeat(64),
            origin: origin.map(str::to_owned),
            approved: None,
        };
        config.approved = origin.map(|_| format!("{}/{}", config.account(), config.digest));
        b.slots[id] = Some(config);
    }
    b.threshold = Some(6);
    let found = |own: &str| Plan {
        order: vec![0, 1, 2],
        observations: vec![caption_routing::Observation {
            id: 0,
            local: true,
            reason: own.into(),
            ms: Some(1),
        }],
    };
    let who = |b: &Book| b.allowed().iter().map(|t| t.id).collect::<Vec<_>>();
    let choose = |mode, order: &[usize]| {
        Some(Choice {
            mode,
            order: order.to_vec(),
        })
    };
    assert_eq!(
        (who(&b), b.limit(), b.allows_hosted()),
        (vec![0, 1, 2], Some(6), true)
    );
    assert_eq!(b.arrange(found("ready")).order, [0, 1, 2]);
    b.choice = choose(Mode::Auto, &[2, 0, 1]);
    assert_eq!(b.arrange(found("ready")).order, [2, 0, 1]);
    // Too slow comes last, whatever the order says.
    assert_eq!(b.arrange(found("slow_local")).order, [2, 1, 0]);
    b.choice = choose(Mode::Own, &[]);
    assert_eq!(
        (who(&b), b.limit(), b.allows_hosted()),
        (vec![0], None, false)
    );
    b.choice = choose(Mode::Chosen, &[2, 0]);
    assert_eq!(
        (who(&b), b.limit(), b.allows_hosted()),
        (vec![0, 2], None, false)
    );
    assert_eq!(b.arrange(found("slow_local")).order, [2, 0, 1]);
}
#[test]
fn excludes_unselected_and_failed_routes_without_local_retry() {
    let mut b = book();
    for id in 0..3 {
        b.slots[id] = Some(Config {
            archive: Uuid::nil(),
            provider: Some("ollama".into()),
            keyed: false,
            model: "fixture".into(),
            digest: "a".repeat(64),
            origin: None,
            approved: None,
        });
    }
    let mut router = Router {
        plan: Some(Plan {
            order: vec![2, 1],
            observations: vec![],
        }),
        ..Router::default()
    };
    assert_eq!(router.order(&b), vec![2, 1]);
    router.failed[2] = Some(Instant::now() + Duration::from_secs(30));
    assert_eq!(router.order(&b), vec![1]);
    router.failed[1] = Some(Instant::now() + Duration::from_secs(30));
    assert!(router.order(&b).is_empty());
}
/// The one that is through with this photo still writes the others.
#[tokio::test]
async fn a_wanted_computer_that_does_not_answer_is_not_the_absence_of_all() {
    let mut b = book();
    let config = |origin: &str, provider: &str| {
        let mut c = Config {
            archive: Uuid::nil(),
            provider: Some(provider.into()),
            keyed: false,
            model: "fixture".into(),
            digest: "a".repeat(64),
            origin: Some(origin.into()),
            approved: None,
        };
        if provider != "ollama" {
            c.digest = c.account();
        }
        c
    };
    b.slots[0] = Some(config("http://127.0.0.1:11434", "ollama"));
    // Nothing listens at either.
    b.slots[1] = Some(config("http://127.0.0.1:9", "ollama"));
    b.slots[3] = Some(config(
        "http://127.0.0.1:9/v1/chat/completions",
        "open_ai_compatible",
    ));
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    for (order, wanted, others) in [
        (vec![0], vec![3], true),
        (vec![0, 1], vec![1], true),
        (vec![0, 1], vec![1, 3], true),
        (vec![1], vec![1, 3], false),
    ] {
        let mut router = Router {
            plan: Some(Plan {
                order,
                observations: vec![],
            }),
            ..Router::default()
        };
        let found = router.select(Path::new("/"), &b, &http, &wanted).await;
        assert!(match found {
            Found::Others => others,
            Found::Nobody => !others,
            Found::Computer(..) => false,
        });
    }
}
#[test]
fn expired_failure_requires_successful_shared_reprobe() {
    let now = Instant::now();
    let mut router = Router {
        plan: Some(Plan {
            order: vec![],
            observations: vec![],
        }),
        ..Router::default()
    };
    router.failed[1] = Some(now + Duration::from_secs(30));
    assert!(!router.refresh_due(now));
    let later = now + Duration::from_secs(31);
    assert!(router.refresh_due(later));
    router.accept_plan(
        &Plan {
            order: vec![2],
            observations: vec![],
        },
        later,
    );
    assert!(router.failed[1].is_some());
    assert!(!router.refresh_due(later));
    let recovered = later + Duration::from_secs(31);
    router.accept_plan(
        &Plan {
            order: vec![1, 2],
            observations: vec![],
        },
        recovered,
    );
    assert!(router.failed[1].is_none());
}
/// The app holds the lock while it looks at the same computers. That is no failure.
#[cfg(unix)]
#[tokio::test]
async fn a_running_check_of_the_app_is_waited_for() {
    use std::os::unix::fs::PermissionsExt;
    let temporary = tempfile::tempdir().unwrap();
    let dir = std::fs::canonicalize(temporary.path()).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut b = book();
    // Nothing listens there, which is a real answer about this computer.
    b.slots[0] = Some(Config {
        archive: Uuid::nil(),
        provider: Some("ollama".into()),
        keyed: false,
        model: "fixture".into(),
        digest: "a".repeat(64),
        origin: Some("http://127.0.0.1:9".into()),
        approved: None,
    });
    let held = Directory::open(&dir, false)
        .unwrap()
        .open_file("caption-routing.lock".as_ref(), true, true)
        .unwrap();
    held.try_lock().unwrap();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        drop(held);
    });
    let busy = caption_routing::discover(&dir, &b.targets(), None).await;
    assert!(busy.is_busy());
    let plan = Router::default().discover(&dir, &b).await;
    assert!(!plan.is_busy());
    assert_eq!(plan.observations[0].reason, "offline");
}
