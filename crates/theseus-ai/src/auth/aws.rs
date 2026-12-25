//! AWS credentials for Bedrock, where no bearer key is set: environment keys, then the profile in
//! ~/.aws. And the signature a request makes with them.
//!
//! What needs a sign-in or another AWS service (SSO, assumed roles, instance metadata) is not
//! followed: the error names it, with the way around it.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{SystemTime, UNIX_EPOCH};

use reqwest::Url;
use reqwest::header::{AUTHORIZATION, HOST, HeaderValue};
use ring::{digest, hmac};
use serde::Deserialize;
use tokio_util::sync::CancellationToken;

use super::{Credential, Env, Secret};
use crate::error::AiError;
use crate::http::HttpCall;

/// Where credentials would come from, for people; `None`: there are none. Reads no network.
pub(super) fn present(env: &Env) -> Option<String> {
    find(env).ok().map(|(_, source)| source)
}

/// The credential and where it came from.
pub(super) async fn credentials(
    env: &Env,
    _: &reqwest::Client,
    cancel: &CancellationToken,
) -> Result<(Credential, String), AiError> {
    let (found, source) = find(env)?;
    let credential = match found {
        Found::Keys(credential) => credential,
        Found::Process(command) => tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(AiError::Aborted),
            credential = run(&command, &source) => credential?,
        },
    };
    Ok((credential, source))
}

/// The region of the profile `AWS_PROFILE` names, where no region is set outright.
pub(super) fn profile_region(env: &Env) -> Option<String> {
    if var(env, "AWS_REGION").is_some() || var(env, "AWS_DEFAULT_REGION").is_some() {
        return None;
    }
    let name = var(env, "AWS_PROFILE")?;
    profile(env, &name).ok()??.remove("region")
}

enum Found {
    Keys(Credential),
    /// A command that prints keys (`credential_process`).
    Process(String),
}

fn find(env: &Env) -> Result<(Found, String), AiError> {
    if let (Some(access_key), Some(secret_key)) = (
        var(env, "AWS_ACCESS_KEY_ID"),
        var(env, "AWS_SECRET_ACCESS_KEY"),
    ) {
        let keys = Credential::Aws {
            access_key,
            secret_key: Secret(secret_key),
            session_token: var(env, "AWS_SESSION_TOKEN").map(Secret),
        };
        return Ok((Found::Keys(keys), "AWS_ACCESS_KEY_ID".into()));
    }
    let named = var(env, "AWS_PROFILE");
    let name = named.as_deref().unwrap_or("default");
    let source = format!("AWS profile {name}");
    match profile(env, name)? {
        Some(settings) => return from_profile(settings, &source).map(|found| (found, source)),
        None if named.is_some() => {
            return Err(auth(format!(
                "{source} is not in ~/.aws/config or ~/.aws/credentials"
            )));
        }
        None => {}
    }
    let ambient = [
        ("AWS_WEB_IDENTITY_TOKEN_FILE", "a web identity role"),
        ("AWS_CONTAINER_CREDENTIALS_RELATIVE_URI", "a container role"),
        ("AWS_CONTAINER_CREDENTIALS_FULL_URI", "a container role"),
    ];
    if let Some((name, what)) = ambient.iter().find(|(name, _)| var(env, name).is_some()) {
        return Err(unsupported(name, what));
    }
    Err(auth(
        "no AWS credentials: set AWS_BEARER_TOKEN_BEDROCK, or AWS_ACCESS_KEY_ID and \
         AWS_SECRET_ACCESS_KEY, or AWS_PROFILE (EC2 instance roles are not supported)",
    ))
}

