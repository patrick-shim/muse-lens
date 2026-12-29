//! A sign of life for the app while the work of this program moves.
//!
//! Every wait of the work is made of short pieces, and every request has a limit. So work that
//! nothing looks after for a while hangs: it waits for something that never comes, or it never
//! gives its thread back. Then there is no sign, and the app ends this program and goes on from
//! the last saved step (`clients/desktop/src/host/base/silence.ts`).
use super::NativePipe;
use std::{
    future::Future,
    pin::pin,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::Duration,
};

const EVERY: Duration = Duration::from_secs(20);

/// Does this work, and tells the app every 20 seconds that it moved since the last time.
pub async fn while_it_moves<F: Future>(pipe: Arc<NativePipe>, work: F) -> F::Output {
    let turns = Arc::new(AtomicU64::new(0));
    let seen = turns.clone();
    // On a thread of its own, or work that holds its thread would also hold the sign back.
    let signs = tokio::spawn(async move {
        let mut last = 0;
        loop {
            tokio::time::sleep(EVERY).await;
            let now = seen.load(Relaxed);
            if now != last {
                pipe.alive().await;
            }
            last = now;
        }
    });
    let mut work = pin!(work);
    let done = std::future::poll_fn(|context| {
        turns.fetch_add(1, Relaxed);
        work.as_mut().poll(context)
    })
    .await;
    signs.abort();
    done
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, BufReader};

    /// The signs that the app got while this work ran for so many minutes.
    async fn signs(minutes: u64, work: impl Future) -> usize {
        let (engine, app) = std::os::unix::net::UnixStream::pair().unwrap();
        app.set_nonblocking(true).unwrap();
        let output = rustix::io::dup(&engine).unwrap();
        let pipe = NativePipe::from_descriptors(engine.into(), output).unwrap();
        let work = tokio::time::timeout(Duration::from_secs(60 * minutes), work);
        let _ = while_it_moves(pipe, work).await;
        let mut lines = BufReader::new(tokio::net::UnixStream::from_std(app).unwrap()).lines();
        let mut signs = 0;
        // The other end is closed once the work is done.
        while let Ok(Some(line)) = lines.next_line().await {
            assert_eq!(line, r#"{"type":"alive","v":1}"#);
            signs += 1;
        }
        signs
    }

    #[tokio::test(start_paused = true)]
    async fn only_work_that_moves_gives_a_sign() {
        let waits = async {
            loop {
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        };
        assert!((14..=15).contains(&signs(5, waits).await));
        // The first look finds the beginning of the work.
        assert_eq!(signs(5, std::future::pending::<()>()).await, 1);
    }

    /// For the hour, the day and the night, after a 429, and for a server, a database or a storage that is away.
    #[tokio::test(start_paused = true)]
    async fn every_long_rest_gives_signs() {
        const REST: f64 = 24.0 * 3600.0;
        let cancel = crate::waiting::cancellation::Cancellation::default();
        let every = 3 * 60;
        let resting = signs(60, cancel.wait(REST)).await;
        let away = signs(
            60,
            crate::waiting::power::Awake::default().wait(REST, &cancel),
        )
        .await;
        for signs in [resting, away] {
            assert!((every - 1..=every).contains(&signs), "{signs}");
        }
    }
}
