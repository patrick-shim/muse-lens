//! What a panic leaves in the log: where it happened, in which thread. Its message may
//! quote the data it failed on, so nobody gets it.
use std::panic;

pub(crate) fn record() {
    panic::set_hook(Box::new(|info| {
        let place = info.location().map(ToString::to_string).unwrap_or_default();
        let thread = std::thread::current();
        let thread = thread.name().unwrap_or("unnamed");
        tracing::error!(event = "panic", place, thread);
        // It may be the last thing that the program does.
        crate::finish();
    }));
}
