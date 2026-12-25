//! AWS credentials for Bedrock, where no bearer key is set: environment keys, then the profile in ~/.aws.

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
        message: "aws credentials are not read yet".into(),
    })
}
