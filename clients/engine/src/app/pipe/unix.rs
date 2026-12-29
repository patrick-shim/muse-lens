//! Non-blocking inherited descriptors.
use super::{Error, Kind, MAX_FRAME, Mutex, Result, Value, strict_json};
use crate::waiting::{
    cancellation::Cancellation,
    wake::{Instant, timeout_at},
};
use rustix::{
    fs::{OFlags, fcntl_getfl, fcntl_setfl},
    io::{dup, read, write},
};
use std::os::fd::OwnedFd;
use tokio::io::unix::AsyncFd;

fn failed<E>(_: E) -> Error {
    Error::new(Kind::Pipe)
}

pub(super) struct Transport {
    input: AsyncFd<OwnedFd>,
    output: AsyncFd<OwnedFd>,
    buffer: Mutex<Vec<u8>>,
}
impl Transport {
    /// The app stops this process with a signal, so nothing here cancels the run.
    pub(super) fn inherited(_: Cancellation) -> Result<Self> {
        Self::descriptors(
            dup(std::io::stdin()).map_err(failed)?,
            dup(std::io::stdout()).map_err(failed)?,
        )
    }
    pub(super) fn descriptors(input: OwnedFd, output: OwnedFd) -> Result<Self> {
        for fd in [&input, &output] {
            let flags = fcntl_getfl(fd).map_err(failed)?;
            fcntl_setfl(fd, flags | OFlags::NONBLOCK).map_err(failed)?;
        }
        Ok(Self {
            input: AsyncFd::new(input).map_err(failed)?,
            output: AsyncFd::new(output).map_err(failed)?,
            buffer: Mutex::new(Vec::new()),
        })
    }
    pub(super) async fn write(&self, bytes: Vec<u8>, deadline: Instant) -> Result<()> {
        let mut offset = 0;
        while offset < bytes.len() {
            let mut ready = timeout_at(deadline, self.output.writable())
                .await
                .map_err(failed)?
                .map_err(failed)?;
            match ready
                .try_io(|fd| write(fd.get_ref(), &bytes[offset..]).map_err(std::io::Error::from))
            {
                Ok(Ok(0)) => return Err(Error::new(Kind::Pipe)),
                Ok(Ok(n)) => offset += n,
                Ok(Err(error)) => return Err(failed(error)),
                Err(_) => {}
            }
        }
        Ok(())
    }
    pub(super) async fn read(&self, deadline: Instant) -> Result<Value> {
        let mut buffer = self.buffer.lock().await;
        loop {
            if let Some(newline) = buffer.iter().position(|b| *b == b'\n') {
                let frame = buffer.drain(..=newline).collect::<Vec<_>>();
                return strict_json::parse(&frame[..frame.len() - 1], MAX_FRAME).map_err(failed);
            }
            if buffer.len() >= MAX_FRAME {
                return Err(Error::new(Kind::Pipe));
            }
            let mut bytes = vec![0u8; 65536];
            let remaining = MAX_FRAME - buffer.len();
            let mut ready = timeout_at(deadline, self.input.readable())
                .await
                .map_err(|_| Error::new(Kind::PipeTimeout))?
                .map_err(failed)?;
            match ready.try_io(|fd| {
                read(fd.get_ref(), &mut bytes[..remaining.min(65536)]).map_err(std::io::Error::from)
            }) {
                Ok(Ok(0)) => return Err(Error::new(Kind::Pipe)),
                Ok(Ok(n)) => buffer.extend_from_slice(&bytes[..n]),
                Ok(Err(error)) => return Err(failed(error)),
                Err(_) => {}
            }
        }
    }
}
