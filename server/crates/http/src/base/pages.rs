//! The pages that the server writes itself, in the look of the screens under `/app`.
use super::routers::Routes;
use axum::{
    http::header,
    response::{Html, IntoResponse},
};
use minijinja::Environment;
use muselens_core::{Error, Result};
use serde_json::{Value, json};
use std::sync::LazyLock;

/// The screens. Each opens at home and outside: the page holds nothing, and what it shows comes
/// from `/web/v1`, where each address answers only what it opens.
pub(crate) const SCREENS: [&str; 9] = [
    "/app",
    "/app/cleanup",
    "/app/collections",
    "/app/computers",
    "/app/gallery",
    "/app/profiles",
    "/app/progress",
    "/app/server",
    "/app/settings",
];

static TEMPLATES: LazyLock<std::result::Result<Environment<'static>, minijinja::Error>> =
    LazyLock::new(|| {
        let mut all = Environment::new();
        all.add_global("product", muselens_core::PRODUCT_NAME);
        for (name, source) in [
            ("base.html", include_str!("../../templates/base.html")),
            (
                "database.html",
                include_str!("../../templates/database.html"),
            ),
            ("login.html", include_str!("../../templates/login.html")),
            ("notice.html", include_str!("../../templates/notice.html")),
        ] {
            all.add_template(name, source)?;
        }
        Ok(all)
    });

pub(crate) fn page(name: &str, context: &Value) -> Result<Html<String>> {
    let failed = |_| Error::internal("The administration page could not be rendered.");
    let templates = TEMPLATES
        .as_ref()
        .map_err(|_| Error::internal("An administration template is invalid."))?;
    let template = templates.get_template(name).map_err(failed)?;
    let text = template.render(template_value(context)).map_err(failed)?;
    Ok(Html(text))
}

/// Something to know, and the one place to go from there.
pub(crate) struct Notice<'a> {
    pub title: &'a str,
    pub message: &'a str,
    pub more: &'a str,
    pub button: &'a str,
    pub leads: &'a str,
}
impl Notice<'_> {
    pub(crate) fn page(&self) -> Result<Html<String>> {
        page(
            "notice.html",
            &json!({"title":self.title,"message":self.message,"more":self.more,"button":self.button,"leads":self.leads}),
        )
    }
}

/// Convert JSON facts explicitly: arbitrary-precision Serde numbers have an internal
/// object representation which must never become an HTML field or form value.
fn template_value(value: &Value) -> minijinja::Value {
    match value {
        Value::Null => minijinja::Value::from(()),
        Value::Bool(value) => minijinja::Value::from(*value),
        Value::String(value) => minijinja::Value::from(value.clone()),
        Value::Array(values) => values.iter().map(template_value).collect(),
        Value::Object(values) => values
            .iter()
            .map(|(key, value)| (key.clone(), template_value(value)))
            .collect(),
        Value::Number(number) => {
            let raw = number.to_string();
            if raw.contains(['.', 'e', 'E']) {
                return number
                    .as_f64()
                    .map(minijinja::Value::from)
                    .unwrap_or_else(|| minijinja::Value::from(raw));
            }
            if let Some(value) = number.as_i128() {
                minijinja::Value::from(value)
            } else if let Some(value) = number.as_u128() {
                minijinja::Value::from(value)
            } else {
                minijinja::Value::from(raw)
            }
        }
    }
}

/// What these pages load. It holds nothing of the owner's, so no session is needed.
pub(crate) fn files<S: Clone + Send + Sync + 'static>() -> Routes<S> {
    Routes::new()
        .get("/static/icon.svg", || async {
            let icon = include_bytes!("../../../../web/src/base/icon.svg");
            ([(header::CONTENT_TYPE, "image/svg+xml")], icon).into_response()
        })
        .get("/static/style.css", || async {
            let style = include_str!("../../../../web/dist/pages.css");
            ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], style).into_response()
        })
}
