use axum::{Router, http::header, routing::get};

const HTMX_JS: &str = include_str!("../assets/htmx.min.js");
const QUOTA_CSS: &str = include_str!("../assets/quota.css");
const QUOTA_JS: &str = include_str!("../assets/quota.js");

const ASSET_CACHE_CONTROL: &str = "public, max-age=3600";
const VENDOR_CACHE_CONTROL: &str = "public, max-age=86400, immutable";

pub(crate) fn router() -> Router {
    Router::new()
        .route(
            "/assets/htmx.min.js",
            get(|| async {
                (
                    [
                        (
                            header::CONTENT_TYPE,
                            "application/javascript; charset=utf-8",
                        ),
                        (header::CACHE_CONTROL, VENDOR_CACHE_CONTROL),
                    ],
                    HTMX_JS,
                )
            }),
        )
        .route(
            "/assets/quota.css",
            get(|| async {
                (
                    [
                        (header::CONTENT_TYPE, "text/css; charset=utf-8"),
                        (header::CACHE_CONTROL, ASSET_CACHE_CONTROL),
                    ],
                    QUOTA_CSS,
                )
            }),
        )
        .route(
            "/assets/quota.js",
            get(|| async {
                (
                    [
                        (
                            header::CONTENT_TYPE,
                            "application/javascript; charset=utf-8",
                        ),
                        (header::CACHE_CONTROL, ASSET_CACHE_CONTROL),
                    ],
                    QUOTA_JS,
                )
            }),
        )
}
