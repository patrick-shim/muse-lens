//! What a panic leaves in the log: where it happened, in which thread. Its message may
//! quote the data it failed on, so it goes only to standard error, as before.
use std::panic;

pub(crate) fn record() {
    let before = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let place = info.location().map(ToString::to_string).unwrap_or_default();
        let thread = std::thread::current();
        let thread = thread.name().unwrap_or("unnamed");
        tracing::error!(code = "panic", place, thread);
        before(info);
    }));
}
