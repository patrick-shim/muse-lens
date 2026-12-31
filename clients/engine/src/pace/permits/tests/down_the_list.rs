//! A long wait halfway down a list, with its page and job.
use super::*;

#[tokio::test(start_paused = true)]
async fn a_scroll_waits_for_a_long_rest_and_keeps_the_job() {
    let fixture = Fixture::new();
    fixture.rules().slow_down_lists();
    let pace = fixture.open();
    let started = Instant::now();
    let scroll = async || {
        tokio::time::advance(Duration::from_secs(2)).await;
        pace.permit(Wanted::List, false, &cancel()).await
    };
    for _ in 0..100 {
        scroll().await.unwrap();
    }
    assert!(started.elapsed() > Duration::from_secs(3_600));
    assert_eq!(fixture.rules().granted, 100);
    // The owner's stop, a 429 and the limit of a day end it as before.
    let day = 24 * 3_600;
    while started.elapsed().as_secs() < day {
        match scroll().await {
            Ok(_) => {}
            Err(error) => {
                let hold = error.hold().unwrap();
                assert_eq!(hold.reason, WaitReason::Limit);
                assert!(hold.seconds.unwrap() > KEEP_LIST_WAIT);
                assert!(fixture.rules().granted >= 125);
                return;
            }
        }
    }
    panic!("no limit of a day");
}

#[tokio::test(start_paused = true)]
async fn the_owner_ends_a_long_wait_down_the_list_at_once() {
    let fixture = Fixture::new();
    fixture.rules().slow_down_lists();
    let pace = fixture.open();
    let cancel = cancel();
    let stop = cancel.clone();
    let stopped = Arc::new(Mutex::new(None));
    let at = stopped.clone();
    *locked(&fixture.host.on_rest) = Some(Box::new(move |seconds| {
        if seconds > 600 {
            let (stop, at) = (stop.clone(), at.clone());
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(120)).await;
                *locked(&at) = Some(Instant::now());
                stop.cancel();
            });
        }
    }));
    let error = loop {
        tokio::time::advance(Duration::from_secs(2)).await;
        if let Err(error) = pace.permit(Wanted::List, false, &cancel).await {
            break error;
        }
    };
    assert_eq!(error.kind, Kind::Stopped);
    assert!(locked(&stopped).unwrap().elapsed() < Duration::from_secs(1));
}

#[tokio::test(start_paused = true)]
async fn an_update_or_a_429_ends_a_long_wait_down_the_list() {
    for (at, kind) in [Kind::AppUpdate, Kind::ServerUpdate, Kind::PaceWait]
        .into_iter()
        .enumerate()
    {
        let fixture = Fixture::new();
        fixture.rules().slow_down_lists();
        let pace = fixture.open();
        let (host, rules) = (fixture.host.clone(), fixture.server.rules.clone());
        let began = Arc::new(Mutex::new(None));
        let begins = began.clone();
        *locked(&fixture.host.on_rest) = Some(Box::new(move |seconds| {
            if seconds <= 600 {
                return;
            }
            *locked(&begins) = Some(Instant::now());
            match at {
                0 => host.updates.store(true, Ordering::Relaxed),
                1 => locked(&rules).updates = true,
                _ => {
                    locked(&host.facts).slow_down = Some(SeenSlowDown {
                        at_ms: now_ms(),
                        retry_after_at_ms: None,
                    });
                }
            }
        }));
        let error = loop {
            tokio::time::advance(Duration::from_secs(2)).await;
            if let Err(error) = pace.permit(Wanted::List, false, &cancel()).await {
                break error;
            }
        };
        assert_eq!(error.kind, kind);
        assert!(locked(&began).unwrap().elapsed() < Duration::from_secs(40));
        if kind == Kind::PaceWait {
            assert_eq!(error.hold().unwrap().reason, WaitReason::SlowDown);
            assert_eq!(fixture.rules().slow_downs.len(), 1);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn developer_mode_ends_a_long_wait_down_the_list() {
    let fixture = Fixture::new();
    fixture.rules().slow_down_lists();
    let pace = fixture.open();
    let rules = fixture.server.rules.clone();
    let told = Arc::new(Mutex::new(Vec::new()));
    let tells = told.clone();
    *locked(&fixture.host.on_rest) = Some(Box::new(move |seconds| {
        if seconds > 600 {
            locked(&tells).push(Instant::now());
        }
    }));
    let scroll = async || {
        tokio::time::advance(Duration::from_secs(2)).await;
        pace.permit(Wanted::List, false, &cancel()).await.unwrap();
    };
    while locked(&told).is_empty() {
        scroll().await;
    }
    // It was sat out to its end, and told once.
    assert!(locked(&told)[0].elapsed() > Duration::from_secs(600));
    assert_eq!(locked(&told).len(), 1);
    locked(&told).clear();
    let tells = told.clone();
    *locked(&fixture.host.on_rest) = Some(Box::new(move |seconds| {
        if seconds > 600 {
            locked(&tells).push(Instant::now());
            let mut rules = locked(&rules);
            let now = START + rules.started.elapsed().as_secs() as i64;
            rules.pace.develop(now).unwrap();
        }
    }));
    while locked(&told).is_empty() {
        scroll().await;
    }
    assert!(locked(&told)[0].elapsed() <= Duration::from_secs(62));
}