/// Checked in the order of the AWS SDKs: a role in a profile outranks the keys next to it.
fn from_profile(mut settings: BTreeMap<String, String>, source: &str) -> Result<Found, AiError> {
    if settings.contains_key("role_arn") {
        return Err(unsupported(source, "an assumed role (role_arn)"));
    }
    if let (Some(access_key), Some(secret_key)) = (
        settings.remove("aws_access_key_id"),
        settings.remove("aws_secret_access_key"),
    ) {
        return Ok(Found::Keys(Credential::Aws {
            access_key,
            secret_key: Secret(secret_key),
            session_token: settings.remove("aws_session_token").map(Secret),
        }));
    }
    if let Some(command) = settings.remove("credential_process") {
        return Ok(Found::Process(command));
    }
    for (key, what) in [
        ("sso_session", "an SSO sign-in (sso_session)"),
        ("sso_start_url", "an SSO sign-in (sso_start_url)"),
        ("login_session", "a console sign-in (login_session)"),
    ] {
        if settings.contains_key(key) {
            return Err(unsupported(source, what));
        }
    }
    Err(auth(format!(
        "{source} has no aws_access_key_id with aws_secret_access_key, and no credential_process"
    )))
}

fn unsupported(source: &str, what: &str) -> AiError {
    auth(format!(
        "{source} uses {what}, which Theseus does not support; give it keys instead, for example \
         with `aws configure export-credentials --format env`"
    ))
}

fn auth(message: impl Into<String>) -> AiError {
    AiError::Auth {
        message: message.into(),
    }
}

fn var(env: &Env, name: &str) -> Option<String> {
    env(name).filter(|value| !value.is_empty())
}

/// A profile's settings from both files; the credentials file wins. `None`: neither has it.
fn profile(env: &Env, name: &str) -> Result<Option<BTreeMap<String, String>>, AiError> {
    let mut found = None;
    for (setting, file, in_config) in [
        ("AWS_CONFIG_FILE", ".aws/config", true),
        ("AWS_SHARED_CREDENTIALS_FILE", ".aws/credentials", false),
    ] {
        let home = || var(env, "HOME").or_else(|| var(env, "USERPROFILE"));
        let Some(path) = var(env, setting)
            .map(PathBuf::from)
            .or_else(|| Some(PathBuf::from(home()?).join(file)))
        else {
            continue;
        };
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Err(auth(format!("{}: {error}", path.display()))),
        };
        if let Some(settings) = section(&text, name, in_config) {
            found.get_or_insert_with(BTreeMap::new).extend(settings);
        }
    }
    Ok(found)
}

/// One profile's section of an AWS settings file. The config file writes `[profile name]` for all
/// but the default one; the credentials file writes `[name]`.
fn section(text: &str, profile: &str, in_config: bool) -> Option<BTreeMap<String, String>> {
    let mut found: Option<BTreeMap<String, String>> = None;
    let mut inside = false;
    // `s3 =` opens a group of indented settings, which are not the profile's own.
    let mut in_group = false;
    for raw in text.lines() {
        let line = uncommented(raw);
        if line.is_empty() {
            continue;
        }
        if let Some(title) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            let title = title.trim();
            let name = match title.split_once(char::is_whitespace) {
                Some(("profile", name)) if in_config => name.trim().trim_matches(['"', '\'']),
                _ if in_config && title != "default" => "",
                _ => title,
            };
            inside = name == profile;
            in_group = false;
            if inside {
                found.get_or_insert_default();
            }
            continue;
        }
        let Some(settings) = found.as_mut().filter(|_| inside) else {
            continue;
        };
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if in_group && raw.starts_with(char::is_whitespace) {
            continue;
        }
        let (key, value) = (key.trim(), value.trim());
        in_group = value.is_empty();
        if !in_group {
            settings.insert(key.to_owned(), value.to_owned());
        }
    }
    found
}

