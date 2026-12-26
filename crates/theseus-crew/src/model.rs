//! Naming a model: a catalog alias (or `provider/id`), or `mock:<file>` for canned turns.
//!
//! A canned-turns file is a JSON array of turns, or `{ "provider": "<name>", "turns": [...] }`
//! to name the provider the turns stand in for (default `mock`), so tests can tell providers
//! apart, with `"pricing": { "input": <USD per MTok>, ... }` to give it a price, and
//! `"images": false` for a model that takes no pictures. A turn's
//! `"usage": { "input": n, "output": n, "cache_read": n, "cache_write": n }` is what the provider
//! reports it used.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde::Deserialize;
use serde_json::Value;
use theseus_ai::{
    AiError, Catalog, Client, MockApi, MockEnd, MockTurn, Modality, Model, Pricing, ProviderId,
    Usage,
};
use theseus_host::ledger::content_hash;
use theseus_host::ledger::files;
use theseus_lang::Phrase;

/// A model ready to call, and the planks that say which one it is.
pub struct Resolved {
    pub client: Client,
    pub model: Model,
    /// `provider/id`, the `model` plank.
    pub reference: String,
    /// For canned turns: a hash of the file, so a run records which script it was fed.
    pub turns_hash: Option<String>,
}

/// One canned assistant turn. Blocks stream in this order: thinking, text, `run` calls, raw calls.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CannedTurn {
    thinking: Option<String>,
    text: Option<String>,
    /// Each is the code of one `run` call; ids are `t<turn>-<n>`.
    #[serde(default)]
    run: Vec<String>,
    /// Calls with any name and arguments, to exercise malformed calls.
    #[serde(default)]
    calls: Vec<CannedCall>,
    /// How the turn ends at the provider, when it does not end normally.
    end: Option<CannedEnd>,
    /// What the provider reports the turn used; its cost comes from the file's pricing.
    usage: Option<Usage>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum CannedEnd {
    /// The model declines.
    Refusal,
    /// The provider rejects the request.
    Error,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CannedCall {
    id: Option<String>,
    name: String,
    arguments: Value,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum CannedFile {
    Turns(Vec<CannedTurn>),
    Named {
        provider: String,
        pricing: Option<Pricing>,
        #[serde(default = "yes")]
        images: bool,
        turns: Vec<CannedTurn>,
    },
}

fn yes() -> bool {
    true
}

/// `spec` made independent of the working directory so a resumed run finds the same model: a
/// mock file path, relative to `base`, becomes absolute.
pub fn canonical_spec(spec: &str, base: &Path) -> Result<String, String> {
    match spec.strip_prefix("mock:") {
        Some(file) => {
            let path =
                std::fs::canonicalize(base.join(file)).map_err(|e| format!("{file}: {e}"))?;
            Ok(format!("mock:{}", path.display()))
        }
        None => Ok(spec.to_owned()),
    }
}

/// Resolves `spec`. For canned turns, the first `answered` turns are skipped: the transcript
/// already holds them, and the model is asked only for the turns after.
pub fn resolve(spec: &str, catalog: Option<&Path>, answered: usize) -> Result<Resolved, String> {
    if let Some(file) = spec.strip_prefix("mock:") {
        let text = files::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
        let (provider, pricing, images, turns) =
            match serde_json::from_str(&text).map_err(|e| format!("{file}: canned turns: {e}"))? {
                CannedFile::Turns(turns) => (None, None, true, turns),
                CannedFile::Named {
                    provider,
                    pricing,
                    images,
                    turns,
                } => (Some(provider), pricing, images, turns),
            };
        let mock = MockApi::new(
            turns
                .into_iter()
                .enumerate()
                .map(|(i, t)| canned(i + 1, t))
                .skip(answered),
        );
        let mut model = MockApi::model();
        if let Some(provider) = provider {
            model.provider = ProviderId(provider);
        }
        model.pricing = pricing.unwrap_or_default();
        if !images {
            model.input = vec![Modality::Text];
        }
        return Ok(Resolved {
            client: Client::new().with(mock),
            reference: format!("{}/{}", model.provider, model.id),
            model,
            turns_hash: Some(content_hash(text.as_bytes())[..16].to_owned()),
        });
    }
    let path = catalog_path(catalog);
    let user = match &path {
        Some(p) if p.exists() => {
            files::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?
        }
        Some(p) if catalog.is_some() => return Err(format!("{}: no such catalog", p.display())),
        _ => String::new(),
    };
    let name = path.map_or_else(String::new, |p| p.display().to_string());
    let catalog = catalog_of(&name, &user)?;
    let model = catalog
        .resolve(spec)
        .map_err(|e| format!("{e}; {}", remedy(spec)))?;
    Ok(Resolved {
        client: Client::new(),
        reference: format!("{}/{}", model.provider, model.id),
        model: model.clone(),
        turns_hash: None,
    })
}

/// The catalog with the user's file `name`, which holds `user`. A message asks for it several
/// times over, and it is thousands of models, so the last one is kept.
fn catalog_of(name: &str, user: &str) -> Result<Arc<Catalog>, String> {
    static LAST: Mutex<Option<([String; 2], Arc<Catalog>)>> = Mutex::new(None);
    // the file may hold a key, which is not kept twice
    let of = [name.to_owned(), content_hash(user.as_bytes())];
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, catalog)) = last.as_ref().filter(|(last, _)| *last == of) {
        return Ok(catalog.clone());
    }
    let catalog = Arc::new(Catalog::load_from(name, user).map_err(|e| flaw(e).en().to_owned())?);
    *last = Some((of, catalog.clone()));
    Ok(catalog)
}

