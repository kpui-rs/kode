// @author kongweiguang
#![deny(unsafe_code)]

//! JSONC parser conformance tests for syntax, coordinates, and hard limits.

use super::*;

/// Confirms comments, trailing commas, UTF-8, escaped scalars, and surrogate pairs.
#[test]
fn jsonc_comments_trailing_commas_and_escapes_parse() {
    let parsed = JsoncParser.parse(
        r#"{
            // line comment
            "text": "snowman \u2603 and face \uD83D\uDE03",
            /* block comment */ "values": [1, 2,],
        }"#,
    );
    let value = match parsed {
        Ok(value) => value,
        Err(error) => panic!("unexpected JSONC error: {error}"),
    };
    assert_eq!(
        value.get("text").and_then(JsonValue::as_str),
        Some("snowman ☃ and face 😃")
    );
    assert_eq!(
        value
            .get("values")
            .and_then(JsonValue::as_array)
            .map(<[JsonValue]>::len),
        Some(2)
    );
}

/// Confirms malformed syntax points at the offending Unicode scalar column.
#[test]
fn jsonc_malformed_syntax_reports_exact_line_and_column() {
    let error = match JsoncParser.parse("{\n  \"a\": 1,\n  \"b\": @\n}") {
        Ok(_) => panic!("malformed source was accepted"),
        Err(error) => error,
    };
    assert_eq!(error.kind(), JsoncErrorKind::UnexpectedToken);
    assert_eq!((error.line(), error.column()), (3, 8));
}

/// Confirms the parser accepts depth 64 and rejects depth 65.
#[test]
fn jsonc_depth_limit_is_enforced() {
    let accepted = format!("{}0{}", "[".repeat(64), "]".repeat(64));
    assert!(JsoncParser.parse(&accepted).is_ok());
    let rejected = format!("{}0{}", "[".repeat(65), "]".repeat(65));
    let error = match JsoncParser.parse(&rejected) {
        Ok(_) => panic!("over-nested source was accepted"),
        Err(error) => error,
    };
    assert_eq!(error.kind(), JsoncErrorKind::DepthLimitExceeded);
}

/// Confirms the byte cap is checked before parsing or allocating the syntax tree.
#[test]
fn jsonc_input_size_limit_is_enforced() {
    let source = format!("\"{}\"", "x".repeat(MAX_JSONC_BYTES));
    let error = match JsoncParser.parse(&source) {
        Ok(_) => panic!("oversized source was accepted"),
        Err(error) => error,
    };
    assert_eq!(error.kind(), JsoncErrorKind::InputTooLarge);
    assert_eq!((error.line(), error.column()), (1, 1));
}
