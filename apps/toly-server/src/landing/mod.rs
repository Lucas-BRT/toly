use crate::html::HtmlTemplate;
use askama::Template;
use axum::{Router, http::header, routing::get};

const SKY_ART: &[u8] = include_bytes!("carapace-sky.webp");
const HERO_ART: &[u8] = include_bytes!("carapace-dusk.webp");
const ASSET_CACHE_CONTROL: &str = "public, max-age=86400";

#[derive(Template)]
#[template(path = "landing/index.html")]
struct LandingTemplate {
    toly_version: &'static str,
}

pub(crate) fn router() -> Router {
    Router::new()
        .route(
            "/",
            get(|| async {
                HtmlTemplate(LandingTemplate {
                    toly_version: env!("CARGO_PKG_VERSION"),
                })
            }),
        )
        .route(
            "/assets/carapace-sky.webp",
            get(|| async {
                (
                    [
                        (header::CONTENT_TYPE, "image/webp"),
                        (header::CACHE_CONTROL, ASSET_CACHE_CONTROL),
                    ],
                    SKY_ART,
                )
            }),
        )
        .route(
            "/assets/carapace-dusk.webp",
            get(|| async {
                (
                    [
                        (header::CONTENT_TYPE, "image/webp"),
                        (header::CACHE_CONTROL, ASSET_CACHE_CONTROL),
                    ],
                    HERO_ART,
                )
            }),
        )
}
