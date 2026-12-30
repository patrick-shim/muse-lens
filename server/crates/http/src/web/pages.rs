//! Templates and the style.
use super::*;

pub fn templates() -> muselens_core::Result<Environment<'static>> {
    let mut env = Environment::new();
    env.add_global("product", muselens_core::PRODUCT_NAME);
    for (name, source) in [
        ("base.html", include_str!("../../templates/base.html")),
        ("login.html", include_str!("../../templates/login.html")),
    ] {
        env.add_template(name, source)
            .map_err(|_| Error::internal("An administration template is invalid."))?;
    }
    Ok(env)
}
/// Convert JSON facts explicitly: arbitrary-precision Serde numbers have an internal
/// object representation which must never become an HTML field or form value.
pub(super) fn template_value(value: &Value) -> minijinja::Value {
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
pub(super) fn render(
    s: &WebState,
    name: &str,
    context: Value,
    status: StatusCode,
) -> HttpResult<Response> {
    let text = s
        .templates
        .get_template(name)
        .and_then(|t| t.render(template_value(&context)))
        .map_err(|_| Error::internal("The administration page could not be rendered."))?;
    Ok((status, Html(text)).into_response())
}
pub(super) async fn style() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        include_str!("../../static/style.css"),
    )
}
