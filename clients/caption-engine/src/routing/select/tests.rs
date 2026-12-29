use super::*;
fn target(id: usize, origin: &str) -> Target {
    Target {
        id,
        origin: origin.into(),
        model: "vision:latest".into(),
        digest: "a".repeat(64),
    }
}
#[test]
fn two_slow_observations_hold_recovery_and_alias_never_falls_back() {
    let targets = vec![target(0, "http://10.1.2.3"), target(2, "http://127.0.0.1")];
    let mut state = cache::Cache::default();
    for t in &targets {
        let e = state.upsert(t);
        e.measured = 10;
        e.benchmark = Some(if t.id == 2 { 121 } else { 100 });
        e.sequence = 1;
    }
    let observations = vec![
        Observation {
            id: 0,
            local: false,
            reason: "ready".into(),
            ms: Some(100),
        },
        Observation {
            id: 2,
            local: true,
            reason: "ready".into(),
            ms: Some(121),
        },
        Observation {
            id: 1,
            local: true,
            reason: "self_alias".into(),
            ms: None,
        },
    ];
    assert_eq!(
        select(&mut observations.clone(), &mut state, &targets, None, 20),
        vec![2, 0]
    );
    assert_eq!(
        select(&mut observations.clone(), &mut state, &targets, None, 21),
        vec![2, 0]
    );
    state.upsert(&targets[1]).sequence += 1;
    assert_eq!(
        select(&mut observations.clone(), &mut state, &targets, None, 22),
        vec![0, 2]
    );
    assert_eq!(state.get(&targets[1]).unwrap().hold_until, 322);
    assert_eq!(
        select(&mut observations.clone(), &mut state, &targets, None, 23),
        vec![0, 2]
    );
    assert_eq!(state.get(&targets[1]).unwrap().hold_until, 322);
    assert!(state.get(&targets[1]).unwrap().recovery_due(322));
    let mut recovered = observations.clone();
    recovered[1].ms = Some(90);
    assert_eq!(
        select(&mut recovered, &mut state, &targets, None, 22),
        vec![0, 2]
    );
    assert_eq!(
        select(
            &mut observations.clone(),
            &mut state,
            &targets,
            Some(1),
            400
        ),
        vec![2, 0]
    );
}
#[test]
fn explicit_threshold_keeps_a_slow_computer_that_is_alone() {
    let target = target(2, "http://127.0.0.1");
    let mut state = cache::Cache::default();
    let mut observations = vec![Observation {
        id: 2,
        local: true,
        reason: "ready".into(),
        ms: Some(2000),
    }];
    assert_eq!(
        select(&mut observations, &mut state, &[target], Some(1), 10),
        vec![2]
    );
    assert_eq!(observations[0].reason, "slow_only");
}
#[test]
fn benchmark_fallback_and_changed_threshold_release_old_hold() {
    let targets = vec![target(0, "http://10.1.2.3"), target(2, "http://127.0.0.1")];
    let mut state = cache::Cache::default();
    for target in &targets {
        let entry = state.upsert(target);
        entry.measured = 10;
        entry.sequence = 1;
        entry.benchmark = Some(if target.id == 2 { 200 } else { 100 });
        entry.benchmark_confirm = entry.benchmark;
    }
    // Remote normal photos are slow, but the identical fruit fixture is fast.
    state.upsert(&targets[0]).samples = vec![1000, 1000, 1000];
    let observations = vec![
        Observation {
            id: 0,
            local: false,
            reason: "ready".into(),
            ms: Some(1000),
        },
        Observation {
            id: 2,
            local: true,
            reason: "ready".into(),
            ms: Some(200),
        },
    ];
    assert_eq!(
        select(&mut observations.clone(), &mut state, &targets, None, 20),
        vec![0, 2]
    );
    assert_eq!(state.get(&targets[1]).unwrap().hold_until, 320);
    // Changing the threshold immediately releases the automatic hold.
    assert_eq!(
        select(&mut observations.clone(), &mut state, &targets, Some(1), 21),
        vec![2, 0]
    );
    assert_eq!(state.get(&targets[1]).unwrap().hold_until, 0);
}
#[test]
fn remote_ranking_uses_one_sample_class_and_last_local_survives_auto_hold() {
    let targets = vec![
        target(0, "http://10.1.2.3"),
        target(1, "http://10.1.2.4"),
        target(2, "http://127.0.0.1"),
    ];
    let mut state = cache::Cache::default();
    for t in &targets {
        let e = state.upsert(t);
        e.measured = 10;
        e.sequence = 1;
        e.benchmark = Some(if t.id == 0 { 100 } else { 200 });
    }
    state.upsert(&targets[0]).samples = vec![1000, 1000, 1000];
    let observations = vec![
        Observation {
            id: 0,
            local: false,
            reason: "ready".into(),
            ms: Some(1000),
        },
        Observation {
            id: 1,
            local: false,
            reason: "ready".into(),
            ms: Some(200),
        },
    ];
    assert_eq!(
        select(&mut observations.clone(), &mut state, &targets, None, 20),
        vec![0, 1]
    );
    state.upsert(&targets[1]).samples = vec![500, 500, 500];
    assert_eq!(
        select(&mut observations.clone(), &mut state, &targets, None, 20),
        vec![1, 0]
    );
    let e = state.upsert(&targets[2]);
    e.hold_until = 320;
    e.evaluated = e.sequence;
    let mut local = vec![Observation {
        id: 2,
        local: true,
        reason: "ready".into(),
        ms: Some(200),
    }];
    assert_eq!(select(&mut local, &mut state, &targets, None, 21), vec![2]);
    // Still used while held, and the plan says that it is slow.
    assert_eq!(local[0].reason, "slow_only");
}
