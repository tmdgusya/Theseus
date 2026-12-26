//! The catalog: every provider and model Theseus knows, and the aliases that name them.
//!
//! Three layers, each patching the one before key by key: the models imported from pi
//! (`catalog/pi.json`, written by `scripts/import-pi-catalog.py`), how each provider is keyed
//! (`catalog/providers.toml`), and the user's `models.toml`.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::Deserialize;
use serde_json::Value;
use theseus_lang::Phrase;
use toml::de::{DeTable, DeValue};

use crate::auth::{Auth, Secret};
use crate::error::{AiError, place, toml_flaw};
use crate::model::{Compat, Endpoint, Modality, Model, ThinkingLevel};
use crate::types::{ApiId, Pricing, ProviderId};

/// A provider: whose models these are, and how they are reached.
#[derive(Clone, Debug, PartialEq)]
pub struct Provider {
    pub id: ProviderId,
    /// For people.
    pub name: String,
    pub endpoint: Endpoint,
}

/// Models by `provider/id`, plus aliases such as `deep` or `fast` that name one of them.
#[derive(Clone, Debug, Default)]
pub struct Catalog {
    providers: BTreeMap<String, Provider>,
    models: BTreeMap<String, Model>,
    aliases: BTreeMap<String, String>,
}

impl Catalog {
    /// The bundled providers and models under the user's `models.toml`, which overrides them key
    /// by key.
    pub fn load(user: &str) -> Result<Self, AiError> {
        Self::load_from("models.toml", user)
    }

    /// The same, with the user's file by its `name` in what is said of a mistake in it.
    pub fn load_from(name: &str, user: &str) -> Result<Self, AiError> {
        let mut merged = BUNDLED.clone();
        merge(&mut merged, layer(user, name)?);
        // Alone, for the line of what has no place in a catalog.
        toml::from_str::<CatalogFile>(user).map_err(|e| wrong(name, user, &e))?;
        // Each layer is well-formed here, and so is what they make together.
        let whole = Self::parse(merged)
            .map_err(|_| AiError::config(format!("{name}: it does not fit the models I know")))?;
        whole.build().map_err(|flaw| {
            let place = match place_of(user, &flaw.at) {
                Some(place) => format!("{name}, {place}"),
                None => name.to_owned(),
            };
            AiError::config(format!("{place}: {}", flaw.why))
        })
    }

    /// A catalog of these TOML layers alone; later ones override earlier ones key by key.
    pub fn from_toml(layers: &[&str]) -> Result<Self, AiError> {
        let mut merged = Value::Object(Default::default());
        for (i, text) in layers.iter().enumerate() {
            merge(&mut merged, layer(text, &format!("catalog layer {i}"))?);
        }
        let built = Self::parse(merged)?.build();
        built.map_err(|flaw| AiError::config(flaw.why))
    }

    fn parse(merged: Value) -> Result<CatalogFile, AiError> {
        serde_json::from_value(merged).map_err(|e| AiError::config(format!("catalog: {e}")))
    }

    /// Looks up an alias, or a `provider/model-id` name.
    pub fn resolve(&self, name: &str) -> Result<&Model, AiError> {
        let key = self.aliases.get(name).map(String::as_str).unwrap_or(name);
        self.models
            .get(key)
            .ok_or_else(|| AiError::config(Phrase::of(|l| l.sign.unknown_model(&name))))
    }

    pub fn models(&self) -> impl Iterator<Item = &Model> {
        self.models.values()
    }

    pub fn providers(&self) -> impl Iterator<Item = &Provider> {
        self.providers.values()
    }

    pub fn aliases(&self) -> &BTreeMap<String, String> {
        &self.aliases
    }
}

/// The models imported from pi, under how each provider is keyed.
static BUNDLED: LazyLock<Value> = LazyLock::new(|| {
    let mut models: Value =
        serde_json::from_str(include_str!("catalog/pi.json")).expect("pi.json is JSON");
    let providers = layer(include_str!("catalog/providers.toml"), "providers.toml");
    merge(&mut models, providers.expect("providers.toml is TOML"));
    models
});

fn layer(text: &str, name: &str) -> Result<Value, AiError> {
    toml::from_str(text).map_err(|e| wrong(name, text, &e))
}

