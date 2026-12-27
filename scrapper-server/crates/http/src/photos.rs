//! Signed-in archive pages, no direct file or arbitrary URL handler.
use super::{WebState, admin, render};
use crate::HttpResult;
use axum::{
    extract::{Request, State},
    http::StatusCode,
    response::Response,
};
use scrapper_core::Error;
use serde_json::json;

fn cursor(raw: Option<&str>) -> scrapper_core::Result<Option<i64>> {
    let Some(raw) = raw else { return Ok(None) };
    let bad = || Error::invalid("Invalid photo page. Open Photos to start again.");
    let value = raw.strip_prefix("before=").ok_or_else(bad)?;
    let n = value.parse::<i64>().map_err(|_| bad())?;
    if n <= 0 || value != n.to_string() {
        return Err(bad());
    }
    Ok(Some(n))
}

pub(super) async fn page(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let a = admin(&s, request.headers()).await?;
    let data = s.photos.photo_page(cursor(request.uri().query())?).await?;
    render(
        &s,
        "photos.html",
        json!({"title":"Photos","page":data}),
        Some(&a),
        StatusCode::OK,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_cursor() {
        assert_eq!(cursor(None).unwrap(), None);
        assert_eq!(cursor(Some("before=17")).unwrap(), Some(17));
        for s in [
            "before=0",
            "before=-1",
            "before=01",
            "before=5&before=9",
            "before=9223372036854775808",
            "after=3",
        ] {
            assert!(cursor(Some(s)).is_err());
        }
    }
    #[test]
    fn catalog_escapes_metadata() {
        let env = super::super::templates().unwrap();
        let page = env.get_template("photos.html").unwrap();
        let html=page.render(super::super::template_value(&json!({"compact":true,"title":"Photos","username":"admin","page":{"photos":[{"filename":"사진<test>.jpg","caption":"<script>alert(1)</script>","sources":[],"locations":[]}],"before":14}}))).unwrap();
        assert!(
            html.contains("사진&lt;test&gt;.jpg")
                && html.contains("href=\"/photos?before=14\"")
                && !html.contains("<script>alert")
        );
        let empty = page
            .render(json!({"title":"Photos","page":{"photos":[]}}))
            .unwrap();
        assert!(empty.contains("No archived photos") && !empty.contains("before="));
    }
}
