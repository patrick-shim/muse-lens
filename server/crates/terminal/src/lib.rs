//! One way to answer, to end and to name commands, for every program of MuseLens that has
//! some. COMMANDS.md tells the rules in words; `rules::broken` finds what does not keep them.
pub mod korean;
pub mod outcome;
pub mod person;
pub mod rules;
pub mod words;

/// To wait for the end of what a command begins.
#[derive(Debug, clap::Args)]
pub struct Wait {
    /// Wait until it has ended
    #[arg(long)]
    pub wait: bool,
    /// Longest time to wait with --wait, in seconds
    #[arg(
        long,
        value_name = "seconds",
        default_value_t = 3600,
        requires = "wait"
    )]
    pub timeout: u64,
}

impl Wait {
    /// How long to wait. Nothing at all when it was not asked for.
    pub fn time(&self) -> std::time::Duration {
        std::time::Duration::from_secs(if self.wait { self.timeout } else { 0 })
    }
}

/// How much of a long list to show.
#[derive(Debug, Clone, Copy, clap::Args)]
pub struct Pages {
    /// How many pages. 0 for all
    #[arg(long, default_value_t = 1)]
    pub pages: u32,
}

impl Pages {
    /// The pages to ask for. A list also ends where the server has no more.
    pub fn each(self) -> std::ops::Range<u32> {
        0..if self.pages == 0 {
            u32::MAX
        } else {
            self.pages
        }
    }
}

/// The owner's word for what cannot be taken back. See `outcome::agreed`.
#[derive(Debug, Clone, Copy, clap::Args)]
pub struct Consent {
    /// Really do it. Without this it only tells what would change and changes nothing
    #[arg(long)]
    pub yes: bool,
}
