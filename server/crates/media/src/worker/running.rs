//! The program: starting, going on and stopping.
use super::*;

async fn wait_for_shutdown(
    mut terminate: tokio::signal::unix::Signal,
    mut interrupt: tokio::signal::unix::Signal,
) {
    let received = tokio::select! {
        received = terminate.recv() => received,
        received = interrupt.recv() => received,
    };
    if received.is_none() {
        tracing::error!(event = "shutdown_signal_stream_closed");
        std::future::pending::<()>().await;
    }
}
pub(super) async fn start_until_ready(
    mut start: impl AsyncFnMut() -> Result<()>,
    stopped: &mut watch::Receiver<bool>,
    backoff: &mut Backoff,
) -> Result<bool> {
    while !*stopped.borrow() {
        // Keep ownership of an in-flight archive check until it finishes.
        match start().await {
            Ok(()) => return Ok(!*stopped.borrow()),
            Err(error) if transient_worker_failure(&error) => {
                let delay = backoff.next_delay();
                tracing::warn!(event="start_delayed",stage="startup",error_type=%error.code,consecutive_failures=backoff.failures(),retry_delay_seconds=delay.as_secs(),"Transient worker startup failure; retrying in process");
                tokio::select! {
                    _ = tokio::time::sleep(delay) => (),
                    changed = stopped.changed() => {
                        if changed.is_err() {
                            return Ok(false);
                        }
                    },
                };
            }
            Err(error) => return Err(error),
        }
    }
    Ok(false)
}
pub async fn run(healthcheck: bool) -> Result<()> {
    let environment = worker_environment(std::env::vars_os())?;
    let settings = WorkerProcessSettings::from_map(&environment)?;
    let logs = muselens_core::setup::settings::logs_folder(&environment)?.filter(|_| !healthcheck);
    let arrive = muselens_core::setup::settings::logs_arrive(&environment);
    muselens_logs::start(
        SERVICE,
        "worker",
        &settings.log_level,
        logs.as_deref(),
        arrive,
    )
    .map_err(|_| Error::internal("Worker logging could not initialize."))?;
    let seconds = settings.poll_seconds;
    let retry_max_seconds = settings.retry_max_seconds;
    let mut worker = ArchiveWorker::from_settings(settings).await?;
    if healthcheck {
        worker.verify_readiness(false).await?;
        return Ok(());
    }
    let terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .map_err(|_| Error::unavailable("Worker shutdown signal could not initialize."))?;
    let interrupt = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())
        .map_err(|_| Error::unavailable("Worker interrupt signal could not initialize."))?;
    let (stop, mut stopped) = watch::channel(false);
    let signals = tokio::spawn(async move {
        wait_for_shutdown(terminate, interrupt).await;
        let _ = stop.send(true);
    });
    let mut backoff = Backoff::new(
        Duration::from_secs(u64::from(seconds)),
        Duration::from_secs(u64::from(retry_max_seconds)),
    );
    let started =
        match start_until_ready(async || worker.start().await, &mut stopped, &mut backoff).await {
            Ok(started) => started,
            Err(error) => {
                signals.abort();
                return Err(error);
            }
        };
    backoff.reset();
    let (mut bell, listening) = Bell::new(worker.pool.clone());
    let listening = tokio::spawn(listening);
    let checks = match (worker.checks.take(), worker.worker_id) {
        (Some(checks), Some(id)) if started => {
            let wait = Duration::from_secs(u64::from(seconds));
            Some(tokio::spawn(checks.serve(
                id,
                wait,
                bell.clone(),
                stopped.clone(),
            )))
        }
        _ => None,
    };
    let chores = std::mem::take(&mut worker.chores).into_iter();
    let chores: Vec<_> = chores
        .zip(worker.worker_id.filter(|_| started).into_iter().cycle())
        .map(|(chore, id)| {
            let (bell, stopped) = (bell.clone(), stopped.clone());
            tokio::spawn(async move { chore.beside(id, bell, stopped).await })
        })
        .collect();
    let watch = started.then(|| tokio::spawn(worker.archive_watch().serve(stopped.clone())));
    while started && !*stopped.borrow() {
        match worker.process_one().await {
            Ok(processed) => {
                backoff.reset();
                if !processed {
                    tokio::select! {_ = tokio::time::sleep(Duration::from_secs(u64::from(seconds)))=>(),() = bell.rung()=>(),_ = stopped.changed()=>()};
                }
            }
            Err(error) if transient_worker_failure(&error) => {
                let delay = backoff.next_delay();
                tracing::warn!(event="cycle_failed",stage="worker_cycle",error_type=%error.code,consecutive_failures=backoff.failures(),retry_delay_seconds=delay.as_secs(),"Transient worker cycle failure; retrying in process");
                tokio::select! {_ = tokio::time::sleep(delay)=>(),_ = stopped.changed()=>()};
            }
            Err(error) => {
                tracing::error!(event="cycle_stopped",stage="worker_cycle",error_type=%error.code,"Permanent worker cycle failure; stopping fail closed");
                return Err(error);
            }
        }
    }
    // A check that is not finished is done again by the next worker.
    for beside in checks
        .into_iter()
        .chain(chores)
        .chain(watch)
        .chain([listening])
    {
        beside.abort();
    }
    signals
        .await
        .map_err(|_| Error::internal("Shutdown signal task failed."))?;
    tracing::info!(
        event = "service_stopped",
        stage = "shutdown",
        "Archive worker stopped cleanly"
    );
    Ok(())
}
