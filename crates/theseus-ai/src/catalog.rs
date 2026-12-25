//! The catalog: every provider and model Theseus knows, and the aliases that name them.
//!
//! Three layers, each patching the one before key by key: the models imported from pi
//! (`catalog/pi.json`, written by `scripts/import-pi-catalog.py`), how each provider is keyed
//! (`catalog/providers.toml`), and the user's `models.toml`.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::Deserialize;
use serde_json::Value;

use crate::auth::{Auth, Secret};
use crate::error::AiError;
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
        let mut merged = BUNDLED.clone();
        merge(&mut merged, layer(user, "models.toml")?);
        Self::build(merged)
    }

    /// A catalog of these TOML layers alone; later ones override earlier ones key by key.
    pub fn from_toml(layers: &[&str]) -> Result<Self, AiError> {
        let mut merged = Value::Object(Default::default());
        for (i, text) in layers.iter().enumerate() {
            merge(&mut merged, layer(text, &format!("catalog layer {i}"))?);
        }
        Self::build(merged)
    }

    fn build(merged: Value) -> Result<Self, AiError> {
        serde_json::from_value::<CatalogFile>(merged)
            .map_err(|e| AiError::config(format!("catalog: {e}")))?
            .build()
    }

    /// Looks up an alias, or a `provider/model-id` name.
    pub fn resolve(&self, name: &str) -> Result<&Model, AiError> {
        let key = self.aliases.get(name).map(String::as_str).unwrap_or(name);
        self.models
            .get(key)
            .ok_or_else(|| AiError::config(format!("unknown model or alias `{name}`")))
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
    toml::from_str(text).map_err(|e: toml::de::Error| {
        // The error's own text quotes the line, and that line may hold a key.
        let line = e
            .span()
            .map_or(1, |at| text[..at.start].matches('\n').count() + 1);
        AiError::config(format!("{name}, line {line}: {}", e.message()))
    })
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
    context_window: u32,
    max_output: u32,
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
    fn build(self) -> Result<Catalog, AiError> {
        let mut models = BTreeMap::new();
        let mut providers = BTreeMap::new();
        for (provider_name, provider) in self.providers {
            let base_url = provider.base_url.ok_or_else(|| {
                AiError::config(format!("provider `{provider_name}` has no base_url"))
            })?;
            if provider.api_key.is_some() && provider.api_key_env.is_some() {
                return Err(AiError::config(format!(
                    "provider `{provider_name}` sets both api_key and api_key_env"
                )));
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
                let api = model.api.or_else(|| provider.api.clone()).ok_or_else(|| {
                    AiError::config(format!(
                        "model `{provider_name}/{model_id}` has no api and its provider sets none"
                    ))
                })?;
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
                    context_window: model.context_window,
                    max_output: model.max_output,
                    pricing: model.pricing,
                    compat: model.compat,
                    id: model_id.clone(),
                };
                models.insert(format!("{provider_name}/{model_id}"), record);
            }
        }
        for (alias, target) in &self.aliases {
            if !models.contains_key(target) {
                return Err(AiError::config(format!(
                    "alias `{alias}` points to unknown model `{target}`"
                )));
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
