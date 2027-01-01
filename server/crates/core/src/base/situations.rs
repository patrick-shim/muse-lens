//! What an owner is told when work waits, stops or is refused: what happened, what the
//! program does about it and what the owner can do. This is the only place for these
//! words. `muselens-contract-gen` writes them for the screens; the command line reads them
//! here. A name is stable, so logs and answers carry the name and never the words. The Korean
//! of each phrase is in `crates/language/ko/core.json`.
use crate::base::reasons::{PaceReason, WaitReason};
use muselens_language::phrase;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// All is well, or it goes on by itself soon.
    Ok,
    /// It goes on by itself, but takes longer than it should.
    Warn,
    /// Nothing goes on until the owner does something.
    Bad,
}
impl Tone {
    pub fn name(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warn => "warn",
            Self::Bad => "bad",
        }
    }
}

/// Stands in `doing` and in labels for "at 07:20", or "when it is time" when no time is known.
pub const WHEN: &str = "{when}";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Words {
    pub tone: Tone,
    pub title: &'static str,
    pub doing: &'static str,
    /// Left out when there is nothing for the owner to do.
    pub you_can: Option<&'static str>,
    /// The same for Windows, where the owner does something else there.
    pub on_windows: Option<&'static str>,
}
impl Words {
    /// What the owner of this computer can do.
    pub fn here(self) -> Option<&'static str> {
        self.on_windows.filter(|_| cfg!(windows)).or(self.you_can)
    }
}

macro_rules! said {
    ($(#[$about:meta])* $group:ident {
        $($variant:ident $name:literal $tone:ident $title:literal $doing:literal $(youcan $can:literal)? $(windows $windows:literal)?;)+
    }) => {
        $(#[$about])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum $group { $($variant),+ }
        impl $group {
            pub const ALL: &[Self] = &[$(Self::$variant),+];
            pub fn name(self) -> &'static str {
                match self { $(Self::$variant => $name),+ }
            }
            pub fn named(name: &str) -> Option<Self> {
                match name { $($name => Some(Self::$variant),)+ _ => None }
            }
            pub fn words(self) -> Words {
                match self {
                    $(Self::$variant => Words {
                        tone: Tone::$tone,
                        title: muselens_language::phrase($title),
                        doing: muselens_language::phrase($doing),
                        you_can: None$(.or(Some(muselens_language::phrase($can))))?,
                        on_windows: None$(.or(Some(muselens_language::phrase($windows))))?,
                    }),+
                }
            }
        }
    };
}

