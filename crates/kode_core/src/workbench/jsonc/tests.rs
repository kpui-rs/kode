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

/// Confirms value replacement retains comments, trailing commas, and neighboring formatting.
#[test]
fn jsonc_edit_update_preserves_comments_and_trailing_commas() {
    let source = "{\n  // retain line\n  \"theme\": \"dark\", /* retain block */\n  \"editor.fontSize\": 12,\n}";
    let updated = match update_jsonc_setting(source, "theme", "\"light\"") {
        Ok(updated) => updated,
        Err(error) => panic!("valid JSONC edit failed: {error}"),
    };
    assert!(updated.contains("// retain line"));
    assert!(updated.contains("/* retain block */"));
    assert!(updated.contains("\"editor.fontSize\": 12,"));
    assert!(updated.ends_with(",\n}"));
    let parsed = match JsoncParser.parse(&updated) {
        Ok(parsed) => parsed,
        Err(error) => panic!("edited JSONC is invalid: {error}"),
    };
    assert_eq!(
        parsed.get("theme").and_then(JsonValue::as_str),
        Some("light")
    );
}

/// Confirms insertion keeps existing trivia and produces a parseable trailing-comma object.
#[test]
fn jsonc_edit_insert_preserves_comments_and_trailing_commas() {
    let source = "{\n  // retain line\n  \"theme\": \"dark\", /* retain block */\n}";
    let updated = match update_jsonc_setting(source, "terminal.confirmClose", "\"running\"") {
        Ok(updated) => updated,
        Err(error) => panic!("valid JSONC insertion failed: {error}"),
    };
    assert!(updated.contains("// retain line"));
    assert!(updated.contains("/* retain block */"));
    assert!(updated.contains("\"terminal.confirmClose\": \"running\","));
    assert_eq!(
        updated,
        "{\n  // retain line\n  \"theme\": \"dark\", /* retain block */\n  \"terminal.confirmClose\": \"running\",\n}"
    );
    let parsed = match JsoncParser.parse(&updated) {
        Ok(parsed) => parsed,
        Err(error) => panic!("inserted JSONC is invalid: {error}"),
    };
    assert_eq!(
        parsed
            .get("terminal.confirmClose")
            .and_then(JsonValue::as_str),
        Some("running")
    );
}

/// Confirms malformed input reports its original location and cannot replace a snapshot.
#[test]
fn jsonc_edit_failure_preserves_previous_snapshot_and_location() {
    let previous = String::from("{\"theme\":\"dark\"}");
    let invalid = "{\n  \"theme\": \"dark\",\n  \"editor.fontSize\": @\n}";
    let error = match update_jsonc_setting(invalid, "theme", "\"light\"") {
        Ok(_) => panic!("malformed JSONC was edited"),
        Err(error) => error,
    };
    assert_eq!((error.line(), error.column()), (3, 22));
    let mut snapshot = previous.clone();
    if let Ok(candidate) = update_jsonc_setting(invalid, "theme", "\"light\"") {
        snapshot = candidate;
    }
    assert_eq!(snapshot, previous);
}

/// Confirms empty objects receive a clean top-level property without reformatting other input.
#[test]
fn jsonc_edit_inserts_into_empty_object() {
    let updated = match update_jsonc_setting("{}", "editor.fontSize", "14") {
        Ok(updated) => updated,
        Err(error) => panic!("empty object edit failed: {error}"),
    };
    assert_eq!(updated, "{\"editor.fontSize\": 14}");
}

/// Confirms insertion without a trailing comma remains valid when a line comment follows.
#[test]
fn jsonc_edit_insert_handles_line_comment_without_trailing_comma() {
    let source = "{\n  \"theme\": \"dark\" // keep\n}";
    let updated = match update_jsonc_setting(source, "editor.fontSize", "14") {
        Ok(updated) => updated,
        Err(error) => panic!("commented insertion failed: {error}"),
    };
    assert!(updated.contains("// keep"));
    assert_eq!(
        updated,
        "{\n  \"theme\": \"dark\", // keep\n  \"editor.fontSize\": 14\n}"
    );
    assert!(JsoncParser.parse(&updated).is_ok());
}

/// Confirms nested containers and their internal comments are outside the replaced span.
#[test]
fn jsonc_edit_update_skips_nested_containers_and_comments() {
    let source = r#"{
        "editor": {"fontSize": 12, /* inner */ "values": [1, 2,]},
        "theme": "dark",
    }"#;
    let updated = match update_jsonc_setting(source, "theme", "\"light\"") {
        Ok(updated) => updated,
        Err(error) => panic!("nested update failed: {error}"),
    };
    assert!(updated.contains("\"editor\": {\"fontSize\": 12, /* inner */ \"values\": [1, 2,]}"));
    assert!(JsoncParser.parse(&updated).is_ok());
}

/// Confirms invalid replacement literals retain their own exact source coordinates.
#[test]
fn jsonc_edit_invalid_literal_reports_literal_location() {
    let error = match update_jsonc_setting("{}", "theme", "\n @") {
        Ok(_) => panic!("invalid literal was accepted"),
        Err(error) => error,
    };
    assert_eq!((error.line(), error.column()), (2, 2));
}

/// Confirms a replacement comment cannot swallow the following setting.
#[test]
fn jsonc_edit_rejects_trailing_comment_without_dropping_neighbor() {
    let source = "{\"a\":1,\"b\":2\n}";
    let error = match update_jsonc_setting(source, "a", "3 // keep") {
        Ok(_) => panic!("commented replacement was accepted"),
        Err(error) => error,
    };
    assert_eq!(error.kind(), JsoncErrorKind::UnexpectedToken);
    let parsed = match JsoncParser.parse(source) {
        Ok(parsed) => parsed,
        Err(error) => panic!("valid source fixture failed: {error}"),
    };
    assert_eq!(parsed.get("b").and_then(JsonValue::as_i64), Some(2));
}

/// Confirms strict replacements reject JSONC extensions but not markers inside strings.
#[test]
fn jsonc_edit_replacement_is_pure_json() {
    for literal in [
        "/* keep */ 3",
        "3 /* keep */",
        "3 true",
        "[1,]",
        r#"{"nested":1,}"#,
    ] {
        assert!(
            update_jsonc_setting("{\"a\":1,\"b\":2}", "a", literal).is_err(),
            "JSONC replacement was accepted: {literal}"
        );
    }
    let updated =
        match update_jsonc_setting("{\"a\":1,\"b\":2}", "a", "\"3 // keep /* literal */\"") {
            Ok(updated) => updated,
            Err(error) => panic!("pure JSON string was rejected: {error}"),
        };
    let parsed = match JsoncParser.parse(&updated) {
        Ok(parsed) => parsed,
        Err(error) => panic!("edited JSONC is invalid: {error}"),
    };
    assert_eq!(
        parsed.get("a").and_then(JsonValue::as_str),
        Some("3 // keep /* literal */")
    );
    assert_eq!(parsed.get("b").and_then(JsonValue::as_i64), Some(2));
}
