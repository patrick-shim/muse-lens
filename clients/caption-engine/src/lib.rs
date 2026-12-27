//! Caption rules shared by the apps and the server: which computer writes, what is
//! sent to it and which answer counts. Queues, files and consent stay with the caller.
mod failure;
pub mod ladder;
pub mod routing;
mod settings;
mod text;

pub use failure::{Failure, Result};
pub use settings::{ARCHIVE_LOCAL, LORA_PROMPT, Provider, Recipe, Settings, Watch, image_mime};
pub use text::training_text;
