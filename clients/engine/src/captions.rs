//! What the program that writes captions uses of the caption engine. The app itself writes
//! no captions, and nothing here knows where a photo is kept.
pub use muselens_caption_engine::{
    ARCHIVE_LOCAL, Failure, Provider, Recipe, Settings, Watch, image_mime, ladder, training_text,
};
