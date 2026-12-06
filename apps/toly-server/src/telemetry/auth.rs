use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use topcoat::router::{HeaderMap, header};

/// Constant-time bearer token verifier for telemetry uploads.
#[derive(Clone, Copy)]
pub(crate) struct UploadToken {
    hash: [u8; 32],
}

impl UploadToken {
    pub(crate) fn from_raw(token: Option<&str>) -> Option<Self> {
        token
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| Self {
                hash: Sha256::digest(value.as_bytes()).into(),
            })
    }

    pub(crate) fn verify_headers(self, headers: &HeaderMap) -> bool {
        headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .is_some_and(|provided| {
                Sha256::digest(provided.as_bytes())
                    .as_slice()
                    .ct_eq(&self.hash)
                    .into()
            })
    }
}
