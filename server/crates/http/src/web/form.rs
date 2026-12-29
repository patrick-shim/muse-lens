//! What a form sent, bounded and with known fields only.
use super::*;

pub(super) struct Form(pub(super) BTreeMap<String, String>);
impl Form {
    pub(super) fn required(&self, key: &str, max: usize) -> HttpResult<&str> {
        let v = self.0.get(key).ok_or_else(invalid)?;
        if v.is_empty() || v.len() > max {
            return Err(invalid());
        }
        Ok(v)
    }
    pub(super) fn optional(&self, key: &str, max: usize) -> HttpResult<&str> {
        let v = self.0.get(key).map(String::as_str).unwrap_or("");
        if v.len() > max {
            return Err(invalid());
        }
        Ok(v)
    }
    pub(super) fn number(
        &self,
        key: &str,
        min: i64,
        max: i64,
        default: Option<i64>,
    ) -> HttpResult<i64> {
        let value = match self.0.get(key) {
            Some(v) => v.parse().map_err(|_| invalid())?,
            None => default.ok_or_else(invalid)?,
        };
        if !(min..=max).contains(&value) {
            return Err(invalid());
        }
        Ok(value)
    }
    pub(super) fn boolean(&self, key: &str) -> HttpResult<bool> {
        match self.0.get(key).map(String::as_str) {
            None | Some("false") | Some("0") => Ok(false),
            Some("true") | Some("1") | Some("on") => Ok(true),
            _ => Err(invalid()),
        }
    }
    pub(super) fn json(&self, key: &str, default: Option<&str>) -> HttpResult<Value> {
        let text = match self.0.get(key) {
            Some(v) => v.as_str(),
            None => default.ok_or_else(invalid)?,
        };
        if text.len() > 262_144 {
            return Err(invalid());
        }
        let value = decode_json_value(text.as_bytes()).map_err(|_| invalid())?;
        if !value.is_object() {
            return Err(invalid());
        }
        Ok(value)
    }
}
pub(super) async fn form_body(request: Request, max: usize) -> HttpResult<Bytes> {
    if request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next())
        .is_none_or(|v| v != "application/x-www-form-urlencoded")
    {
        return Err(invalid());
    }
    to_bytes(request.into_body(), max).await.map_err(|_| {
        HttpError::protocol(
            StatusCode::PAYLOAD_TOO_LARGE,
            "request_body_too_large",
            format!("Request body exceeds the configured limit of {max} bytes."),
        )
    })
}
pub(super) async fn form(request: Request, max: usize, allowed: &[&str]) -> HttpResult<Form> {
    let bytes = form_body(request, max).await?;
    let mut map = BTreeMap::new();
    for (k, v) in url::form_urlencoded::parse(&bytes) {
        if !allowed.contains(&k.as_ref()) || map.insert(k.into_owned(), v.into_owned()).is_some() {
            return Err(invalid());
        }
    }
    Ok(Form(map))
}
