//! Offline-vendored CodeMirror 6 bundle (`MIT`, zero CDN calls).

use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::IntoResponse;

use crate::auth::check_loopback_host;

pub const CODEMIRROR6_JS: &str = include_str!("../assets/codemirror6.min.js");

pub(crate) async fn codemirror6_asset_handler(headers: HeaderMap) -> impl IntoResponse {
    if let Err(e) = check_loopback_host(&headers) {
        return e.into_response();
    }
    (
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/javascript; charset=utf-8"),
        )],
        CODEMIRROR6_JS,
    )
        .into_response()
}
