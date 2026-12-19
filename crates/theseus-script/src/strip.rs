use std::path::Path;

use oxc::allocator::Allocator;
use oxc::codegen::Codegen;
use oxc::diagnostics::OxcDiagnostic;
use oxc::parser::{ParseOptions, Parser};
use oxc::semantic::SemanticBuilder;
use oxc::span::SourceType;
use oxc::transformer::{TransformOptions, Transformer};

use crate::ScriptError;

/// TypeScript to JavaScript by removing types; no down-levelling. The top level may `await` and
/// `return`, because the runtime runs it as the body of an async function.
pub fn strip_types(ts: &str) -> Result<String, ScriptError> {
    let allocator = Allocator::default();
    let source_type = SourceType::ts().with_module(true);
    let parsed = Parser::new(&allocator, ts, source_type)
        .with_options(ParseOptions {
            allow_return_outside_function: true,
            ..ParseOptions::default()
        })
        .parse();
    if parsed.diagnostics.has_errors() {
        return Err(syntax_error(ts, parsed.diagnostics.errors()));
    }
    let mut program = parsed.program;
    let semantic = SemanticBuilder::new().build(&program);
    let scoping = semantic.semantic.into_scoping();
    let transformed = Transformer::new(
        &allocator,
        Path::new("script.ts"),
        &TransformOptions::default(),
    )
    .build_with_scoping(scoping, &mut program);
    if transformed.diagnostics.has_errors() {
        return Err(syntax_error(ts, transformed.diagnostics.errors()));
    }
    Ok(Codegen::new().build(&program).code)
}

fn syntax_error<'a>(source: &str, errors: impl Iterator<Item = &'a OxcDiagnostic>) -> ScriptError {
    let lines: Vec<String> = errors
        .map(|d| match d.labels.first() {
            Some(label) => {
                let offset = usize::try_from(label.offset())
                    .unwrap_or(usize::MAX)
                    .min(source.len());
                let line = source[..offset].matches('\n').count() + 1;
                format!("line {line}: {}", d.message)
            }
            None => d.message.to_string(),
        })
        .collect();
    ScriptError::new("SyntaxError", lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_types_and_keeps_top_level_await_and_return() {
        let js = strip_types(
            "type T = { a: number };\ninterface I { b: string }\n\
             const x: T = { a: 1 };\nconst y = await f<number>(x as T);\nreturn y satisfies number;",
        )
        .unwrap();
        assert!(
            !js.contains("interface") && !js.contains(": T") && !js.contains("as T"),
            "{js}"
        );
        assert!(js.contains("await f(x)") && js.contains("return y"), "{js}");
    }

    #[test]
    fn syntax_errors_come_back_as_data_with_a_line() {
        let err = strip_types("const a = 1;\nconst = ;").unwrap_err();
        assert_eq!(err.name, "SyntaxError");
        assert!(err.message.starts_with("line 2:"), "{}", err.message);
    }
}