fn wrong(name: &str, text: &str, e: &toml::de::Error) -> AiError {
    AiError::config(format!("{name}, {}", toml_flaw(text, e, SETTINGS)))
}

/// Every name `models.toml` may hold that Theseus gave, and the words its settings take: all of
/// the file that is ever told in a message.
const SETTINGS: &[&str] = &[
    "providers",
    "aliases",
    "deep",
    "fast",
    // a provider, and a model
    "name",
    "api",
    "base_url",
    "base_url_env",
    "api_key_env",
    "key_env",
    "auth",
    "aws",
    "gcp",
    "login",
    "vars",
    "api_key",
    "headers",
    "models",
    "context_window",
    "max_output",
    "input",
    "text",
    "image",
    "thinking",
    "thinking_words",
    "off",
    "minimal",
    "low",
    "medium",
    "high",
    "xhigh",
    "max",
    "pricing",
    "output",
    "cache_read",
    "cache_write",
    "tiers",
    "above",
    "compat",
    // compat
    "thinking_format",
    "reasoning_effort",
    "max_tokens_field",
    "thinking_budget_field",
    "chat_template_args",
    "requires_reasoning_content",
    "requires_assistant_content",
    "zai_tool_stream",
    "cache_control",
    "cache_control_on_tools",
    "allow_empty_signature",
    "requires_tool_call_id",
    "reasoning_replay",
    "session_headers",
    "session_format",
    "adaptive",
    "budget",
    "level",
    "openai",
    "openrouter",
    "deepseek",
    "qwen",
    "together",
    "zai",
    "baseten",
    "openai-nosession",
    "affinity",
    "opencode",
];

/// Where `text` sets the key at `path`, or as much of the path as it sets.
fn place_of(text: &str, path: &[String]) -> Option<String> {
    let root = DeTable::parse(text).ok()?;
    let mut table = root.get_ref();
    let mut at = None;
    for name in path {
        let Some((key, value)) = table.iter().find(|(key, _)| key.get_ref() == name.as_str())
        else {
            break;
        };
        at = Some(place(text, key.span().start));
        match value.get_ref() {
            DeValue::Table(inner) => table = inner,
            _ => break,
        }
    }
    at
}

/// What makes a catalog of well-formed parts unusable.
struct Flaw {
    /// The keys down to it.
    at: Vec<String>,
    /// Without a name out of the file: it may be a key in the wrong place.
    why: String,
}

impl Flaw {
    fn new(at: &[&str], why: impl Into<String>) -> Flaw {
        Flaw {
            at: at.iter().map(|key| (*key).to_owned()).collect(),
            why: why.into(),
        }
    }
}

