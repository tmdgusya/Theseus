//! Gemini: the Generative Language API, Vertex AI and Interactions.

use crate::adapter::{Adapter, Request};
use crate::error::AiError;
use crate::event::{Assembler, Finish};
use crate::http::{HttpCall, SseEvent, Wire};
use crate::model::Model;
use crate::types::ApiId;

pub(crate) struct GoogleGenerativeAi;

impl Adapter for GoogleGenerativeAi {
    const ID: ApiId = ApiId::GOOGLE_GENERATIVE_AI;
    type Wire = GoogleWire;

    fn call(&self, _: &Request<'_>, _: &mut Vec<String>) -> Result<HttpCall, AiError> {
        Err(AiError::config("google is not built yet"))
    }

    fn wire(&self, _: &Model) -> GoogleWire {
        GoogleWire
    }
}

pub(crate) struct GoogleVertex;

impl Adapter for GoogleVertex {
    const ID: ApiId = ApiId::GOOGLE_VERTEX;
    type Wire = GoogleWire;

    fn call(&self, _: &Request<'_>, _: &mut Vec<String>) -> Result<HttpCall, AiError> {
        Err(AiError::config("google is not built yet"))
    }

    fn wire(&self, _: &Model) -> GoogleWire {
        GoogleWire
    }
}

pub(crate) struct GoogleInteractions;

impl Adapter for GoogleInteractions {
    const ID: ApiId = ApiId::GOOGLE_INTERACTIONS;
    type Wire = GoogleWire;

    fn call(&self, _: &Request<'_>, _: &mut Vec<String>) -> Result<HttpCall, AiError> {
        Err(AiError::config("google is not built yet"))
    }

    fn wire(&self, _: &Model) -> GoogleWire {
        GoogleWire
    }
}

pub(crate) struct GoogleWire;

impl Wire for GoogleWire {
    fn on_event(&mut self, _: SseEvent, _: &mut Assembler) -> Result<Option<Finish>, AiError> {
        Err(AiError::protocol("google is not built yet"))
    }

    fn on_eof(&mut self, _: &mut Assembler) -> Result<Finish, AiError> {
        Err(AiError::protocol("google is not built yet"))
    }
}
