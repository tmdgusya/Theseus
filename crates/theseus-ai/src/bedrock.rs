//! Bedrock ConverseStream.

use crate::adapter::{Adapter, Request};
use crate::error::AiError;
use crate::event::{Assembler, Finish};
use crate::http::{Framing, HttpCall, SseEvent, Wire};
use crate::model::Model;
use crate::types::ApiId;

pub(crate) struct BedrockConverseStream;

impl Adapter for BedrockConverseStream {
    const ID: ApiId = ApiId::BEDROCK_CONVERSE_STREAM;
    const FRAMING: Framing = Framing::AwsEventStream;
    type Wire = BedrockWire;

    fn call(&self, _: &Request<'_>, _: &mut Vec<String>) -> Result<HttpCall, AiError> {
        Err(AiError::config("bedrock is not built yet"))
    }

    fn wire(&self, _: &Model) -> BedrockWire {
        BedrockWire
    }
}

pub(crate) struct BedrockWire;

impl Wire for BedrockWire {
    fn on_event(&mut self, _: SseEvent, _: &mut Assembler) -> Result<Option<Finish>, AiError> {
        Err(AiError::protocol("bedrock is not built yet"))
    }

    fn on_eof(&mut self, _: &mut Assembler) -> Result<Finish, AiError> {
        Err(AiError::protocol("bedrock is not built yet"))
    }
}