fn merge(base: &mut Value, overlay: Value) {
    match (base, overlay) {
        (Value::Object(base), Value::Object(overlay)) => {
            for (key, value) in overlay {
                match base.get_mut(&key) {
                    Some(old) => merge(old, value),
                    None => {
                        base.insert(key, value);
                    }
                }
            }
        }
        (base, overlay) => *base = overlay,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogFile {
    #[serde(default)]
    providers: BTreeMap<String, ProviderFile>,
    #[serde(default)]
    aliases: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProviderFile {
    name: Option<String>,
    api: Option<String>,
    base_url: Option<String>,
    base_url_env: Option<String>,
    /// One variable, as written before a provider could have several.
    api_key_env: Option<String>,
    #[serde(default)]
    key_env: Vec<String>,
    auth: Option<AuthKind>,
    login: Option<String>,
    #[serde(default)]
    vars: Vec<String>,
    api_key: Option<Secret>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    models: BTreeMap<String, ModelFile>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum AuthKind {
    Aws,
    Gcp,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelFile {
    name: Option<String>,
    api: Option<String>,
    base_url: Option<String>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    /// Needed, but a layer that changes a model of another leaves it out.
    context_window: Option<u32>,
    /// The same.
    max_output: Option<u32>,
    input: Option<Vec<Modality>>,
    #[serde(default)]
    thinking: Vec<ThinkingLevel>,
    #[serde(default)]
    thinking_words: BTreeMap<ThinkingLevel, String>,
    #[serde(default)]
    pricing: Pricing,
    #[serde(default)]
    compat: Compat,
}

impl CatalogFile {
    fn build(self) -> Result<Catalog, Flaw> {
        let mut models = BTreeMap::new();
        let mut providers = BTreeMap::new();
        for (provider_name, provider) in self.providers {
            let here = ["providers", &provider_name];
            let base_url = (provider.base_url)
                .ok_or_else(|| Flaw::new(&here, "this provider has no `base_url`"))?;
            if provider.api_key.is_some() && provider.api_key_env.is_some() {
                let why = "this provider sets both `api_key` and `api_key_env`";
                return Err(Flaw::new(&here, why));
            }
            let names = match provider.api_key_env {
                Some(name) => vec![name],
                None => provider.key_env,
            };
            let auth = match (provider.api_key, provider.auth) {
                (Some(key), _) => Auth::Key(key),
                (None, Some(AuthKind::Aws)) => Auth::Aws(names),
                (None, Some(AuthKind::Gcp)) => Auth::Gcp(names),
                (None, None) if names.is_empty() && provider.login.is_none() => Auth::None,
                (None, None) => Auth::Env(names),
            };
            let endpoint = Endpoint {
                base_url,
                base_url_env: provider.base_url_env,
                auth,
                login: provider.login,
                vars: provider.vars,
                headers: provider.headers,
            };
            let id = ProviderId(provider_name.clone());
            providers.insert(
                provider_name.clone(),
                Provider {
                    name: provider.name.unwrap_or_else(|| provider_name.clone()),
                    id: id.clone(),
                    endpoint: endpoint.clone(),
                },
            );
            for (model_id, model) in provider.models {
                let lacks = |what: &str| {
                    let why = format!("this model has no {what}");
                    Flaw::new(&["providers", &provider_name, "models", &model_id], why)
                };
                let api = (model.api.or_else(|| provider.api.clone()))
                    .ok_or_else(|| lacks("`api`, and its provider sets none"))?;
                let context_window =
                    (model.context_window).ok_or_else(|| lacks("`context_window`"))?;
                let max_output = model.max_output.ok_or_else(|| lacks("`max_output`"))?;
                let mut endpoint = endpoint.clone();
                endpoint.headers.extend(model.headers);
                if let Some(base_url) = model.base_url {
                    endpoint.base_url = base_url;
                }
                let record = Model {
                    name: model.name.unwrap_or_else(|| model_id.clone()),
                    provider: id.clone(),
                    api: ApiId::new(api),
                    endpoint,
                    input: model.input.unwrap_or_else(|| vec![Modality::Text]),
                    thinking: model.thinking,
                    thinking_words: model.thinking_words,
                    context_window,
                    max_output,
                    pricing: model.pricing,
                    compat: model.compat,
                    id: model_id.clone(),
                };
                models.insert(format!("{provider_name}/{model_id}"), record);
            }
        }
        for (alias, target) in &self.aliases {
            if !models.contains_key(target) {
                let why = "this alias names a model I do not know";
                return Err(Flaw::new(&["aliases", alias], why));
            }
        }
        Ok(Catalog {
            providers,
            models,
            aliases: self.aliases,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ModelRef;

    const USER: &str = r#"
        [providers.anthropic.models."claude-x"]
        context_window = 1000
        max_output = 100
        thinking = ["low", "high"]
        pricing = { input = 3.0, output = 15.0 }

        [providers.local]
        api = "openai-completions"
        base_url = "http://localhost:8080/v1"

        [providers.local.models."qwen:7b"]
        context_window = 32000
        max_output = 4096

        [aliases]
        deep = "anthropic/claude-x"
        fast = "local/qwen:7b"
    "#;

    #[test]
    fn aliases_resolve_through_layers() {
        let catalog = Catalog::load(USER).unwrap();
        let deep = catalog.resolve("deep").unwrap();
        assert_eq!(
            deep.reference(),
            ModelRef {
                provider: ProviderId("anthropic".into()),
                api: ApiId::ANTHROPIC_MESSAGES,
                id: "claude-x".into(),
            }
        );
        assert_eq!(
            deep.endpoint.auth,
            Auth::Env(vec!["ANTHROPIC_API_KEY".into()])
        );
        assert_eq!(deep.thinking, vec![ThinkingLevel::Low, ThinkingLevel::High]);
        let fast = catalog.resolve("fast").unwrap();
        assert_eq!(fast.api, ApiId::OPENAI_COMPLETIONS);
        assert_eq!(fast.endpoint.auth, Auth::None);
        assert_eq!(catalog.resolve("local/qwen:7b").unwrap(), fast);
    }

    #[test]
    fn later_layers_override_earlier_ones() {
        let patch = r#"
            [providers.anthropic]
            base_url = "https://proxy.example"
            [aliases]
            deep = "local/qwen:7b"
        "#;
        let catalog = Catalog::load(&format!(
            "{}\n{patch}",
            USER.split("[aliases]").next().unwrap()
        ))
        .unwrap();
        assert_eq!(
            catalog
                .resolve("anthropic/claude-x")
                .unwrap()
                .endpoint
                .base_url,
            "https://proxy.example"
        );
        assert_eq!(catalog.resolve("deep").unwrap().id, "qwen:7b");
    }

    #[test]
    fn every_bundled_provider_has_a_name_and_every_model_a_known_api() {
        let catalog = Catalog::load("").unwrap();
        assert_eq!(catalog.models().count(), 1752);
        assert_eq!(catalog.providers().count(), 44);
        for provider in catalog.providers() {
            assert_ne!(
                provider.name, provider.id.0,
                "{} has no entry in providers.toml",
                provider.id
            );
        }
        let known = crate::Client::new();
        for model in catalog.models() {
            assert!(
                known.speaks(&model.api),
                "{}/{}: {}",
                model.provider,
                model.id,
                model.api
            );
        }
    }

    #[test]
    fn a_model_entry_patches_the_bundled_one() {
        let user = "[providers.anthropic.models.\"claude-opus-5-5\"]\nmax_output = 5";
        let bundled = Catalog::load("").unwrap();
        let patched = Catalog::load(user).unwrap();
        let name = "anthropic/claude-opus-5-5";
        let mut expected = bundled.resolve(name).unwrap().clone();
        expected.max_output = 5;
        assert_eq!(patched.resolve(name).unwrap(), &expected);
    }

    #[test]
    fn a_syntax_error_names_its_line_and_never_quotes_a_key() {
        let error = Catalog::load("[providers.x]\napi_key = \"sk-very-secret\" oops").unwrap_err();
        let said = error.to_string();
        assert!(said.contains("models.toml, line 2"), "{said}");
        assert!(!said.contains("sk-very"), "{said}");
    }

    /// Whatever is wrong in the user's file, the message leads there.
    #[test]
    fn a_mistake_in_the_users_file_names_the_file_and_the_line() {
        // changes a bundled model, which is no mistake
        let good = "[providers.anthropic.models.\"claude-opus-5-5\"]\nmax_output = 5\n";
        let model =
            "[providers.x]\nbase_url = \"http://x\"\napi = \"mock\"\n[providers.x.models.m]\n";
        // whatever holds `sk-` or `1234567890` is a key where it does not belong
        let cases = [
            (
                "[aliases]\ndeep = [\"sk-1\"]",
                (4, 8),
                "`deep` takes text in quotes",
            ),
            (
                "[aliases]\nfast = \"sk-1\"",
                (4, 1),
                "this alias names a model I do not know",
            ),
            (
                "[aliases]\nsk-1 = \"x/y\"",
                (4, 1),
                "this alias names a model I do not know",
            ),
            ("[aliases]\nsk-1 = 5", (4, 8), "this takes text in quotes"),
            (
                "[providers.sk-1]\nname = \"X\"",
                (3, 12),
                "this provider has no `base_url`",
            ),
            (
                "[providers.x]\nsk-1 = \"k\"",
                (4, 1),
                "there is no such setting here; there are name, api",
            ),
            (
                "[providers.x]\n\"sk-1, expected `name`\" = 5",
                (4, 1),
                "there is no such setting here; there are name, api",
            ),
            (
                "[providers.x]\napi_key = 1234567890",
                (4, 11),
                "`api_key` takes text in quotes",
            ),
            (
                "[providers.x]\napi_key = sk-1",
                (4, 11),
                "text needs quotes around it",
            ),
            (
                "[providers.x]\napi_key = \"sk-1",
                (4, 16),
                "the quotes around this text do not close",
            ),
            (
                "[providers.x]\napi_key sk-1",
                (4, 9),
                "there is no `=` here",
            ),
            ("sk-1", (3, 5), "there is no `=` here"),
            (
                "[providers.x]\napi_key = \"a\" sk-1",
                (4, 15),
                "this is not TOML",
            ),
            (
                "[providers.x]\nsk-1 = 1\nsk-1 = 1",
                (5, 1),
                "this name is set twice",
            ),
            (
                "[providers.x]\nheaders = \"Bearer sk-1\"",
                (4, 11),
                "`headers` takes a table of names and values",
            ),
            (
                "[providers.x]\nheaders = { authorization = 1234567890 }",
                (4, 29),
                "this takes text in quotes",
            ),
            (
                "[providers.x]\nauth = \"sk-1\"",
                (4, 8),
                "`auth` takes aws, gcp",
            ),
            (
                "[providers.x]\nvars = \"sk-1, expected a map\"",
                (4, 8),
                "`vars` takes a list in `[ ]`",
            ),
            // every table tells all of its settings, so none is missing in SETTINGS
            (
                &format!("{model}sk-1 = 1"),
                (7, 1),
                "there is no such setting here; there are name, api, base_url, headers, context_window",
            ),
            (
                &format!("{model}pricing = {{ sk-1 = 1 }}"),
                (7, 13),
                "there is no such setting here; there are input, output",
            ),
            (
                &format!("{model}pricing = {{ tiers = [{{ sk-1 = 1 }}] }}"),
                (7, 24),
                "there is no such setting here; there are above",
            ),
            (
                &format!("{model}max_output = 1"),
                (6, 21),
                "this model has no `context_window`",
            ),
            (
                &format!("{model}context_window = \"sk-1\""),
                (7, 18),
                "`context_window` takes a whole number from 0 up",
            ),
            (
                &format!("{model}input = [\"sk-1\"]"),
                (7, 10),
                "`input` takes text, image",
            ),
            (
                &format!("{model}thinking = [\"low\", \"sk-1\"]"),
                (7, 20),
                "`thinking` takes off, minimal, low, medium, high",
            ),
            (
                &format!("{model}thinking_words = {{ sk-1 = \"x\" }}"),
                (7, 20),
                "this takes off, minimal, low",
            ),
            (
                &format!("{model}pricing = {{ input = \"sk-1\" }}"),
                (7, 21),
                "`input` takes a number",
            ),
            (
                &format!("{model}compat = {{ sk-1 = true }}"),
                (7, 12),
                "there is no such setting here; there are thinking_format",
            ),
            (
                &format!("{model}compat = {{ thinking_format = \"sk-1\" }}"),
                (7, 30),
                "`thinking_format` takes adaptive, budget",
            ),
            (
                &format!("{model}compat = {{ session_format = \"sk-1\" }}"),
                (7, 29),
                "`session_format` takes openai, ",
            ),
        ];
        let mut wrong = Vec::new();
        for (bad, (line, column), why) in cases {
            let error = Catalog::load_from("/home/me/models.toml", &format!("{good}{bad}"));
            let error = error.unwrap_err();
            let said = error.to_string();
            let told = format!("/home/me/models.toml, line {line}, column {column}: {why}");
            if !said.contains(&told) {
                wrong.push(format!("{bad}\n  {said}\n  is not {told}"));
            }
            for said in [said, format!("{error:?}")] {
                assert!(!said.contains("sk-") && !said.contains("1234"), "{said}");
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn bad_catalogs_are_config_errors() {
        let cases = [
            "[aliases]\ndeep = \"nope/none\"",
            "[providers.x]\nbase_url = \"http://x\"\n[providers.x.models.m]\ncontext_window = 1\nmax_output = 1",
            "[providers.x]\nbase_url = \"http://x\"\napi = \"mock\"\napi_kye = \"typo\"",
            "[providers.x]\nbase_url = \"http://x\"\napi_key = \"k\"\napi_key_env = \"K\"",
        ];
        for case in cases {
            assert!(
                matches!(Catalog::load(case), Err(AiError::Config { .. })),
                "{case}"
            );
        }
        assert!(matches!(
            Catalog::load("").unwrap().resolve("deep"),
            Err(AiError::Config { .. })
        ));
    }
}
