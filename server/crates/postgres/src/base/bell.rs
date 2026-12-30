//! Tells the archive worker at once that work waits for it. A ring may get lost, as when the
//! database starts again: the worker also looks by itself every few seconds.
use crate::database_error;
use muselens_core::{Result, base::retry::Backoff};
use sqlx::{PgConnection, PgPool, postgres::PgListener};
use std::time::Duration;
use tokio::sync::watch;

const CHANNEL: &str = "muselens_archive_work";
/// A connection that was cut silently looks as quiet as one without work.
const QUIET: Duration = Duration::from_secs(10 * 60);

/// It is heard when the transaction is committed, and not at all when it is taken back.
pub(crate) async fn ring(db: &mut PgConnection) -> Result<()> {
    sqlx::query("SELECT pg_notify($1,'')")
        .bind(CHANNEL)
        .execute(db)
        .await
        .map_err(database_error)?;
    Ok(())
}

/// What a loop holds that waits for the bell.
#[derive(Clone)]
pub struct Bell(watch::Receiver<()>);
impl Bell {
    /// The bell, and the work that listens to the database for it. That work never ends.
    pub fn new(pool: PgPool) -> (Self, impl Future<Output = ()> + Send) {
        let (rung, bell) = watch::channel(());
        (Self(bell), listen(pool, rung))
    }
    /// Ends at the next ring, or at once when it rang since the last time.
    pub async fn rung(&mut self) {
        if self.0.changed().await.is_err() {
            std::future::pending().await
        }
    }
}
async fn listen(pool: PgPool, rung: watch::Sender<()>) {
    // It may have rung before, or while the connection was lost.
    let ring = || rung.send_replace(());
    listen_on(&pool, CHANNEL, ring, |_| ring()).await;
}

/// Hears what is told on one channel for as long as the program runs. `begins` is called each time
/// the connection is there again: what was told meanwhile is lost.
pub(crate) async fn listen_on(
    pool: &PgPool,
    channel: &'static str,
    begins: impl Fn() + Send + Sync,
    heard: impl Fn(&str) + Send + Sync,
) {
    let mut backoff = Backoff::new(Duration::from_secs(2), Duration::from_secs(60));
    loop {
        if hear(pool, channel, &begins, &heard, &mut backoff)
            .await
            .is_err()
        {
            tracing::debug!(
                event = "bell_silent",
                stage = "bell",
                "New work is found by looking for it"
            );
            tokio::time::sleep(backoff.next_delay()).await;
        }
    }
}
/// Hears one connection until it was quiet for long.
async fn hear(
    pool: &PgPool,
    channel: &str,
    begins: &(impl Fn() + Send + Sync),
    heard: &(impl Fn(&str) + Send + Sync),
    backoff: &mut Backoff,
) -> sqlx::Result<()> {
    let mut listener = PgListener::connect_with(pool).await?;
    listener.listen(channel).await?;
    backoff.reset();
    begins();
    while let Ok(told) = tokio::time::timeout(QUIET, listener.try_recv()).await {
        match told? {
            Some(told) => heard(told.payload()),
            None => begins(),
        }
    }
    Ok(())
}
