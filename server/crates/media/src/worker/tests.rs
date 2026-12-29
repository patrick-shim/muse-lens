use super::running::{start_until_ready, unless_stuck};
use super::{command_arguments, invalid_command_event, runtime_failure_event, worker_environment};
use muselens_core::{Error, ErrorKind, base::retry::Backoff};
use std::{ffi::OsString, time::Duration};
use tokio::sync::{Notify, watch};

#[tokio::test]
async fn startup_retries_transient_failures_on_the_same_operation() {
    let (_stop, mut stopped) = watch::channel(false);
    let mut attempts = 0;
    let mut backoff = Backoff::new(Duration::ZERO, Duration::ZERO);
    let ready = start_until_ready(
        async || {
            attempts += 1;
            if attempts < 3 {
                Err(Error::unavailable("Fixture archive is unavailable."))
            } else {
                Ok(())
            }
        },
        &mut stopped,
        &mut backoff,
    )
    .await
    .unwrap();
    assert!(ready);
    assert_eq!(attempts, 3);
    assert_eq!(backoff.failures(), 2);
}

#[tokio::test]
async fn permanent_startup_failure_is_returned_without_retry() {
    let (_stop, mut stopped) = watch::channel(false);
    let mut attempts = 0;
    let error = start_until_ready(
        async || {
            attempts += 1;
            Err(Error::conflict("Fixture archive identity is invalid."))
        },
        &mut stopped,
        &mut Backoff::new(Duration::ZERO, Duration::ZERO),
    )
    .await
    .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Conflict);
    assert_eq!(attempts, 1);
}

#[tokio::test]
async fn shutdown_interrupts_startup_backoff_without_another_attempt() {
    let (stop, mut stopped) = watch::channel(false);
    let mut attempts = 0;
    let ready = tokio::time::timeout(
        Duration::from_secs(1),
        start_until_ready(
            async || {
                attempts += 1;
                stop.send(true).unwrap();
                Err(Error::unavailable("Fixture archive is unavailable."))
            },
            &mut stopped,
            &mut Backoff::new(Duration::from_secs(3600), Duration::from_secs(3600)),
        ),
    )
    .await
    .expect("Shutdown must interrupt the hour-long retry wait")
    .unwrap();
    assert!(!ready);
    assert_eq!(attempts, 1);
}

#[tokio::test]
async fn stopped_startup_dispatches_no_archive_operation() {
    let (_stop, mut stopped) = watch::channel(true);
    let mut attempts = 0;
    let ready = start_until_ready(
        async || {
            attempts += 1;
            Ok(())
        },
        &mut stopped,
        &mut Backoff::new(Duration::ZERO, Duration::ZERO),
    )
    .await
    .unwrap();
    assert!(!ready);
    assert_eq!(attempts, 0);
}

#[tokio::test]
async fn shutdown_keeps_an_in_flight_startup_owned_until_completion() {
    let (stop, mut stopped) = watch::channel(false);
    let entered = Notify::new();
    let release = Notify::new();
    let mut completed = false;
    let mut backoff = Backoff::new(Duration::ZERO, Duration::ZERO);
    let start = start_until_ready(
        async || {
            entered.notify_one();
            release.notified().await;
            completed = true;
            Ok(())
        },
        &mut stopped,
        &mut backoff,
    );
    let shutdown = async {
        entered.notified().await;
        stop.send(true).unwrap();
        tokio::task::yield_now().await;
        release.notify_one();
    };
    let (ready, ()) = tokio::join!(start, shutdown);
    assert!(!ready.unwrap());
    assert!(completed);
}

#[test]
fn fatal_events_are_single_bounded_json_records_without_private_messages() {
    let secret = "private path and database detail";
    let error = Error::new(ErrorKind::Internal, format!("{}!", "x".repeat(100)), secret);
    let line = runtime_failure_event(&error);
    assert_eq!(line.matches('\n').count(), 1);
    assert!(!line.contains(secret));
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["error_type"], "internal_error");

    let usage: serde_json::Value = serde_json::from_str(&invalid_command_event()).unwrap();
    assert_eq!(usage["error_type"], "invalid_command");
}

#[cfg(unix)]
#[test]
fn non_utf8_process_input_is_rejected_without_panicking() {
    use std::os::unix::ffi::OsStringExt;

    assert!(command_arguments([OsString::from_vec(vec![0xff])]).is_err());
    assert!(
        worker_environment([(
            OsString::from("MUSELENS_LOG_LEVEL"),
            OsString::from_vec(vec![0xff]),
        )])
        .is_err()
    );

    let ignored = worker_environment([(
        OsString::from_vec(vec![0xff]),
        OsString::from_vec(vec![0xff]),
    )])
    .unwrap();
    assert!(ignored.is_empty());
}

#[tokio::test]
async fn a_step_that_hangs_ends_only_while_everything_answers() {
    let look = Duration::from_millis(20);
    let hangs = || std::future::pending::<Result<(), Error>>();
    let looks = std::cell::Cell::new(0);
    let looked = || {
        looks.set(looks.get() + 1);
        looks.get()
    };
    let error = unless_stuck(hangs(), look, async || looked() > 0)
        .await
        .unwrap_err();
    // The program ends with it and does not try the same step again.
    assert_eq!((error.kind, looks.take()), (ErrorKind::Internal, 3));

    // The archive is away at every third look, so it is waited for.
    let waits = unless_stuck(hangs(), look, async || looked() % 3 != 0);
    assert!(tokio::time::timeout(look * 15, waits).await.is_err());

    // One that takes long and ends is left alone.
    let slow = async {
        tokio::time::sleep(look * 2).await;
        Ok(7)
    };
    let ended = unless_stuck(slow, look, async || true).await;
    assert_eq!(ended.unwrap(), 7);
}
