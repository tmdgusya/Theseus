//! What a wire protocol has to say, and the one place that runs it over HTTP.
//!
//! An [`Adapter`] turns a request into an HTTP call and reads the reply's events. It does no I/O:
//! [`HttpApi`] asks the [`Keyring`] for access, sends the call, retries, frames the reply, and
//! handles cancellation, so every protocol fails and streams the same way.

use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use crate::api::{Api, Options};
use crate::auth::{Access, Keyring};
use crate::error::AiError;
use crate::event::{Assembler, EventStream};
use crate::http::{DEFAULT_MAX_RETRIES, Framing, HttpCall, Wire, driven, read};
use crate::model::Model;
use crate::types::{ApiId, Context};

/// All an adapter may look at while it builds a call.
pub(crate) struct Request<'a> {
    pub model: &'a Model,
    pub access: &'a Access,
    pub context: &'a Context,
    pub options: &'a Options,
}

pub(crate) trait Adapter: Send + Sync + 'static {
    const ID: ApiId;
    const FRAMING: Framing = Framing::Sse;
    type Wire: Wire;

    /// The call for one assistant turn. What the model cannot honor goes into `warnings`.
    fn call(&self, request: &Request<'_>, warnings: &mut Vec<String>) -> Result<HttpCall, AiError>;

    /// A fresh reader for one reply.
    fn wire(&self, model: &Model) -> Self::Wire;
}

pub(crate) struct HttpApi<A> {
    adapter: Arc<A>,
    http: reqwest::Client,
    keyring: Arc<Keyring>,
}

impl<A: Adapter> HttpApi<A> {
    pub(crate) fn new(adapter: A, http: reqwest::Client, keyring: Arc<Keyring>) -> Self {
        HttpApi {
            adapter: Arc::new(adapter),
            http,
            keyring,
        }
    }
}

impl<A: Adapter> Api for HttpApi<A> {
    fn id(&self) -> ApiId {
        A::ID
    }

    fn stream(
        &self,
        model: &Model,
        context: &Context,
        options: &Options,
        cancel: CancellationToken,
    ) -> EventStream {
        let (adapter, http, keyring) = (
            self.adapter.clone(),
            self.http.clone(),
            self.keyring.clone(),
        );
        let (model, context, options) = (model.clone(), context.clone(), options.clone());
        driven(move |tx| async move {
            let mut warnings = Vec::new();
            let call = keyring.access(&model, &cancel).await.and_then(|access| {
                let request = Request {
                    model: &model,
                    access: &access,
                    context: &context,
                    options: &options,
                };
                adapter.call(&request, &mut warnings)
            });
            let asm = Assembler::new(&model, tx, warnings);
            match call {
                Ok(call) => {
                    let retries = options.max_retries.unwrap_or(DEFAULT_MAX_RETRIES);
                    read(
                        http,
                        call,
                        A::FRAMING,
                        adapter.wire(&model),
                        asm,
                        retries,
                        cancel,
                    )
                    .await;
                }
                Err(error) => asm.fail(error),
            }
        })
    }
}