/// What is wrong with a catalog, as its reader words it.
pub fn flaw(e: AiError) -> Phrase {
    match e {
        AiError::Config { message } => message,
        e => Phrase::with(|lang| e.said(lang)),
    }
}

/// What helps when no model goes by `name`, on the command line.
pub fn remedy(name: &str) -> String {
    if name.contains('/') {
        return "`theseus models` lists those there are".into();
    }
    format!(
        "`theseus login` connects a provider and `theseus model {name} <provider/id>` names its model (/models on the bridge does both)"
    )
}

/// The user's catalog: the one given, else `$XDG_CONFIG_HOME/theseus/models.toml`, else
/// `~/.config/theseus/models.toml`.
pub fn catalog_path(given: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = given {
        return Some(path.to_path_buf());
    }
    let dir = |name| {
        std::env::var_os(name)
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
    };
    let config = dir("XDG_CONFIG_HOME").or_else(|| Some(dir("HOME")?.join(".config")))?;
    Some(config.join("theseus").join("models.toml"))
}

fn canned(turn: usize, t: CannedTurn) -> MockTurn {
    let mut out = MockTurn::new();
    if let Some(thinking) = t.thinking {
        out = out.thinking(thinking);
    }
    if let Some(text) = t.text {
        out = out.text(text);
    }
    let offset = t.run.len();
    for (n, code) in t.run.into_iter().enumerate() {
        out = out.tool_call(
            format!("t{turn}-{}", n + 1),
            theseus_loop::RUN,
            serde_json::json!({ "code": code }),
        );
    }
    for (n, call) in t.calls.into_iter().enumerate() {
        let id = call
            .id
            .unwrap_or_else(|| format!("t{turn}-{}", offset + n + 1));
        out = out.tool_call(id, call.name, call.arguments);
    }
    if let Some(usage) = t.usage {
        out = out.usage(usage);
    }
    match t.end {
        None => out,
        Some(CannedEnd::Refusal) => out.end(MockEnd::Refusal),
        Some(CannedEnd::Error) => out.end(MockEnd::Reject(AiError::Provider {
            message: "mock: the provider is overloaded".into(),
        })),
    }
}
