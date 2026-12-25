//! `application/vnd.amazon.eventstream`: the binary framing of Bedrock's replies.

use crate::error::AiError;
use crate::http::SseEvent;

#[derive(Default)]
pub(crate) struct AwsEventStream {
    buffer: Vec<u8>,
}

impl AwsEventStream {
    /// The messages completed by `chunk`: `event` is the `:event-type` header, `data` the payload.
    pub(crate) fn push(&mut self, chunk: &[u8]) -> Result<Vec<SseEvent>, AiError> {
        self.buffer.extend_from_slice(chunk);
        Err(AiError::protocol("bedrock's event stream is not read yet"))
    }
}
