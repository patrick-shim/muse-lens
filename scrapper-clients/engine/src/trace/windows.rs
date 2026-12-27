//! A thread writes to stderr, because an inherited pipe cannot be made non-blocking.
use super::TraceSink;
use std::io::Write;

impl TraceSink {
    pub fn inherited() -> Option<Self> {
        let runtime = tokio::runtime::Handle::try_current().ok()?;
        let (sink, mut lines) = Self::channels();
        std::thread::Builder::new()
            .name("scrapper-trace".into())
            .spawn(move || {
                let mut error = std::io::stderr().lock();
                while let Some(line) = runtime.block_on(lines.next()) {
                    if error.write_all(&line).and_then(|()| error.flush()).is_err() {
                        lines.lost();
                        break;
                    }
                }
            })
            .ok()?;
        Some(sink)
    }
}