/// A line without its comment: `#` or `;`, at the start or after a space.
fn uncommented(line: &str) -> &str {
    let mut after_space = true;
    for (at, c) in line.char_indices() {
        if after_space && matches!(c, '#' | ';') {
            return line[..at].trim();
        }
        after_space = c.is_whitespace();
    }
    line.trim()
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ProcessOutput {
    version: u32,
    access_key_id: String,
    secret_access_key: Secret,
    session_token: Option<Secret>,
}

/// Runs a `credential_process`. What it printed may hold keys, so no error quotes it.
async fn run(command: &str, source: &str) -> Result<Credential, AiError> {
    let output = tokio::process::Command::new("sh")
        .args(["-c", command])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| auth(format!("credential_process of {source}: {e}")))?;
    if !output.status.success() {
        return Err(auth(format!(
            "credential_process of {source} failed with {}; run it by hand to see why",
            output.status
        )));
    }
    match serde_json::from_slice::<ProcessOutput>(&output.stdout) {
        Ok(keys) if keys.version == 1 => Ok(Credential::Aws {
            access_key: keys.access_key_id,
            secret_key: keys.secret_access_key,
            session_token: keys.session_token,
        }),
        _ => Err(auth(format!(
            "credential_process of {source} did not print version 1 credentials"
        ))),
    }
}

/// Signature Version 4: who signs, and for which service.
pub(crate) struct Signer<'a> {
    pub access_key: &'a str,
    pub secret_key: &'a Secret,
    pub session_token: Option<&'a Secret>,
    pub region: &'a str,
    pub service: &'a str,
}

impl Signer<'_> {
    /// Signs a finished call, every header included. Nothing in it may change afterwards.
    pub(crate) fn sign(&self, call: &mut HttpCall, now: SystemTime) -> Result<(), AiError> {
        let url =
            Url::parse(&call.url).map_err(|e| AiError::config(format!("{}: {e}", call.url)))?;
        let host = match (url.host_str(), url.port()) {
            (Some(host), Some(port)) => format!("{host}:{port}"),
            (Some(host), None) => host.to_owned(),
            (None, _) => return Err(AiError::config(format!("{} names no host", call.url))),
        };
        let time = timestamp(now);
        let date = &time[..8];
        // The client writes `host` from the URL, so a configured one would break the signature.
        call.headers.remove(HOST);
        call.headers.remove(AUTHORIZATION);
        call.headers.insert("x-amz-date", header(&time)?);
        if let Some(token) = self.session_token {
            let mut token = header(token.expose())?;
            token.set_sensitive(true);
            call.headers.insert("x-amz-security-token", token);
        }

        let mut signed = BTreeMap::from([("host", host)]);
        for (name, value) in &call.headers {
            let value = value.to_str().map_err(|_| {
                AiError::config(format!("header {name} cannot be signed: it is not ASCII"))
            })?;
            let words: Vec<&str> = value.split_ascii_whitespace().collect();
            signed.insert(name.as_str(), words.join(" "));
        }
        let names = signed.keys().copied().collect::<Vec<_>>().join(";");
        let lines: String = signed.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
        let canonical = format!(
            "POST\n{}\n{}\n{lines}\n{names}\n{}",
            // The path is encoded once more than it is sent. Only S3 differs.
            uri_encode(url.path(), "/"),
            url.query().unwrap_or_default(),
            sha256(&call.body),
        );
        let scope = format!("{date}/{}/{}/aws4_request", self.region, self.service);
        let text = format!(
            "AWS4-HMAC-SHA256\n{time}\n{scope}\n{}",
            sha256(canonical.as_bytes())
        );
        let secret = format!("AWS4{}", self.secret_key.expose());
        let key = [date, self.region, self.service, "aws4_request"]
            .iter()
            .fold(secret.into_bytes(), |key, part| mac(&key, part));
        let mut authorization = header(&format!(
            "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={names}, Signature={}",
            self.access_key,
            hex(&mac(&key, &text)),
        ))?;
        authorization.set_sensitive(true);
        call.headers.insert(AUTHORIZATION, authorization);
        Ok(())
    }
}

fn header(value: &str) -> Result<HeaderValue, AiError> {
    HeaderValue::try_from(value)
        .map_err(|_| AiError::config("aws credentials are not valid header values"))
}

