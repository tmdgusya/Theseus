//! Small JSON helpers: best-effort parsing of streamed tool arguments, and object merging.

use serde_json::{Map, Value};

/// Parses JSON that may be cut off mid-stream. Closes an open string and open containers;
/// if that does not parse, drops back to the last complete member. Never fails: the floor
/// is `{}`.
pub(crate) fn parse_partial(raw: &str) -> Value {
    if raw.trim().is_empty() {
        return Value::Object(Map::new());
    }
    if let Ok(value) = serde_json::from_str(raw) {
        return value;
    }
    let mut closers: Vec<u8> = Vec::new();
    let mut in_string = false;
    let mut escaped = false;
    let mut cuts: Vec<(usize, Vec<u8>)> = Vec::new();
    for (i, byte) in raw.bytes().enumerate() {
        if in_string {
            match byte {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'{' => closers.push(b'}'),
            b'[' => closers.push(b']'),
            b'}' | b']' => {
                closers.pop();
            }
            b',' => cuts.push((i, closers.clone())),
            _ => {}
        }
    }
    let mut head = raw.to_owned();
    if in_string {
        if escaped {
            head.pop();
        }
        head.push('"');
    }
    if let Some(value) = close(&head, &closers) {
        return value;
    }
    cuts.into_iter()
        .rev()
        .find_map(|(at, closers)| close(&raw[..at], &closers))
        .unwrap_or_else(|| Value::Object(Map::new()))
}

fn close(head: &str, closers: &[u8]) -> Option<Value> {
    let mut text = head.trim_end().trim_end_matches(',').to_owned();
    text.extend(closers.iter().rev().map(|&byte| byte as char));
    serde_json::from_str(&text).ok()
}

/// Merges `overlay` into `base`: objects merge key by key, anything else replaces.
pub(crate) fn deep_merge(base: &mut Value, overlay: &Value) {
    match (base, overlay) {
        (Value::Object(base), Value::Object(overlay)) => {
            for (key, value) in overlay {
                match base.get_mut(key) {
                    Some(slot) => deep_merge(slot, value),
                    None => {
                        base.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        (base, overlay) => *base = overlay.clone(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn partial_arguments_grow_with_the_stream() {
        let full = r#"{"code": "let x = \"a\";\nx", "n": [1, 2]}"#;
        let cases = [
            ("", json!({})),
            ("{", json!({})),
            (r#"{"co"#, json!({})),
            (r#"{"code":"#, json!({})),
            (r#"{"code": "let"#, json!({"code": "let"})),
            (r#"{"code": "let x = \"#, json!({"code": "let x = "})),
            (r##"{"code": "let x = \""##, json!({"code": "let x = \""})),
            (
                r#"{"code": "let x = \"a\";\nx", "#,
                json!({"code": "let x = \"a\";\nx"}),
            ),
            (
                r#"{"code": "let x = \"a\";\nx", "n": [1, 2"#,
                json!({"code": "let x = \"a\";\nx", "n": [1, 2]}),
            ),
            (full, json!({"code": "let x = \"a\";\nx", "n": [1, 2]})),
        ];
        for (raw, expected) in cases {
            assert_eq!(parse_partial(raw), expected, "input: {raw}");
        }
    }

    #[test]
    fn merge_keeps_unrelated_keys() {
        let mut base = json!({"thinking": {"type": "adaptive"}, "model": "m"});
        deep_merge(
            &mut base,
            &json!({"thinking": {"display": "summarized"}, "speed": "fast"}),
        );
        assert_eq!(
            base,
            json!({"thinking": {"type": "adaptive", "display": "summarized"}, "model": "m", "speed": "fast"})
        );
    }
}