said! {
    /// Why work waits or stands still.
    Situation {
        TooManyRequests "too_many_requests" Warn
            "Instagram is refusing requests for now"
            "Resting to protect the account. It continues by itself {when}.";
        TooManyRequestsOpen "too_many_requests_open" Warn
            "Instagram is refusing requests for now"
            "The server does not know yet when it continues."
            youcan "Please look at the app on the computer that was collecting.";
        RefusedElsewhere "refused_elsewhere" Warn
            "Another computer was refused, so this one rests too"
            "Instagram refused requests of another computer. All computers rest now to protect the account. It continues by itself {when}."
            youcan "Nothing is wrong with this computer. The limits count for all computers together, so another profile does not change it.";
        Pace "pace" Warn
            "Going slowly to protect the account"
            "It continues by itself {when}.";
        PaceDay "pace_day" Ok
            "The day's posts are done, so the app is resting"
            "Instagram did not refuse anything. There is a limit for each day to protect the account. Collecting continues by itself {when}."
            youcan "The daily limit counts for the Instagram account, so another profile does not change it. You can see it under the daily limit in the settings.";
        PaceDayLowered "pace_day_lowered" Ok
            "The day's posts are done, so the app is resting"
            "Nothing is refused right now. Instagram refused requests before, so the daily limit was lowered to protect the account. Collecting continues by itself {when}."
            youcan "The daily limit counts for the Instagram account, so another profile does not change it. It doubles after every 7 days of collecting without trouble, and is back to normal after about 14 days at most.";
        Hours "hours" Ok
            "It is resting time now"
            "Photos are collected only during the collecting hours. It continues by itself {when}."
            youcan "You can change the hours in the settings, between 09:00 and 22:00.";
        Rest "rest" Ok
            "Taking a rest"
            "After 50 posts it rests for one to two hours, and after longer work for ten minutes. It continues by itself {when}.";
        Network "network" Warn
            "The internet connection was lost"
            "It continues where it stopped once it is connected again."
            youcan "Please check the Wi-Fi or the network cable.";
        ServerAway "server_away" Warn
            "The server cannot be reached"
            "The app keeps trying to connect. Everything collected is safe."
            youcan "If this continues, check that the server is on and that you are connected to your home network or VPN.";
        DatabaseAway "database_away" Bad
            "The server cannot reach the database"
            "Saving stopped so that no photo is lost, and the server keeps trying to connect. Everything collected is safe."
            youcan "Check that the computer with the database is on and has free disk space. If that does not help, check that PostgreSQL is running.";
        ServerStarting "server_starting" Warn
            "The server is starting"
            "It continues by itself in a moment."
            youcan "If nothing changes after a few minutes, look at the logs of the server.";
        NetworkAway "network_away" Warn
            "The internet connection was lost"
            "It continues by itself once it is connected again. Everything collected is safe."
            youcan "If this continues, check the internet connection of this computer.";
        EngineAgain "engine_again" Warn
            "The program that collects photos ended unexpectedly"
            "It starts again by itself and continues where it stopped. Everything collected is safe."
            youcan "If it keeps ending, the app stops and tells you.";
        EngineSilent "engine_silent" Warn
            "The app could not ask how the server is"
            "This is a problem of the app on this computer. It does not mean that the server stopped. The app asks again in a moment."
            youcan "If you keep seeing this, restart the app.";
        PageAgain "page_again" Warn
            "The Instagram page stopped responding"
            "The app opens the page again by itself and continues where it stopped. Everything collected is safe."
            youcan "If it keeps stopping, the app rests and tells you.";
        Again "again" Warn
            "The work stopped halfway, so the app is resting for a moment" "It tries again by itself soon, from where it stopped. Everything collected is safe."
            youcan "If it keeps stopping, the app tells you why.";
        StorageAway "storage_away" Bad
            "The NAS cannot be reached"
            "Saving stopped so that no photo is lost, and waits for the NAS."
            youcan "Please check that the NAS is on.";
        StorageLost "storage_lost" Bad
            "The NAS cannot be reached"
            "Everything collected is safe, and the work stands still."
            youcan "Check that the NAS is on, then press Continue.";
        SignIn "sign_in" Bad
            "Please sign in to Instagram"
            "It continues where it stopped once you have signed in."
            youcan "Sign in on the Instagram page in the app.";
        OtherLogin "other_login" Bad
            "Another account is signed in to Instagram"
            "Collecting stands still until you decide which account to use."
            youcan "Press Continue to collect with this account. Otherwise sign in with the earlier account first.";
        CheckScreen "check_screen" Bad
            "Instagram asks you to confirm something"
            "Collecting stands still until that is done."
            youcan "Please confirm it yourself on the Instagram page in the app.";
        PageLanguage "page_language" Bad
            "Instagram is in a language that the app cannot read"
            "In it, photos of a post could be missed. So the app stopped, and everything collected is safe."
            youcan "Set the language of the Instagram page to English or Korean, then press Continue.";
        Restricted "restricted" Bad
            "Instagram restricted the use of the account"
            "Collecting stopped and does not start again by itself."
            youcan "Read what Instagram says, then press Continue.";
        GaveUp "gave_up" Bad
            "Instagram keeps refusing requests"
            "The app tried three more times and does not start by itself any more."
            youcan "Leave it for about a day, then start it yourself. It continues where it stopped.";
        RateLimitStopped "rate_limit_stopped" Bad
            "Instagram is refusing requests for now"
            "Collecting stopped to protect the account and does not start again by itself."
            youcan "Leave it for a few hours, then press Continue.";
        Paused "paused" Ok
            "Collecting is paused"
            "Everything collected is safe."
            youcan "Press Continue to go on.";
        Stopped "stopped" Ok
            "Stopped"
            "It does not start again by itself."
            youcan "Press Get new photos to start again.";
        Cancelled "cancelled" Ok
            "This work was canceled"
            "It does not start again. The saved photos stay as they are.";
        OtherComputer "other_computer" Ok
            "Another computer is doing this"
            "No profile is collected twice.";
        OwnRunEnding "own_run_ending" Ok
            "Getting ready to take over the collection"
            "Once the server has closed the last connection, it continues by itself where it stopped, within 2 minutes.";
        ComputerNotAnswering "computer_not_answering" Warn
            "The computer that was collecting does not answer"
            "Everything collected is safe."
            youcan "Check that the computer is on and that the app is open there.";
        WaitingForComputer "waiting_for_computer" Ok
            "Waiting for a computer to collect"
            "It takes its turn when an app is collecting or starts to.";
        ProfileOff "profile_off" Ok
            "This profile is turned off"
            "What was collected so far stays as it is."
            youcan "Turn the profile on again to continue.";
        Saving "saving" Ok
            "Photos are still being saved"
            "The collected photos are being put on the NAS.";
        Scheduled "scheduled" Ok
            "Waiting for the set time"
            "It can start {when}.";
        NoCaptionComputer "no_caption_computer" Warn
            "No computer writes captions"
            "Only the captions wait, and photos are still collected. Captions continue once a computer is back."
            youcan "Please turn on a caption computer.";
        CaptionsNoServer "captions_no_server" Warn
            "The caption program cannot reach the server"
            "Only the captions wait, and photos are still collected. The remaining captions continue by themselves once the server is reached again."
            youcan "If this continues while the server is on, open System Settings on the Mac, then Privacy & Security, Local Network, and turn on MuseLens and muselens-captions."
            windows "If this continues while the server is on, check that this PC is on the same network as the server and that no security program blocks MuseLens or muselens-captions.";
        CaptionsNotStarted "captions_not_started" Warn
            "The caption program does not start"
            "Only the captions wait, and photos are still collected. The app keeps trying to start it."
            youcan "If this continues, open System Settings on the Mac, then General, Login Items & Extensions, and turn on MuseLens and muselens-captions."
            windows "If this continues, open the Task Scheduler and turn on the task of MuseLens.";
        CaptionsNoOllama "captions_no_ollama" Warn
            "Ollama, which writes the captions, was not found"
            "Only the captions wait, and photos are still collected."
            youcan "Install Ollama from ollama.com and start it. If you have it already, check that it is running.";
        CaptionsNoModel "captions_no_model" Warn
            "Ollama has no model that can see photos"
            "Only the captions wait, and photos are still collected."
            youcan "Get a model that can see photos (vision) in Ollama, then search again.";
        CaptionsSetupFailed "captions_setup_failed" Warn
            "The caption program could not be started"
            "Nothing was changed. Photos are still collected."
            youcan "Try again in a moment. If it keeps happening, install the app again.";
        DetectorBroken "detector_broken" Bad
            "The people check does not work"
            "The app stopped so that no unchecked photo is sent."
            youcan "Open the app again. If it still stops, a file of the app is damaged, so install the app again.";
        Updating "updating" Ok
            "The server is under maintenance or changing to a new version"
            "It continues by itself where it stopped when that is done.";
        UpdateRequired "update_required" Bad
            "This app is out of date"
            "It does not collect until it is updated."
            youcan "Please update the app.";
        ServerLost "server_lost" Bad
            "The server cannot be reached"
            "Everything collected is safe, and the work stands still."
            youcan "Check that the server is on and that you are connected to your home network or VPN, then try again.";
        ServerUnread "server_unread" Bad
            "The answer of the server could not be read"
            "The server is on, but the app did not understand its answer. You did nothing wrong, the collected photos are safe, and the app checks again by itself."
            youcan "If this continues, update both the app and the server.";
        ServerBusy "server_busy" Bad
            "The server could not finish the work before this"
            "The app waited long for its turn and then stopped. Everything collected is safe."
            youcan "Press Continue in a moment.";
        ServerTooOld "server_too_old" Bad
            "The server is older than this app"
            "Instagram was not opened, and everything collected is safe."
            youcan "Please update the server first.";
        ServerBehind "server_behind" Warn
            "The server is older than this app"
            "Photos are collected as before. Settings that this server does not know stay only on this computer, and some screens may be missing."
            youcan "Please update the server.";
        NotUnderstood "not_understood" Warn
            "The app could not do this" "It may not have been changed."
            youcan "Check what you entered. If it keeps happening, make a diagnostic report on the Status screen.";
        ServerPaused "server_paused" Bad
            "This work was paused on the server"
            "Everything collected is safe."
            youcan "Please start it again on the server's screen.";
        Turn "turn" Ok
            "It waits for its turn"
            "It continues once the server has finished the work before this.";
        StorageOff "storage_off" Bad
            "Saving to the NAS is turned off"
            "There is no place for the photos, so none are collected."
            youcan "Turn saving on in the server settings.";
        UnfinishedBefore "unfinished_before" Bad
            "This profile has unfinished work"
            "No profile is collected twice."
            youcan "Choose this profile again in the list of profiles to continue.";
        TakenOver "taken_over" Bad
            "Another computer took over this work"
            "This computer stopped so that nothing is collected twice."
            youcan "To collect on this computer, wait until that work is done, then press Continue.";
        PostsUnread "posts_unread" Bad
            "Some posts could not be read"
            "All collected photos are safe."
            youcan "Press Continue to look at the remaining posts again.";
        PageChanged "page_changed" Bad
            "The Instagram page seems to have changed"
            "Not a single post could be read, so the app stopped. The app may need a fix. Everything collected is safe."
            youcan "Update the app to the newest version, then press Continue. If that does not help, collecting can continue once the app has been fixed.";
        ProfilePrivate "profile_private" Bad
            "This profile is private, so its posts cannot be seen"
            "Only followers can see them, so the account signed in to the app has to follow it. The collected photos are safe."
            youcan "Collect this profile again once the follow request was accepted.";
        ProfileGone "profile_gone" Bad
            "There is no profile with this name on Instagram"
            "It was renamed or deleted. The collected photos are safe."
            youcan "Look up its current name on Instagram, then rename this profile in the Profiles menu.";
        ProfileReplaced "profile_replaced" Bad
            "None of the posts collected before are on this profile"
            "Somebody else may be using this name now, so the app stopped and collected nothing."
            youcan "Look at the profile on Instagram. If it is the same person, press Continue. If not, stop this work and change the name in the Profiles menu.";
        ListUnread "list_unread" Bad
            "The list of posts could not be read"
            "Instagram is slow or its page has changed. Everything collected is safe."
            youcan "Press Continue to try again.";
        DiskFull "disk_full" Bad
            "This computer has no free space"
            "The app stopped so that no photo is lost. Everything collected is safe, and it continues by itself once there is space."
            youcan "Free up more than 1 GB of disk space. If nothing changes after a few minutes, press Continue.";
        FilesUnreadable "files_unreadable" Bad
            "The app cannot use its files on this computer"
            "It stopped so that nothing gets damaged. The saved photos are safe."
            youcan "Open the app again. If that does not help, connect to the server again in the settings.";
        ConnectionCode "connection_code" Bad
            "The server address could not be read"
            "Nothing is connected yet."
            youcan "Open the server in a browser and copy the address from the address bar, starting with http.";
        ConnectionDeclined "connection_declined" Warn
            "The server declined to connect this computer"
            "It was not connected."
            youcan "If that was a mistake, connect again.";
        ConnectionExpired "connection_expired" Warn
            "Nobody accepted the request within 10 minutes, so it ended"
            "It was not connected."
            youcan "Connect again, then find the same number on the server's screen and accept it.";
        ConnectionsFull "connections_full" Warn
            "Too many computers are waiting to connect"
            "It was not connected."
            youcan "Decline the requests you do not know on the server's Computers screen, then connect again.";
        ConnectionRefused "connection_refused" Bad
            "The server does not accept this computer"
            "The computer was removed on the server, or the code you entered is wrong."
            youcan "Enter the server address to connect again. The saved photos are safe.";
        NotConnected "not_connected" Bad
            "Could not connect to the server"
            "Nothing is connected yet."
            youcan "Check the server address and connect again.";
        EngineEnded "engine_ended" Bad
            "The program that collects photos ended unexpectedly"
            "It could not continue by itself, so it stopped. Everything collected is safe."
            youcan "Open the app again and press Continue to go on where it stopped.";
        PageEnded "page_ended" Bad
            "The Instagram page keeps stopping"
            "It could not continue by itself, so it stopped. Everything collected is safe."
            youcan "Open the app again and press Continue to go on where it stopped.";
        ServerMoved "server_moved" Bad
            "The server does not take requests at this address"
            "The address of the server seems to have changed. Everything collected is safe."
            youcan "Find the address at which the server opens in a browser, then connect to it again in the settings.";
        StorageUnclear "storage_unclear" Bad
            "There is not exactly one place to save photos"
            "No storage is registered, or more than one is turned on, so nothing is collected."
            youcan "Turn on exactly one storage on the server's administration screen, then press Get new photos.";
        NoFolder "no_folder" Bad
            "This profile has no folder"
            "The app does not know where to put the photos, so none are collected."
            youcan "Set a folder in the Profiles menu, then collect again. Other profiles can be collected now.";
        NoProfiles "no_profiles" Bad
            "No profile is turned on"
            "There is no profile to collect, so nothing was started."
            youcan "Add a profile in the Profiles menu, or turn one on again.";
        ServerSettings "server_settings" Bad
            "The collection settings of the server are not ready"
            "They are missing or from an old version, so nothing new is collected. Everything collected is safe."
            youcan "Turn on new collection settings on the server's administration screen. Profiles that stopped halfway can still continue now.";
        SavedFull "saved_full" Bad
            "There is no room for more paused work"
            "Up to 768 paused collections can be kept, so the current one could not be put aside. Everything collected is safe."
            youcan "Press Continue to finish the present work. After that you can choose another profile.";
        ListLimited "list_limited" Bad
            "There are more posts than the list may hold"
            "The app cannot tell whether it read all of them, so it stopped. Everything collected is safe."
            youcan "Raise the limit of posts read at once on the server's administration screen. Other profiles can be collected now.";
        ServerDisagrees "server_disagrees" Bad
            "The records of the server and the app do not match"
            "The server did not let this work continue, so it stopped. Everything collected is safe."
            youcan "Press Continue to try again. If it stops again, collect another profile first and make a diagnostic report on the Status screen.";
        Problem "problem" Bad
            "It stopped for an unknown reason"
            "The app could not find out why. Everything collected is safe."
            youcan "Press Continue to try again. If it stops again, collect another profile first and make a diagnostic report on the Status screen.";
    }
}

