//! Self-hosted release mirror and `install.sh` server for `toly`.

use crate::telemetry::auth::UploadToken;
use anyhow::Context;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
use topcoat::{
    context::{Cx, context},
    router::{
        BodyLimit, HeaderMap, OriginPolicy, StatusCode,
        content::Json,
        header, path_param,
        request::{Bytes, headers},
        response::{IntoResponse, Response},
        route,
    },
};

const INSTALL_SH: &str = include_str!("../../../install.sh");
/// Maximum binary archive upload size (64 MiB).
const MAX_UPLOAD_BYTES: usize = 64 * 1024 * 1024;
const ALLOWED_CHANNELS: [&str; 2] = ["stable", "preview"];
static TMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);

path_param!(channel);
path_param!(asset);

#[derive(Clone)]
pub(crate) struct MirrorState {
    data_dir: PathBuf,
    publish_token: Option<UploadToken>,
    public_url: String,
}

impl MirrorState {
    pub(crate) fn from_env() -> anyhow::Result<Self> {
        let data_dir = env::var_os("TOLY_MIRROR_DATA")
            .map_or_else(|| PathBuf::from("/data/releases"), PathBuf::from);
        Self::with_data_dir(data_dir)
    }

    pub(crate) fn with_data_dir(data_dir: PathBuf) -> anyhow::Result<Self> {
        fs::create_dir_all(&data_dir)
            .with_context(|| format!("create release directory {}", data_dir.display()))?;
        let publish_token = UploadToken::from_raw(env::var("TOLY_MIRROR_TOKEN").ok().as_deref());
        let public_url = env::var("TOLY_MIRROR_PUBLIC_URL")
            .unwrap_or_else(|_| "https://toly.lucasbrt.dev".to_owned());
        Ok(Self {
            data_dir,
            publish_token,
            public_url,
        })
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(crate) struct UploadResponse {
    channel: String,
    asset: String,
    bytes: usize,
    sha256: String,
}

#[route(GET "/install.sh")]
pub(crate) async fn get_install_sh(cx: &Cx) -> topcoat::Result<Response> {
    let state = context::<MirrorState>(cx);
    let header_line = format!(
        "TOLY_MIRROR_URL=\"${{TOLY_MIRROR_URL:-{}}}\"\n",
        state.public_url.trim_end_matches('/')
    );
    let body = if let Some(rest) = INSTALL_SH.strip_prefix("#!/bin/sh\n") {
        format!("#!/bin/sh\n{header_line}{rest}")
    } else {
        format!("{header_line}{INSTALL_SH}")
    };
    (
        [(header::CONTENT_TYPE, "text/x-shellscript; charset=utf-8")],
        body,
    )
        .into_response(cx)
}

fn validate_channel(raw: &str) -> Result<&str, (StatusCode, &'static str)> {
    if ALLOWED_CHANNELS.contains(&raw) {
        Ok(raw)
    } else {
        Err((StatusCode::BAD_REQUEST, "invalid channel"))
    }
}

fn validate_asset(raw: &str) -> Result<&str, (StatusCode, &'static str)> {
    let valid = !raw.is_empty()
        && raw.len() <= 128
        && !raw.contains("..")
        && raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    if valid {
        Ok(raw)
    } else {
        Err((StatusCode::BAD_REQUEST, "invalid asset name"))
    }
}

fn check_auth(
    hdrs: &HeaderMap,
    expected: Option<UploadToken>,
) -> Result<(), (StatusCode, &'static str)> {
    let Some(token) = expected else {
        return Err((StatusCode::SERVICE_UNAVAILABLE, "publishing disabled"));
    };
    if token.verify_headers(hdrs) {
        Ok(())
    } else {
        Err((StatusCode::UNAUTHORIZED, "unauthorized"))
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), (StatusCode, &'static str)> {
    if let Some(parent) = path.parent()
        && let Err(err) = fs::create_dir_all(parent)
    {
        tracing::error!(%err, dir = %parent.display(), "failed to create mirror directory");
        return Err((StatusCode::INTERNAL_SERVER_ERROR, "internal server error"));
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("upload");
    let seq = TMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!(".{name}.tmp.{}.{seq}", std::process::id()));
    if let Err(err) = fs::write(&tmp, bytes) {
        tracing::error!(%err, path = %tmp.display(), "failed to write temp mirror file");
        return Err((StatusCode::INTERNAL_SERVER_ERROR, "internal server error"));
    }
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        tracing::error!(%err, path = %path.display(), "failed to rename mirror file");
        return Err((StatusCode::INTERNAL_SERVER_ERROR, "internal server error"));
    }
    Ok(())
}

#[route(GET "/releases/{channel}/latest.json")]
pub(crate) async fn get_manifest(cx: &Cx) -> topcoat::Result<Response> {
    let state = context::<MirrorState>(cx);
    let ch = match validate_channel(channel(cx)) {
        Ok(ch) => ch,
        Err(err) => return err.into_response(cx),
    };
    let path = state.data_dir.join(ch).join("latest.json");
    let Ok(bytes) = fs::read(path) else {
        return (StatusCode::NOT_FOUND, "manifest not found").into_response(cx);
    };
    ([(header::CONTENT_TYPE, "application/json")], bytes).into_response(cx)
}

#[route(GET "/releases/{channel}/{asset}")]
pub(crate) async fn get_asset(cx: &Cx) -> topcoat::Result<Response> {
    let state = context::<MirrorState>(cx);
    let ch = match validate_channel(channel(cx)) {
        Ok(ch) => ch,
        Err(err) => return err.into_response(cx),
    };
    let name = match validate_asset(asset(cx)) {
        Ok(name) => name,
        Err(err) => return err.into_response(cx),
    };
    let path = state.data_dir.join(ch).join(name);
    let Ok(bytes) = fs::read(path) else {
        return (StatusCode::NOT_FOUND, "asset not found").into_response(cx);
    };
    ([(header::CONTENT_TYPE, "application/octet-stream")], bytes).into_response(cx)
}

#[route(
    PUT "/v1/publish/{channel}/manifest",
    with(BodyLimit::max(MAX_UPLOAD_BYTES)),
    with(OriginPolicy::dangerous_disable())
)]
pub(crate) async fn put_manifest(cx: &Cx, body: Bytes) -> topcoat::Result<Response> {
    let state = context::<MirrorState>(cx);
    if let Err(err) = check_auth(headers(cx), state.publish_token) {
        return err.into_response(cx);
    }
    let ch = match validate_channel(channel(cx)) {
        Ok(ch) => ch,
        Err(err) => return err.into_response(cx),
    };
    if let Err(err) = serde_json::from_slice::<serde_json::Value>(&body) {
        return (StatusCode::BAD_REQUEST, err.to_string()).into_response(cx);
    }
    let path = state.data_dir.join(ch).join("latest.json");
    if let Err(err) = write_atomic(&path, &body) {
        return err.into_response(cx);
    }
    StatusCode::OK.into_response(cx)
}

#[route(
    PUT "/v1/publish/{channel}/{asset}",
    with(BodyLimit::max(MAX_UPLOAD_BYTES)),
    with(OriginPolicy::dangerous_disable())
)]
pub(crate) async fn put_asset(cx: &Cx, body: Bytes) -> topcoat::Result<Response> {
    let state = context::<MirrorState>(cx);
    if let Err(err) = check_auth(headers(cx), state.publish_token) {
        return err.into_response(cx);
    }
    let ch = match validate_channel(channel(cx)) {
        Ok(ch) => ch,
        Err(err) => return err.into_response(cx),
    };
    let name = match validate_asset(asset(cx)) {
        Ok(name) => name,
        Err(err) => return err.into_response(cx),
    };
    let path = state.data_dir.join(ch).join(name);
    if let Err(err) = write_atomic(&path, &body) {
        return err.into_response(cx);
    }
    let sha256 = hex::encode(Sha256::digest(&body));
    Json(UploadResponse {
        channel: ch.to_owned(),
        asset: name.to_owned(),
        bytes: body.len(),
        sha256,
    })
    .into_response(cx)
}
