//! Fetching a pinned file. It is held in memory, and handed on only when it is, byte for byte,
//! the file that was pinned.

use std::fmt::Write as _;
use std::time::Duration;

use theseus_lang::Phrase;

use super::File;
use super::look::Why;

/// Says nothing about who asks or what for.
const AGENT: &str = "font-installer";

/// Everything in `files`, in order, or why not.
pub(super) fn fetch(files: &[&File]) -> Result<Vec<Vec<u8>>, Why> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| Why::again(e.to_string()))?;
    let http = reqwest::Client::builder()
        .user_agent(AGENT)
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(300))
        .build()
        .map_err(|e| Why::again(e.to_string()))?;
    runtime.block_on(async {
        let mut out = Vec::new();
        for file in files {
            out.push(one(&http, file).await?);
        }
        Ok(out)
    })
}

async fn one(http: &reqwest::Client, file: &File) -> Result<Vec<u8>, Why> {
    let host = reqwest::Url::parse(file.url).ok();
    let host = host.as_ref().and_then(reqwest::Url::host_str).unwrap_or("");
    let broken = |e: reqwest::Error| {
        Why::again(match e.is_timeout() {
            true => Phrase::of(|l| l.fonts.too_long(&host)),
            false => Phrase::of(|l| l.fonts.not_reached(&host)),
        })
    };
    let mut reply = http.get(file.url).send().await.map_err(broken)?;
    if !reply.status().is_success() {
        let status = reply.status().as_u16();
        return Err(Why::again(Phrase::of(|l| {
            l.fonts.not_there(&host, &status)
        })));
    }
    let other = || Why::again(Phrase::of(|l| l.fonts.other_file));
    let mut bytes = Vec::with_capacity(file.bytes);
    while let Some(part) = reply.chunk().await.map_err(broken)? {
        bytes.extend_from_slice(&part);
        if bytes.len() > file.bytes {
            return Err(other());
        }
    }
    if bytes.len() != file.bytes || sha256(&bytes) != file.sha256 {
        return Err(other());
    }
    Ok(bytes)
}

pub(super) fn sha256(bytes: &[u8]) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
    digest.as_ref().iter().fold(String::new(), |mut hex, b| {
        let _ = write!(hex, "{b:02x}");
        hex
    })
}
