//! How a finished `run` reads to the model.

use serde_json::{Map, Value, json};

use crate::RunOutput;

/// The tool result text for `output`, a JSON object, and whether it is an error. Console output
/// past `console_limit` bytes is cut in the middle, with a note naming where the whole of it is.
pub fn render(output: &RunOutput, console_limit: usize) -> (String, bool) {
    let mut fields = Map::new();
    if let Some(reference) = &output.reference {
        fields.insert("ref".into(), json!(reference));
    }
    match &output.error {
        Some(error) => {
            fields.insert("error".into(), json!(error));
        }
        None => {
            fields.insert("value".into(), output.value.clone());
            if output.concludes {
                fields.insert("concluded".into(), json!(true));
            }
        }
    }
    if !output.exits.is_empty() {
        fields.insert("exit".into(), json!(output.exits));
    }
    if !output.console.is_empty() {
        let console = output.console.join("\n");
        fields.insert(
            "console".into(),
            json!(cut(&console, console_limit, output.reference.as_deref())),
        );
    }
    (Value::Object(fields).to_string(), output.error.is_some())
}

pub(crate) fn cut(text: &str, limit: usize, reference: Option<&str>) -> String {
    if text.len() <= limit {
        return text.to_owned();
    }
    let head = text.floor_char_boundary(limit / 2);
    let tail = text.ceil_char_boundary(text.len() - limit / 2);
    let whole = reference.map_or_else(String::new, |r| format!("; all of it is in {r}"));
    format!(
        "{}\n… {} bytes cut{whole} …\n{}",
        &text[..head],
        tail - head,
        &text[tail..]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ToolError;

    fn output(console: Vec<String>, error: Option<ToolError>) -> RunOutput {
        RunOutput {
            reference: Some("exec/7".into()),
            value: json!(42),
            console,
            error,
            exits: Vec::new(),
            concludes: false,
        }
    }

    #[test]
    fn long_console_output_keeps_both_ends_and_names_the_record() {
        let line = "x".repeat(100);
        let (text, is_error) = render(&output(vec![line.clone(), "end".into()], None), 40);
        assert!(!is_error);
        let v: Value = serde_json::from_str(&text).unwrap();
        let console = v["console"].as_str().unwrap();
        assert!(console.starts_with(&"x".repeat(20)), "{console}");
        assert!(console.ends_with("end"), "{console}");
        assert!(console.contains("all of it is in exec/7"), "{console}");
        assert_eq!(v["value"], 42);
    }

    #[test]
    fn an_error_is_data_and_carries_no_value() {
        let error = ToolError {
            name: "TypeError".into(),
            message: "boom".into(),
        };
        let (text, is_error) = render(&output(Vec::new(), Some(error)), 40);
        assert!(is_error);
        assert_eq!(
            serde_json::from_str::<Value>(&text).unwrap(),
            json!({"ref": "exec/7", "error": {"name": "TypeError", "message": "boom"}})
        );
    }
}
