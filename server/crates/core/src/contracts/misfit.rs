//! Which part of a message does not fit its contract, for the log. The names of its fields are of
//! the contract. A value, or a name that the contract does not have, is never told.
use jsonschema::{ValidationError, Validator, error::ValidationErrorKind};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Misfit {
    /// `JobWorklistResponse.posts.0.discovery_position:maximum`
    pub place: String,
    /// The server said it to an app. Otherwise an app asked for it.
    pub of_answer: bool,
}
impl Misfit {
    /// Fields that each are as they should be, and contradict one another.
    pub(super) fn together(name: &str) -> String {
        format!("{name}:together")
    }
    /// The first thing that is wrong with the shape.
    pub(super) fn of_shape(
        name: &str,
        rule: &Value,
        validator: &Validator,
        value: &Value,
    ) -> String {
        let Some(error) = validator.iter_errors(value).next() else {
            return format!("{name}:unread");
        };
        let mut place = name.to_owned();
        let kind = deepest(&error, &mut place, rule);
        // What is refused keeps its room in a line of the log.
        place.chars().take(120 - kind.len() - 1).collect::<String>() + ":" + &kind
    }
}

/// A field that may be nothing, or one of several: what is wrong with the one that came nearest.
fn deepest(error: &ValidationError<'_>, place: &mut String, rule: &Value) -> String {
    let depth = |error: &ValidationError<'_>| error.instance_path.as_str().matches('/').count();
    if let ValidationErrorKind::AnyOf { context } | ValidationErrorKind::OneOfNotValid { context } =
        &error.kind
        && let Some(nearest) = context
            .iter()
            .filter_map(|branch| branch.first())
            .filter(|inner| depth(inner) > depth(error))
            .max_by_key(|inner| depth(inner))
    {
        return deepest(nearest, place, rule);
    }
    for step in error.instance_path.as_str().split('/').skip(1) {
        match step.parse::<usize>() {
            Ok(index) => *place += &format!(".{index}"),
            Err(_) => add(place, step, rule),
        }
    }
    if let ValidationErrorKind::Required { property } = &error.kind {
        add(place, property.as_str().unwrap_or_default(), rule);
    }
    let kind = error.schema_path.as_str().rsplit('/').next();
    kind.filter(|kind| !kind.is_empty())
        .unwrap_or("shape")
        .to_owned()
}
fn add(place: &mut String, name: &str, rule: &Value) {
    *place += ".";
    *place += if is_field(rule, name) { name } else { "other" };
}
/// The keys of evidence are data, such as the code of a post.
fn is_field(rule: &Value, name: &str) -> bool {
    match rule {
        Value::Object(object) => {
            object
                .get("properties")
                .and_then(Value::as_object)
                .is_some_and(|fields| fields.contains_key(name))
                || object.values().any(|rule| is_field(rule, name))
        }
        Value::Array(rules) => rules.iter().any(|rule| is_field(rule, name)),
        _ => false,
    }
}
