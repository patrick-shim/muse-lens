//! Synchronous inherited Windows pipes run on dedicated threads. Async callers
//! retain deadlines; a failed or timed-out write ends all writing.
use super::{Error, Kind, MAX_FRAME, Mutex, Result, Value, strict_json};
use crate::waiting::{
    cancellation::Cancellation,
    wake::{self, Instant, timeout_at},
};
use std::{
    io::{BufRead, BufReader, Read, Write},
    sync::atomic::{AtomicBool, Ordering},
};
use tokio::sync::{mpsc, oneshot};

type WriteRequest = (Vec<u8>, oneshot::Sender<std::io::Result<()>>);

pub(super) struct Transport {
    read: Mutex<mpsc::Receiver<Result<Value>>>,
    write: mpsc::Sender<WriteRequest>,
    write_broken: AtomicBool,
}

impl Transport {
    pub(super) fn inherited(cancel: Cancellation) -> Result<Self> {
        let (reply, read) = mpsc::channel(2);
        let (write, mut requests) = mpsc::channel::<WriteRequest>(1);
        std::thread::Builder::new()
            .name("muselens-stdin".into())
            .spawn(move || {
                let mut input = BufReader::new(std::io::stdin().lock());
                loop {
                    let mut bytes = Vec::new();
                    let line = (&mut input)
                        .take((MAX_FRAME + 1) as u64)
                        .read_until(b'\n', &mut bytes);
                    if !matches!(line, Ok(1..=MAX_FRAME)) || bytes.pop() != Some(b'\n') {
                        cancel.cancel();
                        break;
                    }
                    let value =
                        strict_json::parse(&bytes, MAX_FRAME).map_err(|_| Error::new(Kind::Pipe));
                    if value.as_ref().is_ok_and(|frame| {
                        frame.as_object().is_some_and(|object| object.len() == 2)
                            && frame["v"].as_u64() == Some(1)
                            && frame["type"] == "stop"
                    }) {
                        cancel.cancel();
                        continue;
                    }
                    if let Some(at) = value.as_ref().ok().and_then(super::wake_signal) {
                        wake::signal(at);
                        continue;
                    }
                    let failed = value.is_err();
                    if reply.blocking_send(value).is_err() || failed {
                        break;
                    }
                }
            })
            .map_err(crate::base::error::protocol)?;
        std::thread::Builder::new()
            .name("muselens-stdout".into())
            .spawn(move || {
                let mut output = std::io::stdout().lock();
                while let Some((bytes, settled)) = requests.blocking_recv() {
                    let result = output.write_all(&bytes).and_then(|()| output.flush());
                    let failed = result.is_err();
                    let abandoned = settled.send(result).is_err();
                    if failed || abandoned {
                        break;
                    }
                }
            })
            .map_err(crate::base::error::protocol)?;
        Ok(Self {
            read: Mutex::new(read),
            write,
            write_broken: AtomicBool::new(false),
        })
    }

    pub(super) async fn read(&self, deadline: Instant) -> Result<Value> {
        let mut reader = self.read.lock().await;
        timeout_at(deadline, reader.recv())
            .await
            .map_err(|_| Error::new(Kind::PipeTimeout))?
            .ok_or_else(|| Error::new(Kind::Pipe))?
    }

    pub(super) async fn write(&self, bytes: Vec<u8>, deadline: Instant) -> Result<()> {
        if self.write_broken.load(Ordering::SeqCst) {
            return Err(Error::new(Kind::Pipe));
        }
        let (sender, settled) = oneshot::channel();
        let result = timeout_at(deadline, async {
            self.write.send((bytes, sender)).await.map_err(|_| ())?;
            settled.await.map_err(|_| ())?.map_err(|_| ())
        })
        .await;
        if !matches!(result, Ok(Ok(()))) {
            self.write_broken.store(true, Ordering::SeqCst);
            return Err(Error::new(Kind::Pipe));
        }
        Ok(())
    }
}
