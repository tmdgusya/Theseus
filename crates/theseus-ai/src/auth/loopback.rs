//! Where a browser brings an authorization code back to: a server on this machine that waits for
//! one redirect, or the address the user pastes when the browser runs elsewhere.

use std::time::Duration;

use futures_util::StreamExt;
use futures_util::stream::FuturesUnordered;
use reqwest::Url;
use theseus_lang::Phrase;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::error::AiError;

/// Browsers open connections they may never use.
const REQUEST_LIMIT: Duration = Duration::from_secs(30);
const MAX_REQUEST: usize = 16 * 1024;

pub(super) struct Loopback {
    listener: TcpListener,
    path: String,
}

/// The browser that brought the code, still waiting for its page.
pub(super) struct Browser(TcpStream);

impl Loopback {
    /// Listens on the first of `ports` that is free (0: any). `None`: all are taken.
    pub(super) async fn start(ports: &[u16], path: &str) -> Option<Loopback> {
        for port in ports {
            if let Ok(listener) = TcpListener::bind(("127.0.0.1", *port)).await {
                return Some(Loopback {
                    listener,
                    path: path.to_owned(),
                });
            }
        }
        None
    }

    pub(super) fn port(&self) -> Option<u16> {
        self.listener
            .local_addr()
            .ok()
            .map(|address| address.port())
    }

    /// Waits for the redirect that carries `state`. Any other request is turned away.
    pub(super) async fn code(&self, state: Option<&str>) -> Result<(String, Browser), AiError> {
        let mut requests = FuturesUnordered::new();
        loop {
            let (target, mut browser) = tokio::select! {
                accepted = self.listener.accept() => {
                    let (socket, _) = accepted.map_err(|e| AiError::Transport {
                        message: format!("waiting for the browser: {e}"),
                    })?;
                    requests.push(tokio::time::timeout(REQUEST_LIMIT, request(socket)));
                    continue;
                }
                Some(read) = requests.next() => match read {
                    Ok(Some(request)) => request,
                    _ => continue,
                },
            };
            let url = Url::parse(&format!("http://localhost{target}"));
            let Some(url) = url.ok().filter(|url| url.path() == self.path) else {
                browser.page(404, "There is nothing here.").await;
                continue;
            };
            let answer = Answer::of(&url);
            if state.is_some() && answer.state.as_deref() != state {
                browser
                    .page(400, "This is not the sign-in Theseus is waiting for.")
                    .await;
                continue;
            }
            match answer.code() {
                Ok(Some(code)) => return Ok((code, browser)),
                Ok(None) => browser.page(400, "The code is missing.").await,
                Err(error) => {
                    browser.done(false).await;
                    return Err(error);
                }
            }
        }
    }
}

/// The target of a GET, and whom to answer.
async fn request(mut socket: TcpStream) -> Option<(String, Browser)> {
    let mut head = Vec::new();
    let mut chunk = [0u8; 2048];
    while !head.windows(4).any(|window| window == b"\r\n\r\n") {
        let n = socket.read(&mut chunk).await.ok()?;
        if n == 0 || head.len() + n > MAX_REQUEST {
            return None;
        }
        head.extend_from_slice(&chunk[..n]);
    }
    let head = String::from_utf8_lossy(&head);
    let target = head.strip_prefix("GET ")?.split(' ').next()?.to_owned();
    Some((target, Browser(socket)))
}

impl Browser {
    /// The last page: how the sign-in ended. Details stay in the terminal.
    pub(super) async fn done(&mut self, signed_in: bool) {
        if signed_in {
            self.page(200, "Signed in. You may close this page.").await;
        } else {
            self.page(502, "The sign-in failed. Theseus says why.")
                .await;
        }
    }

    async fn page(&mut self, status: u16, text: &str) {
        let html =
            format!("<!doctype html><meta charset=utf-8><title>Theseus</title><p>{text}</p>");
        let reply = format!(
            "HTTP/1.1 {status} Theseus\r\ncontent-type: text/html; charset=utf-8\r\ncache-control: no-store\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{html}",
            html.len()
        );
        // A browser that has gone away changes nothing about the sign-in.
        let _ = self.0.write_all(reply.as_bytes()).await;
        let _ = self.0.shutdown().await;
    }
}

#[derive(Default)]
struct Answer {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

impl Answer {
    fn of(url: &Url) -> Answer {
        let mut answer = Answer::default();
        let mut described = false;
        for (name, value) in url.query_pairs() {
            let value = Some(value.into_owned()).filter(|value| !value.is_empty());
            match &*name {
                "code" => answer.code = value,
                "state" => answer.state = value,
                "error_description" => (answer.error, described) = (value, true),
                "error" if !described => answer.error = value,
                _ => {}
            }
        }
        answer
    }

    fn code(self) -> Result<Option<String>, AiError> {
        match self.error {
            Some(error) => Err(AiError::Auth {
                message: Phrase::of(|l| {
                    l.sign.turned_down(
                        &error
                            .chars()
                            .filter(|c| !c.is_control())
                            .take(300)
                            .collect::<String>(),
                    )
                }),
            }),
            None => Ok(self.code),
        }
    }
}

/// The code in what the user pasted: the address the browser ended on, its query, `code#state`,
/// or, where the provider shows one (`bare`), the code alone.
pub(super) fn pasted(text: &str, state: Option<&str>, bare: bool) -> Result<String, AiError> {
    let refuse = |message: Phrase| AiError::Auth { message };
    let text = text.trim();
    let answer = if let Ok(url) = Url::parse(text) {
        Answer::of(&url)
    } else if text.contains("code=") {
        let query = format!("http://localhost/?{}", text.trim_start_matches('?'));
        Url::parse(&query).map_or_else(|_| Answer::default(), |url| Answer::of(&url))
    } else {
        let (code, state) = match text.split_once('#') {
            Some((code, state)) => (code, Some(state.to_owned())),
            None => (text, None),
        };
        Answer {
            code: Some(code.to_owned()).filter(|code| !code.is_empty()),
            state,
            error: None,
        }
    };
    match (state, answer.state.as_deref()) {
        (Some(expected), Some(got)) if expected != got => {
            return Err(refuse(Phrase::of(|l| l.sign.other_sign_in)));
        }
        (Some(_), None) if !bare => {
            return Err(refuse(Phrase::of(|l| l.sign.full_address)));
        }
        _ => {}
    }
    answer
        .code()?
        .ok_or_else(|| refuse(Phrase::of(|l| l.sign.holds_no_code)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pasted_text_yields_the_code_of_this_sign_in_only() {
        let state = Some("s1");
        for text in [
            " http://localhost:1/cb?code=a%2Fb&state=s1 ",
            "code=a%2Fb&state=s1",
            "a/b#s1",
        ] {
            assert_eq!(pasted(text, state, false).unwrap(), "a/b", "{text}");
        }
        assert_eq!(pasted("a/b", state, true).unwrap(), "a/b");
        for text in [
            "http://localhost:1/cb?code=a&state=s2",
            "http://localhost:1/cb?error=access_denied&state=s1",
            "a#s2",
            "a",
            "",
        ] {
            assert!(pasted(text, state, false).is_err(), "{text}");
        }
        assert!(pasted("a#s2", state, true).is_err());
        assert!(pasted("", state, true).is_err());
    }
}
