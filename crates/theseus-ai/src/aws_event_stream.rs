//! `application/vnd.amazon.eventstream`: the binary framing of Bedrock's replies.
//!
//! A message is a 12-byte prelude (its length, the length of its headers, a CRC of both), headers,
//! a payload, and a CRC of everything before it. Numbers are big-endian.

use serde_json::json;

use crate::error::AiError;
use crate::http::SseEvent;

const PRELUDE: usize = 12;
const CHECKSUM: usize = 4;

#[derive(Default)]
pub(crate) struct AwsEventStream {
    buffer: Vec<u8>,
}

impl AwsEventStream {
    /// The messages completed by `chunk`: `event` is the `:event-type` header, `data` the payload.
    /// An exception comes as an event named by its `:exception-type`, and an error without a type
    /// as `error`, so what arrived before it in the same chunk is still read.
    pub(crate) fn push(&mut self, chunk: &[u8]) -> Result<Vec<SseEvent>, AiError> {
        self.buffer.extend_from_slice(chunk);
        let mut events = Vec::new();
        let mut consumed = 0;
        while let Some(length) = message_length(&self.buffer[consumed..])? {
            events.push(message(&self.buffer[consumed..consumed + length])?);
            consumed += length;
        }
        self.buffer.drain(..consumed);
        Ok(events)
    }
}

/// How long the first message is, once all of it is here.
fn message_length(buffer: &[u8]) -> Result<Option<usize>, AiError> {
    let Some(prelude) = buffer.get(..PRELUDE) else {
        return Ok(None);
    };
    // Checked before the length is believed: a damaged one could ask for gigabytes.
    if crc32(&prelude[..8]) != number(&prelude[8..]) {
        return Err(damaged("prelude checksum"));
    }
    let (total, headers) = (number(prelude) as usize, number(&prelude[4..]) as usize);
    if total < PRELUDE + CHECKSUM || headers > total - PRELUDE - CHECKSUM {
        return Err(damaged("message length"));
    }
    Ok((buffer.len() >= total).then_some(total))
}

/// Reads one whole message whose prelude has been checked.
fn message(bytes: &[u8]) -> Result<SseEvent, AiError> {
    let (signed, checksum) = bytes.split_at(bytes.len() - CHECKSUM);
    if crc32(signed) != number(checksum) {
        return Err(damaged("message checksum"));
    }
    let (headers, payload) = signed[PRELUDE..].split_at(number(&signed[4..]) as usize);
    let headers = Headers::read(headers).ok_or_else(|| damaged("message headers"))?;
    if headers.message_type == "error" {
        let message = [headers.error_code, headers.error_message].join(": ");
        return Ok(SseEvent {
            event: Some("error".into()),
            data: json!({"message": message}).to_string(),
        });
    }
    let data = std::str::from_utf8(payload).map_err(|_| damaged("message payload"))?;
    Ok(SseEvent {
        event: Some(headers.event_type)
            .filter(|name| !name.is_empty())
            .map(str::to_owned),
        data: data.to_owned(),
    })
}

/// The headers that say what a message is.
#[derive(Default)]
struct Headers<'a> {
    message_type: &'a str,
    /// The type of an event or of an exception.
    event_type: &'a str,
    error_code: &'a str,
    error_message: &'a str,
}

impl<'a> Headers<'a> {
    fn read(mut bytes: &'a [u8]) -> Option<Self> {
        let mut headers = Headers::default();
        while !bytes.is_empty() {
            let length = take(&mut bytes, 1)?[0];
            let name = take(&mut bytes, length.into())?;
            let kind = take(&mut bytes, 1)?[0];
            let length = match kind {
                0 | 1 => 0, // true, false
                2 => 1,     // byte
                3 => 2,     // short
                4 => 4,     // int
                5 | 8 => 8, // long, timestamp
                6 | 7 => {
                    // bytes, string
                    let length = take(&mut bytes, 2)?;
                    usize::from(u16::from_be_bytes([length[0], length[1]]))
                }
                9 => 16, // uuid
                _ => return None,
            };
            let value = take(&mut bytes, length)?;
            let slot = match name {
                b":message-type" => &mut headers.message_type,
                b":event-type" | b":exception-type" => &mut headers.event_type,
                b":error-code" => &mut headers.error_code,
                b":error-message" => &mut headers.error_message,
                _ => continue,
            };
            *slot = std::str::from_utf8(value).ok()?;
        }
        Some(headers)
    }
}

