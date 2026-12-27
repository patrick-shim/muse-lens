//! A task writes to a non-blocking copy of stderr and gives up on a full one.
use super::TraceSink;
use rustix::{
    fs::{OFlags, fcntl_getfl, fcntl_setfl},
    io::{dup, write},
};
use std::{os::fd::OwnedFd, time::Duration};
use tokio::io::unix::AsyncFd;

impl TraceSink {
    pub fn inherited() -> Option<Self> {
        Self::from_descriptor(dup(std::io::stderr()).ok()?)
    }
    pub(crate) fn from_descriptor(output: OwnedFd) -> Option<Self> {
        tokio::runtime::Handle::try_current().ok()?;
        let flags = fcntl_getfl(&output).ok()?;
        fcntl_setfl(&output, flags | OFlags::NONBLOCK).ok()?;
        let output = AsyncFd::new(output).ok()?;
        let (sink, mut lines) = Self::channels();
        tokio::spawn(async move {
            let mut truncated = false;
            while let Some(line) = lines.next().await {
                if !write_auxiliary(&output, &line, &mut truncated).await {
                    lines.lost();
                }
            }
        });
        Some(sink)
    }
}
pub(super) async fn write_auxiliary(
    output: &AsyncFd<OwnedFd>,
    line: &[u8],
    truncated: &mut bool,
) -> bool {
    let mut bytes = Vec::with_capacity(line.len() + 1);
    if *truncated {
        bytes.push(b'\n');
    }
    bytes.extend_from_slice(line);
    let mut offset = 0;
    let result = tokio::time::timeout(Duration::from_millis(20), async {
        while offset < bytes.len() {
            let mut ready = output.writable().await.map_err(|_| ())?;
            match ready
                .try_io(|fd| write(fd.get_ref(), &bytes[offset..]).map_err(std::io::Error::from))
            {
                Ok(Ok(0)) | Ok(Err(_)) => return Err(()),
                Ok(Ok(count)) => offset += count,
                Err(_) => {}
            }
        }
        Ok::<_, ()>(())
    })
    .await;
    let complete = matches!(result, Ok(Ok(())));
    *truncated = !complete && (offset > 0 || *truncated);
    complete
}
