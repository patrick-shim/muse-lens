//! Why a look at the photos with another setting ended early.
use super::{Tone, Words};

said! {
    /// Why a trial of the line for doubtful photos ended before it had looked at them all.
    Trial {
        AppNotConnected "app_not_connected" Warn
            "The app is not connected to a server yet"
            "The photos to look at could not be loaded from the server."
            youcan "Connect to the server in the settings.";
        AppRefused "app_refused" Bad
            "The server does not accept this app"
            "The photos to look at could not be loaded from the server."
            youcan "Connect to the server again in the settings.";
        ServerTooOld "server_too_old" Warn
            "The server is an earlier version"
            "This version of the server cannot give the photos to look at."
            youcan "Update the server, then try again.";
        ServerAway "server_away" Warn
            "The server cannot be reached"
            "The review stopped. You can still see the photos reviewed so far."
            youcan "Check that the server is on, then review again.";
        StorageAway "storage_away" Warn
            "The server cannot reach the NAS"
            "The review stopped. You can still see the photos reviewed so far."
            youcan "Check that the NAS is on, then review again.";
        DetectorBroken "detector_broken" Bad
            "The people check of this computer does not work"
            "The results cannot be trusted, so the review stopped."
            youcan "Open the app again, then review again.";
        Failed "failed" Bad
            "The review could not be finished"
            "The saved photos and the settings are unchanged."
            youcan "Review again in a moment.";
    }
}