/// One line of the history of a collection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line {
    pub tone: Tone,
    /// `{count}` stands for the number that comes with it.
    pub text: &'static str,
}

macro_rules! news {
    ($(#[$about:meta])* $group:ident { $($variant:ident $name:literal $tone:ident $text:literal;)+ }) => {
        $(#[$about])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum $group { $($variant),+ }
        impl $group {
            pub const ALL: &[Self] = &[$(Self::$variant),+];
            pub fn name(self) -> &'static str {
                match self { $(Self::$variant => $name),+ }
            }
            pub fn line(self) -> Line {
                match self { $(Self::$variant => Line { tone: Tone::$tone, text: muselens_language::phrase($text) }),+ }
            }
        }
    };
}

news! {
    /// What the engine did, as far as an owner wants to know it. Everything else that it
    /// tells is only for the log.
    News {
        Connected "connected" Ok "Connected to the server";
        Begun "begun" Ok "Collecting started";
        ListRead "list_read" Ok "Read the list of posts. Posts to check: {count}";
        NothingNew "nothing_new" Ok "There are no new posts";
        ListAgain "list_again" Ok "Opening the list of posts again";
        PostOpened "post_opened" Ok "Opened a post";
        PostKnown "post_known" Ok "Passed over a post that was collected before";
        PostLater "post_later" Warn "Put a post aside for later";
        PostUnread "post_unread" Warn "Could not read a post, so it is looked at again later";
        PostSkipped "post_skipped" Warn "Skipped a post that cannot be opened";
        PostOfOthers "post_of_others" Ok "Passed over a post by somebody else";
        PhotoKnown "photo_known" Ok "Passed over photo {count}, as it is there already";
        PhotoKept "photo_kept" Ok "Photo {count} is on the NAS already";
        PhotoSent "photo_sent" Ok "Sent photo {count} to the NAS";
        PhotoNoPerson "photo_no_person" Ok "Photo {count} shows no person, so it was not saved";
        Video "video" Ok "Item {count} is a video, so it was passed over";
        ProfilePassed "profile_passed" Ok "This profile is off, removed or taken by another computer, so the next one follows";
        PrivatePassed "private_passed" Warn "This profile is private, so the next one follows";
        GonePassed "gone_passed" Warn "This profile is not on Instagram, so the next one follows";
        WhosePassed "whose_passed" Warn "This profile may belong to somebody else now, so the next one follows until you answer";
        ListPassed "list_passed" Warn "The list of posts could not be read, so the next profile follows";
        RestPassed "rest_passed" Warn "The remaining posts of this profile are left for another time, and the next profile follows";
        WaitTaken "wait_taken" Ok "Another computer took this over or it was canceled, so this computer stops waiting";
        Rests "rests" Ok "Taking a short rest to protect the account";
        NoticeUnclear "notice_unclear" Warn "Instagram asked to try again later without saying why, so the app rests for 10 minutes and looks once more";
        ServerAwaited "server_awaited" Warn "Waiting for the answer of the server";
        Woke "woke" Ok "Going on after waking from sleep";
        ClockOff "clock_off" Warn "The clock of this computer is {count} min off from the server's. Collecting continues by the time of the server";
        WorkUnknown "work_unknown" Warn "Cleared the record of earlier work that the server does not have. The next start checks from the beginning and does not save photos twice";
        WorkDamaged "work_damaged" Warn "Put aside a damaged record of earlier work that could not be read. The next start checks from the beginning and does not save photos twice";
        ServerRenewed "server_renewed" Ok "Waiting while the server changes to a new version";
        ReviewAsked "review_asked" Warn "Instagram asked you to confirm something";
        AllSaved "all_saved" Ok "Confirmed that all collected photos are saved";
    }
}

said! {
    /// Why the app does not start at all. It then has changed nothing.
    Start {
        FolderTooLong "folder_too_long" Bad
            "The path of the app's data folder is too long"
            "On Windows, sign-ins cannot be saved with a path this long, so the app did not start."
            youcan "Put the app's data at a shorter path and start the app again.";
        FolderElsewhere "folder_elsewhere" Bad
            "The app's data folder is on a network"
            "The app's data is only safe on a disk of this computer, so the app did not start."
            youcan "Put the app's data on a disk of this computer and start the app again.";
        FolderClosed "folder_closed" Bad
            "The app's data folder cannot be written"
            "Sign-ins and unfinished work could not be saved, so the app did not start."
            youcan "Give the app permission to read and write its data folder, then start it again.";
    }
}

/// How a waiting job is shown: a label that fits in a list, and its situation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Waiting {
    pub label: &'static str,
    pub situation: Situation,
}

