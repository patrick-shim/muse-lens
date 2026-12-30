//! The language of what this server says, which the owner chooses with a setting for all
//! computers. Each of its processes looks for itself, as only one of them takes the change.
use muselens_core::{
    computers::app_settings::{AppSettingsStore, language},
    contracts::app_settings::SettingsOfComputers,
};
use muselens_language::{DEFAULT, asked, speak};
use std::{sync::Arc, time::Duration};

/// How often it is looked whether another process took a change.
const EVERY: Duration = Duration::from_secs(30);

/// Speaks what is chosen from now on. Without a choice it is what the environment asks for.
pub(crate) fn speak_as(settings: &SettingsOfComputers) {
    speak(language(&settings.all).or_else(asked).unwrap_or(DEFAULT));
}

/// Follows the setting for as long as the process runs. While the database is away, the language
/// stays.
pub(crate) async fn follow(settings: Arc<dyn AppSettingsStore>) {
    loop {
        if let Ok(now) = settings.overview().await {
            speak_as(&now);
        }
        tokio::time::sleep(EVERY).await;
    }
}
