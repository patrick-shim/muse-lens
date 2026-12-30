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
    /// 끝날 때까지 기다리기
    #[arg(long)]
    pub wait: bool,
    /// --wait으로 기다릴 가장 긴 시간(초)
    #[arg(long, value_name = "초", default_value_t = 3600, requires = "wait")]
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
    /// 몇 쪽까지. 0이면 모두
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
    /// 정말 하기. 없으면 무엇이 바뀔지만 말하고 아무것도 바꾸지 않습니다
    #[arg(long)]
    pub yes: bool,
}