/// The words for a waiting job. `timed` says whether the time it goes on is known.
pub fn waiting(reason: WaitReason, timed: bool) -> Waiting {
    let (label, situation) = match (reason, timed) {
        (WaitReason::ArchiveUnavailable, _) => ("Waiting for the NAS", Situation::StorageAway),
        (WaitReason::ProfileOff, _) => ("Profile off", Situation::ProfileOff),
        (WaitReason::RateLimited, true) => (
            "Requests refused, resumes {when}",
            Situation::TooManyRequests,
        ),
        (WaitReason::RateLimited, false) => ("Requests refused", Situation::TooManyRequestsOpen),
        (WaitReason::SignedOut, _) => ("Sign-in needed", Situation::SignIn),
        (WaitReason::Restricted, _) => ("Account restricted", Situation::Restricted),
        (WaitReason::Paused, _) => ("Paused", Situation::Paused),
        (WaitReason::Saving, _) => ("Finishing the saving", Situation::Saving),
        (WaitReason::ComputerNotAnswering, _) => {
            ("Computer not answering", Situation::ComputerNotAnswering)
        }
        (WaitReason::Scheduled, true) => ("Starts {when}", Situation::Scheduled),
        (WaitReason::Scheduled, false) => ("Not started yet", Situation::Scheduled),
        (WaitReason::WaitingForComputer, _) => {
            ("Waiting for its turn", Situation::WaitingForComputer)
        }
    };
    Waiting {
        label: phrase(label),
        situation,
    }
}