/// Percent-encodes everything but unreserved characters and those in `keep`.
pub(crate) fn uri_encode(text: &str, keep: &str) -> String {
    text.bytes().fold(String::new(), |mut out, byte| {
        let c = char::from(byte);
        if c.is_ascii_alphanumeric() || "-_.~".contains(c) || keep.contains(c) {
            out.push(c);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
        out
    })
}

fn mac(key: &[u8], text: &str) -> Vec<u8> {
    let key = hmac::Key::new(hmac::HMAC_SHA256, key);
    hmac::sign(&key, text.as_bytes()).as_ref().to_vec()
}

fn sha256(bytes: &[u8]) -> String {
    hex(digest::digest(&digest::SHA256, bytes).as_ref())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `20150830T123600Z`.
fn timestamp(now: SystemTime) -> String {
    let secs = now
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let (days, rest) = (secs / 86_400, secs % 86_400);
    // Years start in March here, which puts the leap day last (Hinnant's civil_from_days).
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}T{:02}{:02}{:02}Z",
        rest / 3_600,
        rest / 60 % 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use reqwest::header::{HeaderMap, HeaderName};

    use super::*;

    const EXAMPLE_KEY: &str = "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY";
    const EXAMPLE_TOKEN: &str = "AQoDYXdzEPT//////////wEXAMPLEtc764bNrC9SAPBSM22wDOk4x4HIZ8j4FZTwdQWLWsKWHGBuFqwAeMicRXmxfpSPfIeoIYRqTflfKD8YUuwthAx7mSEI/qkPpKPi/kMcGdQrmGdeehM4IC1NtBmUpp2wUE8phUZampKsburEDy0KPkyQDYwT7WZ0wq5VSXDvp75YU9HFvlRd8Tx6q6fE8YQcHNVXAkiY9q6d+xo0rKwT38xVqr7ZD0u0iPPkUL64lIZbqBAz+scqKmlzm8FDrypNC9Yjc8fPOLn9FX9KSYvKTr4rvx3iSIlTJabIQwj2ICCR/oLxBA==";

    /// The `authorization` header of a call signed at 2015-08-30T12:36:00Z.
    fn authorization(
        url: &str,
        headers: &[(&'static str, &'static str)],
        body: &str,
        token: Option<&str>,
        (region, service): (&str, &str),
    ) -> String {
        let mut call = HttpCall {
            url: url.into(),
            headers: headers
                .iter()
                .map(|(name, value)| {
                    (
                        HeaderName::from_static(name),
                        HeaderValue::from_static(value),
                    )
                })
                .collect::<HeaderMap>(),
            body: body.into(),
        };
        let token = token.map(Secret::new);
        Signer {
            access_key: "AKIDEXAMPLE",
            secret_key: &Secret::new(EXAMPLE_KEY),
            session_token: token.as_ref(),
            region,
            service,
        }
        .sign(&mut call, UNIX_EPOCH + Duration::from_secs(1_440_938_160))
        .unwrap();
        assert!(!format!("{:?}", call.headers).contains("AKIDEXAMPLE"));
        call.headers[AUTHORIZATION].to_str().unwrap().to_owned()
    }

    /// The POST cases of AWS's signing test suite (awslabs/aws-c-auth, tests/aws-signing-test-suite).
    #[test]
    fn signatures_match_the_published_vectors() {
        let url = "https://example.amazonaws.com/";
        let body_hash = "9095672bbd1f56dfc5b65f3e153adc8731a4a654192329106275f4c7b24d0b6e";
        let cases = [
            // post-vanilla
            (
                authorization(url, &[], "", None, ("us-east-1", "service")),
                "host;x-amz-date",
                "5da7c1a2acd57cee7505fc6676e4e544621c30862966e37dddb68e92efbe5d6b",
            ),
            // post-sts-header-before
            (
                authorization(url, &[], "", Some(EXAMPLE_TOKEN), ("us-east-1", "service")),
                "host;x-amz-date;x-amz-security-token",
                "85d96828115b5dc0cfc3bd16ad9e210dd772bbebba041836c64533a82be05ead",
            ),
            // post-x-www-form-urlencoded
            (
                authorization(
                    url,
                    &[
                        ("content-type", "application/x-www-form-urlencoded"),
                        ("content-length", "13"),
                        ("x-amz-content-sha256", body_hash),
                    ],
                    "Param1=value1",
                    None,
                    ("us-east-1", "service"),
                ),
                "content-length;content-type;host;x-amz-content-sha256;x-amz-date",
                "d3875051da38690788ef43de4db0d8f280229d82040bfac253562e56c3f20e0b",
            ),
        ];
        for (got, names, signature) in cases {
            assert_eq!(
                got,
                format!(
                    "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/service/aws4_request, SignedHeaders={names}, Signature={signature}"
                )
            );
        }
    }

    /// A Bedrock path has an escaped colon, which the suite has no POST case for. The expected
    /// signature was made with botocore 1.45.8.
    #[test]
    fn an_escaped_path_is_signed_as_botocore_signs_it() {
        let got = authorization(
            "https://bedrock-runtime.us-west-2.amazonaws.com/model/us.anthropic.claude-sonnet-4-5-20250929-v1%3A0/converse-stream",
            &[
                ("content-type", "application/json"),
                ("accept", "application/vnd.amazon.eventstream"),
                ("x-team", "a  b"),
                ("host", "elsewhere.example"),
            ],
            "{\"messages\":[]}",
            Some("TOKEN"),
            ("us-west-2", "bedrock"),
        );
        assert!(
            got.ends_with(
                "SignedHeaders=accept;content-type;host;x-amz-date;x-amz-security-token;x-team, Signature=755f89e2dbddf2627d76f31ab802c35e69284a8f6aa7451f012ecb3517c31134"
            ),
            "{got}"
        );
    }

    #[test]
    fn timestamps_follow_the_calendar() {
        for (secs, expected) in [
            (0, "19700101T000000Z"),
            (951_782_399, "20000228T235959Z"),
            (951_782_400, "20000229T000000Z"),
            (1_709_251_199, "20240229T235959Z"),
            (4_107_542_400, "21000301T000000Z"),
        ] {
            assert_eq!(timestamp(UNIX_EPOCH + Duration::from_secs(secs)), expected);
        }
    }

    /// A home directory with these AWS files, removed when dropped.
    struct Home(PathBuf);

    impl Home {
        fn new(name: &str, config: &str, credentials: &str) -> Home {
            let dir =
                std::env::temp_dir().join(format!("theseus-aws-{}-{name}", std::process::id()));
            std::fs::create_dir_all(dir.join(".aws")).unwrap();
            std::fs::write(dir.join(".aws/config"), config).unwrap();
            std::fs::write(dir.join(".aws/credentials"), credentials).unwrap();
            Home(dir)
        }

        fn env(&self, vars: &[(&str, &str)]) -> Box<Env> {
            let mut vars: BTreeMap<String, String> = vars
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect();
            vars.insert("HOME".into(), self.0.display().to_string());
            Box::new(move |name| vars.get(name).cloned())
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    async fn ask(env: &Env) -> Result<(Credential, String), AiError> {
        credentials(env, &reqwest::Client::new(), &CancellationToken::new()).await
    }

    fn keys(access_key: &str, secret_key: &str, token: Option<&str>) -> Credential {
        Credential::Aws {
            access_key: access_key.into(),
            secret_key: Secret::new(secret_key),
            session_token: token.map(Secret::new),
        }
    }

    const CONFIG: &str = r#"
# a comment
[default]
region = us-west-1
[profile work]
region = eu-west-3 ; near the office
s3 =
  region = nowhere
aws_access_key_id = from-config
[profile "tool"]
credential_process = printf '{"Version":1,"AccessKeyId":"P","SecretAccessKey":"ps=","SessionToken":"pt"}'
[profile broken]
credential_process = echo printed-secret; exit 3
[profile chatty]
credential_process = echo printed-secret
[profile slow]
credential_process = sleep 60
[profile sso]
sso_session = corp
[sso-session corp]
sso_start_url = https://example.awsapps.com/start
[profile role]
role_arn = arn:aws:iam::123456789012:role/x
aws_access_key_id = ignored
aws_secret_access_key = ignored
[work]
region = not-a-profile-section
"#;
    const CREDENTIALS: &str = "[default]\naws_access_key_id=D\naws_secret_access_key = d/s+==\n[work]\naws_access_key_id = W\naws_secret_access_key = ws#1\naws_session_token = wt\n";

    #[tokio::test]
    async fn environment_keys_come_first_then_the_profile() {
        let home = Home::new("order", CONFIG, CREDENTIALS);
        let env_keys = [
            ("AWS_ACCESS_KEY_ID", "E"),
            ("AWS_SECRET_ACCESS_KEY", "es"),
            ("AWS_SESSION_TOKEN", "et"),
            ("AWS_PROFILE", "work"),
        ];
        let cases = [
            (
                &env_keys[..],
                keys("E", "es", Some("et")),
                "AWS_ACCESS_KEY_ID",
            ),
            (
                &env_keys[3..],
                keys("W", "ws#1", Some("wt")),
                "AWS profile work",
            ),
            (&[], keys("D", "d/s+==", None), "AWS profile default"),
            (
                &[("AWS_PROFILE", "tool")],
                keys("P", "ps=", Some("pt")),
                "AWS profile tool",
            ),
        ];
        for (vars, credential, source) in cases {
            let env = home.env(vars);
            assert_eq!(present(&*env).as_deref(), Some(source));
            assert_eq!(ask(&*env).await, Ok((credential, source.to_owned())));
        }
    }

    #[tokio::test]
    async fn what_is_not_supported_is_named() {
        let home = Home::new("named", CONFIG, "");
        let cases: [(&[(&str, &str)], &str); 8] = [
            (&[("AWS_PROFILE", "sso")], "SSO"),
            (&[("AWS_PROFILE", "role")], "assumed role"),
            (&[("AWS_PROFILE", "absent")], "AWS profile absent is not in"),
            (&[("AWS_PROFILE", "work")], "no aws_access_key_id"),
            (&[("AWS_PROFILE", "broken")], "failed with exit status: 3"),
            (&[("AWS_PROFILE", "chatty")], "did not print version 1"),
            (
                &[
                    ("AWS_CONFIG_FILE", "/nonexistent"),
                    ("AWS_CONTAINER_CREDENTIALS_FULL_URI", "http://x"),
                ],
                "container role",
            ),
            (
                &[("AWS_CONFIG_FILE", "/nonexistent")],
                "AWS_BEARER_TOKEN_BEDROCK",
            ),
        ];
        for (vars, expected) in cases {
            let Err(AiError::Auth { message }) = ask(&*home.env(vars)).await else {
                panic!("{vars:?} gave no auth error")
            };
            assert!(message.contains(expected), "{message}");
            assert!(!message.contains("printed-secret"), "{message}");
        }
        assert_eq!(present(&*home.env(&[("AWS_PROFILE", "sso")])), None);
    }

    #[tokio::test]
    async fn a_waiting_credential_process_can_be_cancelled() {
        let home = Home::new("cancel", CONFIG, "");
        let env = home.env(&[("AWS_PROFILE", "slow")]);
        let cancel = CancellationToken::new();
        let http = reqwest::Client::new();
        let (got, ()) = tokio::join!(credentials(&*env, &http, &cancel), async {
            tokio::time::sleep(Duration::from_millis(20)).await;
            cancel.cancel();
        });
        assert_eq!(got, Err(AiError::Aborted));
    }

    #[test]
    fn only_a_named_profile_sets_the_region() {
        let home = Home::new("region", CONFIG, CREDENTIALS);
        let region = |vars: &[(&str, &str)]| profile_region(&*home.env(vars));
        assert_eq!(
            region(&[("AWS_PROFILE", "work")]).as_deref(),
            Some("eu-west-3")
        );
        assert_eq!(region(&[]), None);
        assert_eq!(
            region(&[("AWS_PROFILE", "work"), ("AWS_REGION", "us-east-2")]),
            None
        );
    }
}
