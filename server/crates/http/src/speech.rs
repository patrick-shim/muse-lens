//! The language of what this server says, which the owner chooses with a setting for all
//! computers. Each of its processes looks for itself, as only one of them takes the change.
use muselens_core::{
    computers::app_settings::{AppSettingsStore, LANGUAGE, language},
    contracts::app_settings::SettingsOfComputers,
};
use muselens_language::{BEFORE, DEFAULT, asked, speak, tell};
use serde_json::json;
use std::{sync::Arc, time::Duration};

/// How often it is looked whether another process took a change.
const EVERY: Duration = Duration::from_secs(30);

/// Speaks what is chosen from now on, and so do the commands in this container. Without a choice it is what the environment asks for.
pub(crate) fn speak_as(settings: &SettingsOfComputers) {
    let chosen = language(&settings.all).or_else(asked).unwrap_or(DEFAULT);
    speak(chosen);
    tell(chosen);
}

/// Speaks before the first answer, and follows the setting for as long as the process runs. While
/// the database is away, the language stays.
pub(crate) async fn begin(settings: Arc<dyn AppSettingsStore>) {
    let mut settled = look(&settings, false).await;
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(EVERY).await;
            settled = look(&settings, settled).await;
        }
    });
}

/// A new installation begins with its language. A library without one was there before that, so
/// its server and its apps keep the language they had.
async fn look(settings: &Arc<dyn AppSettingsStore>, settled: bool) -> bool {
    let settled = settled
        || settings
            .settle(LANGUAGE, &json!(BEFORE.name()), "server")
            .await
            .is_ok();
    if let Ok(now) = settings.overview().await {
        speak_as(&now);
    }
    settled
}