/// The server hands out no work, as a newer version of it waits.
pub const SERVER_UPDATING: &str = "server_updating";
/// Why an app is given no work yet, by what the server answers and what the engine finds.
pub const CLAIM_WAITS: [(&str, Situation); 11] = [
    ("browser_busy", Situation::OtherComputer),
    ("own_run_ending", Situation::OwnRunEnding),
    ("campaign_waiting", Situation::Turn),
    ("claim_archive_unavailable", Situation::StorageAway),
    ("claim_archive_disabled", Situation::StorageOff),
    ("claim_profile_unavailable", Situation::ProfileOff),
    ("claim_processing", Situation::Saving),
    ("claim_not_due", Situation::Scheduled),
    ("claim_paused", Situation::ServerPaused),
    ("server_unreachable", Situation::ServerAway),
    (SERVER_UPDATING, Situation::Updating),
];
pub fn claim_wait(reason: &str) -> Option<Situation> {
    CLAIM_WAITS
        .into_iter()
        .find_map(|(name, situation)| (name == reason).then_some(situation))
}

/// Why the shared pace makes a computer wait.
pub fn pace_wait(reason: PaceReason) -> Situation {
    match reason {
        PaceReason::Limit => Situation::Pace,
        PaceReason::Rest => Situation::Rest,
        PaceReason::SlowDown => Situation::TooManyRequests,
        PaceReason::Stopped => Situation::GaveUp,
    }
}

