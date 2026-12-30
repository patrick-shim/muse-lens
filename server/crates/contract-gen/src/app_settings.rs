//! The list of `muselens_core::computers::app_settings` for the app and its commands.
use crate::typescript::HEADER;
use muselens_core::computers::app_settings::{APP_SETTINGS, Kind};
use serde_json::{Map, Value, json};

pub fn file() -> String {
    let mut list = Map::new();
    for setting in APP_SETTINGS {
        let (values, kind) = match setting.kind {
            Kind::Switch => (Some(json!([true, false])), None),
            Kind::Words(words) => (Some(json!(words)), None),
            Kind::Minutes(numbers) | Kind::Megabytes(numbers) | Kind::Hours(numbers) => {
                (Some(json!(numbers)), None)
            }
            Kind::OwnAddress => (None, Some("own_address")),
            Kind::Model => (None, Some("model")),
            // Its type is among those of the wire.
            Kind::CaptionComputers => (None, None),
        };
        let mut entry = json!({
            "default": setting.default(),
            "words": setting.words(), "applies": setting.applies.name(),
        });
        if let Some(values) = values {
            entry["values"] = values;
        }
        if let Some(kind) = kind {
            entry["kind"] = kind.into();
        }
        list.insert(setting.name.into(), entry);
    }
    let list = format!("{:#}", Value::Object(list));
    format!(
        "{HEADER}
/** The settings of an app that the server keeps, and when a change begins to count. */
export const APP_SETTINGS = {list} as const;
export type AppSettingName = keyof typeof APP_SETTINGS;
"
    )
}