fn take<'a>(bytes: &mut &'a [u8], length: usize) -> Option<&'a [u8]> {
    let (head, rest) = bytes.split_at_checked(length)?;
    *bytes = rest;
    Some(head)
}

fn number(bytes: &[u8]) -> u32 {
    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn damaged(what: &str) -> AiError {
    AiError::protocol(format!("damaged event stream: bad {what}"))
}

/// The CRC-32 of zip and Ethernet.
fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0, |crc, &byte| {
        (crc >> 8) ^ CRC_TABLE[usize::from(crc as u8 ^ byte)]
    })
}

const CRC_TABLE: [u32; 256] = {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

#[cfg(test)]
mod tests {
    use super::*;

    // From the test data of aws-smithy-eventstream (smithy-rs, Apache-2.0).
    const NO_HEADERS: &str =
        "0000002400000000516356ad616e6f746865722074657374207061796c6f61648df80e65";
    const EVERY_HEADER_TYPE: &str = "000000960000007a8bb495fb0474727565000566616c736501046279746502320573686f7274034e2003696e74040007a120046c6f6e67050000000ba43b740005627974657306000a736f6d6520627974657303737472070008736f6d65207374720474696d6508000000012a05f200047575696409b79bc914de214e13b8b2bc47e85b7f0b736f6d65207061796c6f616401a05860";

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
            .collect()
    }

    /// A message with string headers.
    fn encode(headers: &[(&str, &str)], payload: &str) -> Vec<u8> {
        let mut head = Vec::new();
        for (name, value) in headers {
            head.push(name.len() as u8);
            head.extend(name.as_bytes());
            head.push(7);
            head.extend((value.len() as u16).to_be_bytes());
            head.extend(value.as_bytes());
        }
        let total = PRELUDE + head.len() + payload.len() + CHECKSUM;
        let mut out = (total as u32).to_be_bytes().to_vec();
        out.extend((head.len() as u32).to_be_bytes());
        out.extend(crc32(&out).to_be_bytes());
        out.extend(head);
        out.extend(payload.as_bytes());
        out.extend(crc32(&out).to_be_bytes());
        out
    }

    fn event(name: Option<&str>, data: &str) -> SseEvent {
        SseEvent {
            event: name.map(str::to_owned),
            data: data.into(),
        }
    }

    #[test]
    fn messages_survive_any_split() {
        let wire = [
            bytes(NO_HEADERS),
            bytes(EVERY_HEADER_TYPE),
            encode(
                &[(":message-type", "event"), (":event-type", "messageStop")],
                "{\"é\":1}",
            ),
            encode(
                &[
                    (":message-type", "exception"),
                    (":exception-type", "throttlingException"),
                ],
                "{}",
            ),
            encode(
                &[
                    (":message-type", "error"),
                    (":error-code", "InternalError"),
                    (":error-message", "oops"),
                ],
                "",
            ),
        ]
        .concat();
        let expected = [
            event(None, "another test payload"),
            event(None, "some payload"),
            event(Some("messageStop"), "{\"é\":1}"),
            event(Some("throttlingException"), "{}"),
            event(Some("error"), "{\"message\":\"InternalError: oops\"}"),
        ];
        for size in 1..=wire.len() {
            let mut decoder = AwsEventStream::default();
            let events: Vec<SseEvent> = wire
                .chunks(size)
                .flat_map(|chunk| decoder.push(chunk).unwrap())
                .collect();
            assert_eq!(events, expected, "chunks of {size}");
            assert!(decoder.buffer.is_empty());
        }
    }

    #[test]
    fn every_damaged_byte_is_caught() {
        let good = bytes(EVERY_HEADER_TYPE);
        for at in 0..good.len() {
            let mut bad = good.clone();
            bad[at] ^= 0x10;
            let got = AwsEventStream::default().push(&bad);
            assert!(matches!(got, Err(AiError::Protocol { .. })), "byte {at}");
        }
    }

    #[test]
    fn lengths_that_do_not_add_up_are_refused() {
        for (total, headers) in [(0u32, 0u32), (15, 0), (20, 5)] {
            let mut bad = [total.to_be_bytes(), headers.to_be_bytes()].concat();
            bad.extend(crc32(&bad).to_be_bytes());
            let got = AwsEventStream::default().push(&bad);
            assert!(
                matches!(got, Err(AiError::Protocol { .. })),
                "{total} {headers}"
            );
        }
    }
}
