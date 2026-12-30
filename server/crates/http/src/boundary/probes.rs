//! The two addresses that say whether the service runs and whether it can work.
use super::*;
use muselens_core::base::features::{self, Feature};

#[derive(Clone)]
pub(crate) struct Health {
    readiness: Arc<dyn Readiness>,
}
pub fn health_routes(readiness: Arc<dyn Readiness>) -> Router {
    probes().with_state(Health { readiness })
}
pub(crate) fn probes() -> Routes<Health> {
    Routes::new().get("/healthz", health).get("/readyz", ready)
}
async fn health() -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "version": muselens_core::SERVER_VERSION,
        "build": muselens_core::SERVER_BUILD,
        "commit": muselens_core::PRODUCT_COMMIT,
        "made": *muselens_core::SERVER_MADE,
        // The services start only with this very schema, so it is the one that is there.
        "database": muselens_core::DATABASE_VERSION,
        contract::FIELD: Contract::SERVER,
        features::FIELD: Feature::ALL,
    }))
}
pub(super) async fn ready(State(s): State<Health>) -> HttpResult<Response> {
    s.readiness.ready().await?;
    Ok(Json(json!({"status":"ready"})).into_response())
}
