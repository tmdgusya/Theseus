//! the Responses API: OpenAI, Azure and the ChatGPT backend.

use crate::adapter::{Adapter, Request};
use crate::error::AiError;
use crate::event::{Assembler, Finish};
use crate::http::{HttpCall, SseEvent, Wire};
use crate::model::Model;
use crate::types::ApiId;

pub(crate) struct OpenAiResponses;

impl Adapter for OpenAiResponses {
    const ID: ApiId = ApiId::OPENAI_RESPONSES;
    type Wire = OpenaiResponsesWire;

    fn call(&self, _: &Request<'_>, _: &mut Vec<String>) -> Result<HttpCall, AiError> {
        Err(AiError::config("openai_responses is not built yet"))
    }

    fn wire(&self, _: &Model) -> OpenaiResponsesWire {
        OpenaiResponsesWire
    }
}

pub(crate) struct AzureOpenAiResponses;

impl Adapter for AzureOpenAiResponses {
    const ID: ApiId = ApiId::AZURE_OPENAI_RESPONSES;
    type Wire = OpenaiResponsesWire;

    fn call(&self, _: &Request<'_>, _: &mut Vec<String>) -> Result<HttpCall, AiError> {
        Err(AiError::config("openai_responses is not built yet"))
    }

    fn wire(&self, _: &Model) -> OpenaiResponsesWire {
        OpenaiResponsesWire
    }
}

pub(crate) struct OpenAiCodexResponses;

impl Adapter for OpenAiCodexResponses {
    const ID: ApiId = ApiId::OPENAI_CODEX_RESPONSES;
    type Wire = OpenaiResponsesWire;

    fn call(&self, _: &Request<'_>, _: &mut Vec<String>) -> Result<HttpCall, AiError> {
        Err(AiError::config("openai_responses is not built yet"))
    }

    fn wire(&self, _: &Model) -> OpenaiResponsesWire {
        OpenaiResponsesWire
    }
}

pub(crate) struct OpenaiResponsesWire;

impl Wire for OpenaiResponsesWire {
    fn on_event(&mut self, _: SseEvent, _: &mut Assembler) -> Result<Option<Finish>, AiError> {
        Err(AiError::protocol("openai_responses is not built yet"))
    }

    fn on_eof(&mut self, _: &mut Assembler) -> Result<Finish, AiError> {
        Err(AiError::protocol("openai_responses is not built yet"))
    }
}
