//! What the app tells when a file that it keeps for itself could not be read as it started.
use super::{Tone, Words};

said! {
    /// Which file it was, and whether the one before it (`_before`) or nothing (`_lost`) was
    /// left to start from.
    Unread {
        SettingsBefore "settings_before" Warn
            "The settings file of the app could not be read"
            "The app started with the settings saved just before. Once connected, it takes the settings from the server."
            youcan "Check on the Settings screen whether your last change is still there.";
        SettingsLost "settings_lost" Warn
            "The settings file of the app could not be read"
            "The app started with the default settings. Once connected, it gets the settings from the server again."
            youcan "If they are still different after connecting, choose them again on the Settings screen.";
        WorkBefore "work_before" Warn
            "The file with the unfinished work could not be read"
            "The app started with what was written just before. The collected photos are safe."
            youcan "Check on the Collect screen that no paused collection has started again and that none has stopped.";
        WorkLost "work_lost" Warn
            "The file with the unfinished work could not be read"
            "The app does not know whether it was collecting, so it does not continue by itself. The collected photos are safe."
            youcan "If it was collecting, start it again on the Collect screen. It continues where it stopped.";
        CountsBefore "counts_before" Warn
            "The file with the progress could not be read"
            "The app started with the numbers written just before. Photos and collecting are not affected."
            youcan "The number of photos on the Collect screen may be slightly off. You do not need to do anything.";
        CountsLost "counts_lost" Warn
            "The file with the progress could not be read"
            "The number of photos and the time on the Collect screen start again from zero. Photos and collecting are not affected."
            youcan "You do not need to do anything.";
    }
}
