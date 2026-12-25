//! Application Default Credentials for Vertex AI, where no API key is set: the service account or user file, exchanged for an access token.

use tokio_util::sync::CancellationToken;

use super::{Credential, Env};
use crate::error::AiError;

/// Where credentials would come from, for people; `None`: there are none. Reads no network.
pub(super) fn present(_: &Env) -> Option<String> {
    None
}

/// The credential and where it came from.
pub(super) async fn credentials(
    _: &Env,
    _: &reqwest::Client,
    _: &CancellationToken,
) -> Result<(Credential, String), AiError> {
    Err(AiError::Auth {
        message: "gcp credentials are not read yet".into(),
    })
}
