use crate::{
    rate_limit::{RateLimiters, extract_client_ip},
    telemetry::{
        model::{IngestBatch, IngestResponse, PublicReport},
        source::TelemetryService,
    },
};
use topcoat::{
    context::{Cx, context},
    openapi::{Document, OpenApi, Operation, SecurityScheme},
    router::{
        Body, BodyLimit, HeaderValue, Next, OriginPolicy, StatusCode,
        content::Json,
        header, layer,
        request::{Bytes, headers},
        response::{IntoResponse, Response},
        route, router,
    },
};

/// Maximum HTTP request body size accepted by telemetry endpoints (512 KiB).
pub(crate) const MAX_BODY_BYTES: usize = 512 * 1024;

#[layer("/v1")]
async fn v1_cors(cx: &Cx, body: Body, next: Next<'_>) -> topcoat::Result<Response> {
    let mut response = next.run(cx, body).await?;
    let hdrs = response.headers_mut();
    hdrs.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    hdrs.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, PUT, OPTIONS"),
    );
    hdrs.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("authorization, content-type"),
    );
    Ok(response)
}

#[route(
    POST "/v1/samples",
    with(BodyLimit::max(MAX_BODY_BYTES)),
    with(OriginPolicy::dangerous_disable()),
    with(Operation::new()
        .summary("Ingest quota telemetry samples")
        .tag("telemetry")
        .security("bearer")
        .request::<Json<IngestBatch>>()
        .response_with::<Json<IngestResponse>>(StatusCode::OK, "Ingest summary")
        .response(StatusCode::BAD_REQUEST, "Invalid JSON payload")
        .response(StatusCode::UNAUTHORIZED, "Missing or invalid bearer token")
        .response(StatusCode::PAYLOAD_TOO_LARGE, "Batch exceeds maximum size")
        .response(StatusCode::TOO_MANY_REQUESTS, "Rate limit exceeded"))
)]
pub(crate) async fn ingest_samples(cx: &Cx, body: Bytes) -> topcoat::Result<Response> {
    let limiters = context::<RateLimiters>(cx);
    if let Err(err) = limiters.samples.check_cx(cx) {
        return err.into_response(cx);
    }

    let service = context::<TelemetryService>(cx);
    let authenticated = match service.authorize_upload(headers(cx)) {
        Ok(authenticated) => authenticated,
        Err(err) => return err.into_response(cx),
    };

    let batch: IngestBatch = match serde_json::from_slice(&body) {
        Ok(batch) => batch,
        Err(error) => return (StatusCode::BAD_REQUEST, error.to_string()).into_response(cx),
    };

    let client = extract_client_ip(cx);
    let budget = limiters.daily_samples.remaining(client);
    if budget == 0 {
        return (StatusCode::TOO_MANY_REQUESTS, "daily sample limit reached").into_response(cx);
    }
    match service.ingest_batch(batch, authenticated, budget).await {
        Ok(res) => {
            limiters
                .daily_samples
                .spend(client, u32::try_from(res.accepted).unwrap_or(u32::MAX));
            Json(res).into_response(cx)
        }
        Err(err) => err.into_response(cx),
    }
}

#[route(
    GET "/v1/report.json",
    with(Operation::new()
        .summary("Get aggregated quota telemetry report")
        .tag("telemetry")
        .response_with::<Json<PublicReport>>(
            StatusCode::OK,
            "Aggregated telemetry report",
        )
        .response(StatusCode::TOO_MANY_REQUESTS, "Rate limit exceeded"))
)]
pub(crate) async fn get_report(cx: &Cx) -> topcoat::Result<Response> {
    let limiters = context::<RateLimiters>(cx);
    if let Err(err) = limiters.report.check_cx(cx) {
        return err.into_response(cx);
    }

    let service = context::<TelemetryService>(cx);
    let snapshot = match service.snapshot(false).await {
        Ok(snapshot) => snapshot,
        Err(status) => return (status, "telemetry report unavailable").into_response(cx),
    };
    (
        [(header::CONTENT_TYPE, "application/json")],
        snapshot.report_json,
    )
        .into_response(cx)
}

#[route(
    GET "/v1/weights.json",
    with(Operation::new()
        .summary("Get empirical model quota weights")
        .tag("telemetry")
        .response_with::<Json<PublicReport>>(StatusCode::OK, "Empirical model weights")
        .response(StatusCode::TOO_MANY_REQUESTS, "Rate limit exceeded"))
)]
pub(crate) async fn get_weights(cx: &Cx) -> topcoat::Result<Response> {
    let limiters = context::<RateLimiters>(cx);
    if let Err(err) = limiters.report.check_cx(cx) {
        return err.into_response(cx);
    }

    let service = context::<TelemetryService>(cx);
    let snapshot = match service.snapshot(false).await {
        Ok(snapshot) => snapshot,
        Err(status) => return status.into_response(cx),
    };
    (
        [(header::CONTENT_TYPE, "application/json")],
        snapshot.weights_json,
    )
        .into_response(cx)
}

#[route(GET "/openapi.json")]
pub(crate) async fn openapi_spec(cx: &Cx) -> topcoat::Result<Document> {
    Ok(OpenApi::new("Toly Server API", env!("CARGO_PKG_VERSION"))
        .security_scheme("bearer", SecurityScheme::bearer())
        .generate(&router(cx)))
}
