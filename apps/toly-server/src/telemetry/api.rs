use crate::telemetry::{
    model::{IngestBatch, IngestResponse},
    source::TelemetryService,
};
use axum::{
    Json,
    extract::{FromRequest, Request, State},
    http::{StatusCode, header},
    response::IntoResponse,
};

pub(crate) async fn ingest_samples(
    State(service): State<TelemetryService>,
    request: Request,
) -> Result<Json<IngestResponse>, (StatusCode, String)> {
    service.authorize_upload(request.headers())?;
    let Json(batch) = Json::<IngestBatch>::from_request(request, &service)
        .await
        .map_err(|error| (error.status(), error.body_text()))?;
    service.ingest_batch(batch).await.map(Json)
}

pub(crate) async fn get_report(
    State(service): State<TelemetryService>,
) -> Result<impl IntoResponse, StatusCode> {
    let snapshot = service.snapshot(false).await?;
    Ok((
        [(header::CONTENT_TYPE, "application/json")],
        snapshot.report_json,
    ))
}

pub(crate) async fn get_weights(
    State(service): State<TelemetryService>,
) -> Result<impl IntoResponse, StatusCode> {
    let snapshot = service.snapshot(false).await?;
    Ok((
        [(header::CONTENT_TYPE, "application/json")],
        snapshot.weights_json,
    ))
}
