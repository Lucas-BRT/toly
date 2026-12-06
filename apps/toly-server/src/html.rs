use askama::Template;
use axum::{
    http::{StatusCode, header},
    response::{Html, IntoResponse, Response},
};

/// Renders any Askama template into an Axum UTF-8 HTML response.
pub(crate) struct HtmlTemplate<T>(pub(crate) T);

impl<T: Template> IntoResponse for HtmlTemplate<T> {
    fn into_response(self) -> Response {
        match self.0.render() {
            Ok(body) => (
                [
                    (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                    (header::VARY, "HX-Request"),
                ],
                Html(body),
            )
                .into_response(),
            Err(error) => {
                tracing::error!(%error, "template rendering failed");
                StatusCode::INTERNAL_SERVER_ERROR.into_response()
            }
        }
    }
}
