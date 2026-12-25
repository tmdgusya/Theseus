//! Mistral chat completions.

use crate::adapter::{Adapter, Request};
use crate::error::AiError;
use crate::event::{Assembler, Finish};
use crate::http::{HttpCall, SseEvent, Wire};
use crate::model::Model;
use crate::types::ApiId;

pub(crate) struct MistralConversations;

impl Adapter for MistralConversations {
    const ID: ApiId = ApiId::MISTRAL_CONVERSATIONS;
    type Wire = MistralWire;

    fn call(&self, _: &Request<'_>, _: &mut Vec<String>) -> Result<HttpCall, AiError> {
        Err(AiError::config("mistral is not built yet"))
    }

    fn wire(&self, _: &Model) -> MistralWire {
        MistralWire
    }
}

pub(crate) struct MistralWire;

impl Wire for MistralWire {
    fn on_event(&mut self, _: SseEvent, _: &mut Assembler) -> Result<Option<Finish>, AiError> {
        Err(AiError::protocol("mistral is not built yet"))
    }

    fn on_eof(&mut self, _: &mut Assembler) -> Result<Finish, AiError> {
        Err(AiError::protocol("mistral is not built yet"))
    }
}
