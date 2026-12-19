//! Models, the endpoints they are reached through, and the TOML catalog that defines both.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::AiError;
use crate::types::{ApiId, ModelRef, Pricing, ProviderId};

/// Normalized reasoning depth. Each api translates it to its own dialect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThinkingLevel {
    Off,
    Minimal,
    Low,
    Medium,
    High,
    XHigh,
    Max,
}

impl ThinkingLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            ThinkingLevel::Off => "off",
            ThinkingLevel::Minimal => "minimal",
            ThinkingLevel::Low => "low",
            ThinkingLevel::Medium => "medium",
            ThinkingLevel::High => "high",
            ThinkingLevel::XHigh => "xhigh",
            ThinkingLevel::Max => "max",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Modality {
    Text,
    Image,
}

/// Per-model wire differences an api must respect. Each field names the api it applies to.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Compat {
    /// openai-completions: the request field for the output cap. Default `max_completion_tokens`.
    #[serde(default)]
    pub max_tokens_field: Option<String>,
    /// anthropic-messages: how a thinking level goes on the wire.
    #[serde(default)]
    pub thinking_format: ThinkingFormat,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThinkingFormat {
    /// `thinking: {type: "adaptive"}` plus `output_config.effort`.
    #[default]
    Adaptive,
    /// `thinking: {type: "enabled", budget_tokens}` for older models.
    Budget,
}

/// A credential. `Debug` never prints it, and it has no `Display` or `Serialize`.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Secret(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Auth {
    /// Local or ambient endpoints.
    None,
    /// Read the key from this environment variable at request time.
    Env(String),
    Key(Secret),
}

/// Where a provider's models are served, as configured.
#[derive(Clone, Debug, PartialEq)]
pub struct Endpoint {
    pub base_url: String,
    /// An environment variable that, when set, overrides `base_url`.
    pub base_url_env: Option<String>,
    pub auth: Auth,
    /// Extra request headers. They replace an adapter's default of the same name.
    pub headers: BTreeMap<String, String>,
}

/// An endpoint with environment lookups done.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedEndpoint {
    pub base_url: String,
    pub api_key: Option<Secret>,
    pub headers: BTreeMap<String, String>,
}

impl Endpoint {
    /// Resolves environment references through `env`, so callers and tests choose the source.
    pub fn resolve(
        &self,
        env: impl Fn(&str) -> Option<String>,
    ) -> Result<ResolvedEndpoint, AiError> {
        let base_url = self
            .base_url_env
            .as_deref()
            .and_then(&env)
            .unwrap_or_else(|| self.base_url.clone());
        let api_key = match &self.auth {
            Auth::None => None,
            Auth::Key(secret) => Some(secret.clone()),
            Auth::Env(var) => match env(var) {
                Some(value) if !value.is_empty() => Some(Secret(value)),
                _ => {
                    return Err(AiError::Auth {
                        message: format!("environment variable {var} is not set"),
                    });
                }
            },
        };
        Ok(ResolvedEndpoint {
            base_url,
            api_key,
            headers: self.headers.clone(),
        })
    }
}

/// A model record: what it is, how to reach it, what it can do, what it costs.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    /// The provider's own id for the model.
    pub id: String,
    pub name: String,
    pub provider: ProviderId,
    pub api: ApiId,
    pub endpoint: Endpoint,
    pub input: Vec<Modality>,
    /// Thinking levels the model accepts. Empty: no reasoning control.
    pub thinking: Vec<ThinkingLevel>,
    pub context_window: u32,
    pub max_output: u32,
    pub pricing: Pricing,
    pub compat: Compat,
}

impl Model {
    pub fn reference(&self) -> ModelRef {
        ModelRef {
            provider: self.provider.clone(),
            api: self.api.clone(),
            id: self.id.clone(),
        }
    }

    pub fn accepts_images(&self) -> bool {
        self.input.contains(&Modality::Image)
    }
}

/// Models by `provider/id`, plus aliases such as `deep` or `fast` that name one of them.
#[derive(Clone, Debug, Default)]
pub struct Catalog {
    models: BTreeMap<String, Model>,
    aliases: BTreeMap<String, String>,
}

impl Catalog {
    /// The bundled layer: well-known providers (endpoints and key variables), no models.
    pub const BUILTIN: &'static str = include_str!("catalog.toml");