mod captions;
mod files;
mod parts;
mod posts;
mod refusals;
mod trials;
pub use captions::*;
pub use files::*;
pub use parts::*;
pub use posts::*;
pub use refusals::*;
pub use trials::*;

#[cfg(test)]
mod tests {
    use super::*;

    fn check(name: &str, words: Words) {
        assert!(
            !words.on_windows.is_some_and(|can| can.contains("Mac")),
            "{name}"
        );
        let can = [words.you_can, words.on_windows].map(|can| can.unwrap_or("-"));
        for text in [words.title, words.doing].into_iter().chain(can) {
            assert!(!text.trim().is_empty(), "{name}");
            // Neither a code nor a placeholder that nobody fills in.
            let rest = text.replace(WHEN, "");
            assert!(!rest.contains(['_', '{', '}']), "{name}: {text}");
        }
        assert!(!words.title.contains(WHEN), "{name}");
        // Nothing goes on by itself, so the owner has to learn what to do.
        assert!(words.tone != Tone::Bad || words.you_can.is_some(), "{name}");
    }

    #[test]
    fn every_name_has_its_own_words_and_leads_back() {
        for each in Situation::ALL {
            check(each.name(), each.words());
            assert_eq!(Situation::named(each.name()), Some(*each));
        }
        for each in Refusal::ALL {
            check(each.name(), each.words());
            assert_eq!(Refusal::named(each.name()), Some(*each));
        }
        assert_eq!(Refusal::named("some_new_code"), None);
        for each in Start::ALL {
            check(each.name(), each.words());
            assert_eq!(Start::named(each.name()), Some(*each));
        }
        for each in Unread::ALL {
            check(each.name(), each.words());
            assert_eq!(Unread::named(each.name()), Some(*each));
        }
        for each in Trial::ALL {
            check(each.name(), each.words());
            assert_eq!(Trial::named(each.name()), Some(*each));
        }
    }

    #[test]
    fn a_line_of_the_history_is_no_code() {
        let lines = News::ALL.iter().map(|each| each.line());
        let lines = lines.chain(Skip::ALL.iter().map(|each| each.line()));
        for line in lines.chain(Shape::ALL.iter().map(|each| each.line())) {
            let text = line.text.replace("{count}", "");
            assert!(
                !text.is_empty() && !text.contains(['_', '{', '}']),
                "{text}"
            );
        }
    }

    #[test]
    fn a_time_is_promised_only_when_it_is_known() {
        let open = waiting(WaitReason::RateLimited, false);
        assert!(!open.label.contains(WHEN));
        assert!(!open.situation.words().doing.contains(WHEN));
        assert!(waiting(WaitReason::RateLimited, true).label.contains(WHEN));
    }
}
