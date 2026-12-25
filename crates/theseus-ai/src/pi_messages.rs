//! the Radius gateway of pi.

use crate::adapter::{Adapter, Request};
use crate::error::AiError;
use crate::event::{Assembler, Finish};
use crate::http::{HttpCall, SseEvent, Wire};
use crate::model::Model;
use crate::types::ApiId;

pub(crate) struct PiMessages;

impl Adapter for PiMessages {
    const ID: ApiId = ApiId::PI_MESSAGES;
    type Wire = PiMessagesWire;

    fn call(&self, _: &Request<'_>, _: &mut Vec<String>) -> Result<HttpCall, AiError> {
        Err(AiError::config("pi_messages is not built yet"))
    }

    fn wire(&self, _: &Model) -> PiMessagesWire {
        PiMessagesWire
    }
}

pub(crate) struct PiMessagesWire;

impl Wire for PiMessagesWire {
    fn on_event(&mut self, _: SseEvent, _: &mut Assembler) -> Result<Option<Finish>, AiError> {
        Err(AiError::protocol("pi_messages is not built yet"))
    }

    fn on_eof(&mut self, _: &mut Assembler) -> Result<Finish, AiError> {
        Err(AiError::protocol("pi_messages is not built yet"))
    }
}
