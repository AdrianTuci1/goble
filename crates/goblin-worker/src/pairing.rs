use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct PairRequest {
    pub pairing_code_hash: Option<String>,
    /// The desktop's telemetry link id. Optional: a desktop that has not
    /// started telemetry pairs exactly as before.
    #[serde(default)]
    pub link_id: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct PairResponse {
    pub worker_id: String,
    pub paired: bool,
    /// Session token the client presents on `/ws` (`Authorization: Bearer …` or
    /// `?token=…`) once `/pair` has issued one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth_token: Option<String>,
}

fn request_origin(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(axum::http::header::ORIGIN)
        .and_then(|value| value.to_str().ok())
}

pub async fn pair_handler(
    Extension(state): Extension<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<PairRequest>,
) -> impl IntoResponse {
    if !AppState::origin_allowed(request_origin(&headers)) {
        return (
            StatusCode::FORBIDDEN,
            Json(PairResponse {
                worker_id: state.worker_id.to_string(),
                paired: false,
                auth_token: None,
            }),
        );
    }
    let auth_token = Some(state.issue_auth_token());
    if state.is_mtls_active() {
        // The client certificate authenticates the desktop, so it may set or
        // replace the link.
        if let Some(link_id) = &req.link_id {
            state.adopt_link_id(link_id);
        }
        return (
            StatusCode::OK,
            Json(PairResponse {
                worker_id: state.worker_id.to_string(),
                paired: true,
                auth_token,
            }),
        );
    }
    // No certificate yet: this is the provisioning call that teaches the
    // worker its pairing code. A link set here is only the first one, so a
    // later request cannot move an existing link to another desktop.
    if state.link_id().is_none() {
        if let Some(link_id) = &req.link_id {
            state.adopt_link_id(link_id);
        }
    }
    if let Some(hash) = req.pairing_code_hash {
        state.set_pairing_hash(hash);
    }
    let response = PairResponse {
        worker_id: state.worker_id.to_string(),
        paired: true,
        auth_token,
    };
    (StatusCode::OK, Json(response))
}

pub async fn status_handler(Extension(state): Extension<Arc<AppState>>) -> impl IntoResponse {
    let response = PairResponse {
        worker_id: state.worker_id.to_string(),
        paired: state.is_mtls_active() || state.pairing_hash.lock().is_some(),
        auth_token: None,
    };
    (StatusCode::OK, Json(response))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    fn app() -> axum::Router {
        axum::Router::new()
            .route("/pair", axum::routing::post(pair_handler))
            .route("/status", axum::routing::get(status_handler))
            .layer(axum::Extension(AppState::new(
                goble_core::worker::WorkerId::generate(),
            )))
    }

    #[tokio::test]
    async fn test_pair_and_status() {
        let app = app();
        let req = Request::builder()
            .uri("/pair")
            .method("POST")
            .header("content-type", "application/json")
            .body(Body::from(r#"{"pairing_code_hash":"hash123"}"#))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        let req = Request::builder()
            .uri("/status")
            .body(Body::empty())
            .unwrap();
        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }
}
