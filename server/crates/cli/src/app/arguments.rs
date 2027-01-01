//! What can be asked of the app on the command line.
use super::*;
use crate::shared::{computer_name, hours::HoursChange};
use muselens_terminal::{Consent, Wait};

#[derive(clap::Args)]
pub struct AppArguments {
    /// Data folder of the app. When left out, that of the installed app
    #[arg(long, env = "MUSELENS_APP_DATA", hide_env_values = true, global = true)]
    pub(super) data: Option<PathBuf>,
    #[command(subcommand)]
    pub(super) command: Command,
}
#[derive(clap::Args)]
#[group(required = true, multiple = false)]
pub(super) struct Choice {
    /// Names of profiles
    #[arg(value_parser = crate::shared::profiles::account)]
    pub(super) profile: Option<String>,
    /// All profiles that are on
    #[arg(long)]
    pub(super) all: bool,
}
#[derive(clap::Subcommand)]
pub(super) enum Command {
    /// Start the app without a window
    Start(launch::Start),
    /// Stop its work safely and end the app
    Quit,
    /// Open the window of the app
    Open {
        /// Screen to show first
        #[arg(value_parser = SCREENS)]
        screen: Option<String>,
    },
    /// See whether the window is open, open it or minimize it. Collecting continues while it is
    /// minimized
    Window {
        /// What to do
        #[arg(value_enum, default_value = "show")]
        what: Window,
    },
    /// What it does now
    Status {
        /// Keep showing it whenever it changes
        #[arg(long)]
        watch: bool,
    },
    /// Wait until collecting ends or stops
    Wait {
        /// Longest time to wait, in seconds
        #[arg(long, value_name = "seconds", default_value_t = 3600)]
        timeout: u64,
    },
    /// Choose the profiles to collect
    Choose(Choice),
    /// Begin collecting. Work that was stopped continues
    Collect {
        /// Only this profile. Several are collected one by one in the order written. When
        /// left out, those chosen now
        #[arg(conflicts_with = "all", value_parser = crate::shared::profiles::account)]
        profiles: Vec<String>,
        /// After choosing all profiles that are on
        #[arg(long)]
        all: bool,
        /// When another profile is being collected, set that work aside and change to
        /// this one
        #[arg(long, requires = "profiles")]
        switch: bool,
        /// Change the chosen profiles that are left to these, in this order. The one
        /// being collected is finished when it is among them. Otherwise its photos are
        /// kept and the next one begins
        #[arg(long, requires = "profiles", conflicts_with_all = ["switch", "all"])]
        rest: bool,
        #[command(flatten)]
        wait: Wait,
    },
    /// Pause. It waits until the photos at hand are saved. Until you resume, it also does not
    /// begin when a set is due
    Pause,
    /// Stop and set the work aside. You can choose other profiles, and it continues when you
    /// choose this one again
    Stop,
    /// Continue
    Resume {
        #[command(flatten)]
        wait: Wait,
    },
    /// Try the failed work again
    Retry {
        #[command(flatten)]
        wait: Wait,
    },
    /// Do not continue by itself after the wait
    CancelWait,
    /// Use the Instagram page in the app yourself. Collecting pauses for it, and with --done
    /// the page goes back to the app and collecting continues
    Instagram {
        /// You are done, so give the page back to the app
        #[arg(long)]
        done: bool,
    },
    /// Connect to a server. When it shows digits, accept them on the screens of the server or
    /// with muselens server computers accept. When only the address of the current server
    /// changed, it connects at once without digits
    Connect {
        /// Address that opens the screens of the server in a browser
        #[arg(required_unless_present_any = ["code_file", "stop"], conflicts_with = "code_file")]
        address: Option<String>,
        /// File with a connection code for one use instead of the address. - for the
        /// standard input
        #[arg(long)]
        code_file: Option<PathBuf>,
        /// Name of this computer for the server, up to 64 characters. When left out, the
        /// name of the computer
        #[arg(long, value_parser = computer_name)]
        name: Option<String>,
        /// Do not wait to be accepted any longer
        #[arg(long, conflicts_with_all = ["address", "code_file", "name"])]
        stop: bool,
    },
    /// Check the connection to the server
    Check,
    /// Take this computer off the server. Collecting is paused first. Saved photos stay, and
    /// connect asks to be connected again
    Disconnect {
        #[command(flatten)]
        yes: Consent,
    },
    /// Name of this computer for the server and the other computers
    ComputerName {
        /// New name, up to 64 characters. When left out, it shows the current one
        #[arg(value_parser = computer_name)]
        name: Option<String>,
    },
    /// Sign out of Instagram. You sign in again yourself in the window of the app
    SwitchAccount {
        #[command(flatten)]
        yes: Consent,
    },
    /// Profiles of the server
    #[command(subcommand)]
    Profiles(ProfileCommand),
    /// The caption computers
    #[command(subcommand)]
    Captions(Captions),
    /// Photos to save: any_trace when any trace of a person shows, person only when a person
    /// is clear. When left out, it shows the current choice
    PhotoChoice {
        /// Photos to save
        #[arg(value_parser = ["any_trace", "person"])]
        choice: Option<String>,
        /// With any_trace, save from this score on. From 0.01 to below the score of a
        /// clear person, with up to three decimals
        #[arg(long, requires = "choice")]
        from: Option<f64>,
    },
    /// Daily limit: slow is careful, normal is medium, fast is aggressive. It holds for all
    /// computers from their next step on. With fast, Instagram is more likely to refuse
    /// requests. When left out, it shows the current one
    Speed(SpeedChange),
    /// Collecting hours between 9 and 22 o'clock, in the time zone of the server. They hold for
    /// all computers. Outside of them nothing is asked of Instagram. The daily limit and the
    /// waiting after a refusal stay as they are. When left out, it shows the current ones
    Hours(HoursChange),
    /// Profiles that this computer collects by itself at intervals. Those of other computers
    /// stay with them and are left out when all profiles are collected. When left out, it
    /// shows the current ones
    Schedule(ScheduleChange),
    /// Check some photos of the server again on this computer, to choose the right score. The
    /// saved photos stay as they are
    #[command(subcommand)]
    PhotoTrial(Trial),
    /// Photos that were lately not saved because nobody showed on them. The closest to a
    /// person comes first, with the place of its small picture. The last 300 seen on this
    /// computer stay for 14 days
    Dropped {
        /// Only this profile
        #[arg(long)]
        profile: Option<String>,
    },
    /// Start the app with the computer and continue with its work
    AutoResume {
        /// On or off. When left out, it shows how it is now
        state: Option<Switch>,
    },
    /// Notify when a long collection has ended
    Notify {
        /// On or off. When left out, it shows how it is now
        state: Option<Switch>,
    },
    /// Start minimized, without opening the window
    StartMinimized {
        /// On or off. When left out, it shows how it is now
        state: Option<Switch>,
    },
    /// Minutes until an unused window is minimized
    AutoMinimize {
        /// Minutes, or off to never minimize it. When left out, it shows the current time
        #[arg(value_parser = ["off", "1", "3", "5"])]
        minutes: Option<String>,
    },
    /// Show or hide the ticker below the menu
    Ticker {
        /// On or off. When left out, it shows how it is now
        state: Option<Switch>,
    },
    /// Keep detailed logs from the next collection on, to find the cause of a problem
    DetailedTracing {
        /// On or off. When left out, it shows how it is now
        state: Option<Switch>,
    },
    /// Send the logs of this computer to the server. With nothing after it, it shows how it
    /// is now
    LogSending {
        /// On or off. When off, the logs stay only on this computer
        state: Option<Switch>,
        /// Send only this level and above
        #[arg(long, value_parser = ["debug", "info", "warn", "error"])]
        level: Option<String>,
        /// How much to keep while the server cannot be reached, in MB. Beyond that the
        /// oldest are dropped
        #[arg(long, value_parser = ["10", "20", "50", "100"])]
        keep_mb: Option<String>,
    },
    /// How busy this computer is now: CPU, GPU, memory, disk, network. What cannot be
    /// measured is left out
    Machine,
    /// What each connected computer collects now, and how many of its posts are done. It asks
    /// the server directly. It can also tell another computer to pause, continue or update
    Computers {
        #[command(subcommand)]
        order: Option<Order>,
    },
    /// Where the picture of each profile is from: the server, which gives every computer the
    /// same, or this computer. It fetches new ones from the server first
    Faces,
    /// How the server, the database, the NAS, the backup and the captions are, and problems
    /// to know about
    Health,
    /// Check the app, the engine, the server, the caption computers, what is waited for, the
    /// versions and recent errors at once, and write the state and the logs into one file.
    /// The file stays on this computer, and it also works while the app is closed
    Report {
        /// Let the app make it and open the folder of the file, like the button in the
        /// app
        #[arg(long)]
        show: bool,
    },
    /// New versions of the app
    #[command(subcommand)]
    Update(Update),
    /// Colors of the screen
    Theme {
        /// Like the computer, light or dark. When left out, it shows the current choice
        #[arg(value_parser = ["system", "light", "dark"])]
        theme: Option<String>,
    },
    /// Language of the app and of its commands
    Language {
        /// English or Korean. When left out, it shows the current choice
        #[arg(value_parser = ["en", "ko"])]
        language: Option<String>,
    },
    /// Open the gallery of the server from the app
    Gallery,
    /// Open the screens of the server from the app. Only a server with a verified key opens
    /// in a window of the app. An earlier server that knows no encryption opens in the
    /// browser
    ServerScreen {
        /// Progress, gallery, photo cleanup, profiles, computers, settings
        #[arg(default_value = "progress", value_parser = ["progress", "gallery", "cleanup", "profiles", "computers", "settings"])]
        screen: String,
    },
    /// Close the notice in the app
    Dismiss,
    /// Close the notice about files of the app that could not be read. status tells what they
    /// were
    FilesSeen,
    /// Folder where the app keeps its sign-in, settings and logs. It also works while the app
    /// is closed
    Folder,
    /// Logs of the app. They can also be read while the app is closed. --follow ends with the
    /// app
    Logs(Logs),
}
#[derive(clap::ValueEnum, Clone, Copy, PartialEq)]
pub(super) enum Window {
    /// Show the current state
    Show,
    /// Open the window
    Open,
    /// Minimize it
    Minimize,
}
#[derive(clap::ValueEnum, Clone, Copy, PartialEq)]
pub(super) enum Switch {
    On,
    Off,
}
#[derive(clap::Subcommand)]
pub(super) enum Trial {
    /// Begin the check
    Start {
        /// How many photos to check
        #[arg(long, default_value_t = 500, value_parser = clap::value_parser!(u16).range(1..=3000))]
        count: u16,
        #[command(flatten)]
        wait: Wait,
    },
    /// The checked photos, and how many the current score or another one would save
    Show {
        /// If it saved from this score on
        #[arg(long)]
        from: Option<f64>,
    },
    /// Stop the check. What was seen so far stays
    Stop,
}
#[derive(clap::Subcommand)]
pub(super) enum Update {
    /// Versions of the client, the server and the database, what is new, and whether there is
    /// a newer one
    Show,
    /// Look for a new version now. `show` tells the result
    Look,
    /// Change to it now without waiting. The work stops and continues afterwards
    Install,
}
pub(super) const SCREENS: [&str; 6] = [
    "collect", "captions", "profiles", "health", "history", "settings",
];
impl AppArguments {
    pub(super) fn folder(&self) -> Option<PathBuf> {
        self.data.clone().or_else(usual)
    }
    /// Where the app writes what it did, once it has run.
    pub(crate) fn logs(&self) -> Option<PathBuf> {
        let operations = self.folder()?.join("Operations");
        operations.is_dir().then(|| operations.join("logs"))
    }
}
