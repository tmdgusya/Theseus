//! What Azure settles per user: where the resource is, and what its deployments are called. Both
//! protocols Azure serves need it, so it belongs to neither adapter.

use reqwest::Url;

use crate::auth::Access;

const HOSTS: [&str; 3] = [
    ".openai.azure.com",
    ".cognitiveservices.azure.com",
    ".ai.azure.com",
];

/// The API root of an Azure resource, when `url` is one written as the portal shows it: the bare
/// host, `/openai`, or the full responses endpoint. Any other URL is `None`, and used as it is.
pub(crate) fn api_root(url: &str) -> Option<String> {
    let mut url = Url::parse(url.trim()).ok()?;
    let host = url.host_str()?;
    if !HOSTS.iter().any(|suffix| host.ends_with(suffix)) {
        return None;
    }
    if !matches!(
        url.path().trim_end_matches('/'),
        "" | "/openai" | "/openai/v1/responses"
    ) {
        return None;
    }
    url.set_path("/openai/v1");
    url.set_query(None);
    Some(url.into())
}

/// The user's deployment of `model`, from `AZURE_OPENAI_DEPLOYMENT_NAME_MAP`
/// (`model=deployment,...`). `None`: the deployment is named after the model.
pub(crate) fn deployment<'a>(access: &'a Access, model: &str) -> Option<&'a str> {
    access
        .vars
        .get("AZURE_OPENAI_DEPLOYMENT_NAME_MAP")?
        .split(',')
        .filter_map(|entry| entry.split_once('='))
        .map(|(id, name)| (id.trim(), name.trim()))
        .find(|(id, name)| *id == model && !name.is_empty())
        .map(|(_, name)| name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portal_urls_become_the_api_root() {
        for (url, root) in [
            (
                "https://r.openai.azure.com",
                "https://r.openai.azure.com/openai/v1",
            ),
            (
                " https://r.cognitiveservices.azure.com/openai/ ",
                "https://r.cognitiveservices.azure.com/openai/v1",
            ),
            (
                "https://r.services.ai.azure.com/openai/v1/responses",
                "https://r.services.ai.azure.com/openai/v1",
            ),
            (
                "https://r.openai.azure.com/openai?api-version=2024-12-01",
                "https://r.openai.azure.com/openai/v1",
            ),
        ] {
            assert_eq!(api_root(url).as_deref(), Some(root), "{url}");
        }
        for url in [
            "https://r.openai.azure.com/openai/v1",
            "https://proxy.example/v1?custom=true",
            "https://openai.azure.com.example",
            "not-a-url",
        ] {
            assert_eq!(api_root(url), None, "{url}");
        }
    }
}