    /// Builds a catalog from TOML layers. Later layers override earlier ones key by key, so
    /// `[Catalog::BUILTIN, user_toml]` patches the bundled providers.
    pub fn from_toml(layers: &[&str]) -> Result<Self, AiError> {
        let mut merged = toml::Table::new();
        for (i, layer) in layers.iter().enumerate() {
            let table: toml::Table = toml::from_str(layer)
                .map_err(|e| AiError::config(format!("catalog layer {i}: {e}")))?;
            merge_tables(&mut merged, table);
        }
        let file: CatalogFile = toml::Value::Table(merged)
            .try_into()
            .map_err(|e| AiError::config(format!("catalog: {e}")))?;
        file.build()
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

    pub fn aliases(&self) -> &BTreeMap<String, String> {
        &self.aliases
    }
}

fn merge_tables(base: &mut toml::Table, overlay: toml::Table) {
    for (key, value) in overlay {
        match (base.get_mut(&key), value) {
            (Some(toml::Value::Table(base)), toml::Value::Table(overlay)) => {
                merge_tables(base, overlay)
            }
            (_, value) => {
                base.insert(key, value);
            }
        }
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
    api: Option<String>,
    base_url: Option<String>,
    base_url_env: Option<String>,
    api_key_env: Option<String>,
    api_key: Option<Secret>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    models: BTreeMap<String, ModelFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelFile {
    name: Option<String>,
    api: Option<String>,
    context_window: u32,
    max_output: u32,
    input: Option<Vec<Modality>>,
    #[serde(default)]
    thinking: Vec<ThinkingLevel>,
    #[serde(default)]
    pricing: Pricing,
    #[serde(default)]
    compat: Compat,
}

impl CatalogFile {
    fn build(self) -> Result<Catalog, AiError> {
        let mut models = BTreeMap::new();
        for (provider_name, provider) in self.providers {
            let base_url = provider.base_url.ok_or_else(|| {
                AiError::config(format!("provider `{provider_name}` has no base_url"))
            })?;
            let auth = match (provider.api_key, provider.api_key_env) {
                (Some(_), Some(_)) => {
                    return Err(AiError::config(format!(
                        "provider `{provider_name}` sets both api_key and api_key_env"
                    )));
                }
                (Some(key), None) => Auth::Key(key),
                (None, Some(var)) => Auth::Env(var),
                (None, None) => Auth::None,
            };
            let endpoint = Endpoint {
                base_url,
                base_url_env: provider.base_url_env,
                auth,
                headers: provider.headers,
            };
            for (id, model) in provider.models {
                let api = model.api.or_else(|| provider.api.clone()).ok_or_else(|| {
                    AiError::config(format!(
                        "model `{provider_name}/{id}` has no api and its provider sets none"
                    ))
                })?;
                let record = Model {
                    name: model.name.unwrap_or_else(|| id.clone()),
                    provider: ProviderId(provider_name.clone()),
                    api: ApiId::new(api),
                    endpoint: endpoint.clone(),
                    input: model.input.unwrap_or_else(|| vec![Modality::Text]),
                    thinking: model.thinking,
                    context_window: model.context_window,
                    max_output: model.max_output,
                    pricing: model.pricing,
                    compat: model.compat,
                    id: id.clone(),
                };
                models.insert(format!("{provider_name}/{id}"), record);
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
            models,
            aliases: self.aliases,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let catalog = Catalog::from_toml(&[Catalog::BUILTIN, USER]).unwrap();
        let deep = catalog.resolve("deep").unwrap();
        assert_eq!(
            deep.reference(),
            ModelRef {
                provider: ProviderId("anthropic".into()),
                api: ApiId::ANTHROPIC_MESSAGES,
                id: "claude-x".into(),
            }
        );
        assert_eq!(deep.endpoint.auth, Auth::Env("ANTHROPIC_API_KEY".into()));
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
        let catalog = Catalog::from_toml(&[Catalog::BUILTIN, USER, patch]).unwrap();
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
    fn bad_catalogs_are_config_errors() {
        let cases = [
            "[aliases]\ndeep = \"nope/none\"",
            "[providers.x]\nbase_url = \"http://x\"\n[providers.x.models.m]\ncontext_window = 1\nmax_output = 1",
            "[providers.x]\nbase_url = \"http://x\"\napi = \"mock\"\napi_kye = \"typo\"",
            "[providers.x]\nbase_url = \"http://x\"\napi_key = \"k\"\napi_key_env = \"K\"",
        ];
        for case in cases {
            assert!(
                matches!(
                    Catalog::from_toml(&[Catalog::BUILTIN, case]),
                    Err(AiError::Config { .. })
                ),
                "{case}"
            );
        }
        assert!(matches!(
            Catalog::from_toml(&[Catalog::BUILTIN])
                .unwrap()
                .resolve("deep"),
            Err(AiError::Config { .. })
        ));
    }

    #[test]
    fn endpoint_reads_environment_at_request_time() {
        let catalog = Catalog::from_toml(&[Catalog::BUILTIN, USER]).unwrap();
        let endpoint = &catalog.resolve("deep").unwrap().endpoint;
        let env = |var: &str| match var {
            "ANTHROPIC_API_KEY" => Some("sk-test".to_owned()),
            "ANTHROPIC_BASE_URL" => Some("http://override".to_owned()),
            _ => None,
        };
        let resolved = endpoint.resolve(env).unwrap();
        assert_eq!(resolved.base_url, "http://override");
        assert_eq!(
            resolved.api_key.as_ref().map(Secret::expose),
            Some("sk-test")
        );
        assert!(matches!(
            endpoint.resolve(|_| None),
            Err(AiError::Auth { .. })
        ));
    }

    #[test]
    fn secrets_never_print() {
        let endpoint = Endpoint {
            base_url: "http://x".into(),
            base_url_env: None,
            auth: Auth::Key(Secret::new("sk-very-secret")),
            headers: BTreeMap::new(),
        };
        let printed = format!("{endpoint:?} {:?}", endpoint.resolve(|_| None).unwrap());
        assert!(!printed.contains("sk-very-secret"), "{printed}");
    }
}
