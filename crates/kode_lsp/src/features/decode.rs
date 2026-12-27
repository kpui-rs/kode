// @author kongweiguang
#![deny(unsafe_code)]

//! Validated decoding for completion, hover, navigation, actions, and tokens.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;

use crate::error::LspError;
use crate::position::PositionCodec;

use super::edit::{WorkspaceEdit, parse_context_range};
use super::position::decode_range;
use super::types::{
    CodeAction, CompletionItem, CompletionTextEdit, HoverContent, HoverMarkupKind, HoverResult,
    LocationLink, LspCommand, SemanticToken, SemanticTokensOverlay, TextEdit, position_after,
};

/// Decodes the array or completion-list object response into typed items.
pub(crate) fn completion_items(
    value: &Value,
    text: &str,
    codec: PositionCodec,
) -> Result<Vec<CompletionItem>, LspError> {
    let values = if value.is_null() {
        &[][..]
    } else if let Some(items) = value.as_array() {
        items.as_slice()
    } else {
        value
            .get("items")
            .and_then(Value::as_array)
            .ok_or_else(|| LspError::Protocol("completion result items must be an array".into()))?
            .as_slice()
    };
    values
        .iter()
        .map(|item| completion_item(item, text, codec))
        .collect()
}

/// Decodes completion metadata and its optional UTF-8 text edit.
fn completion_item(
    value: &Value,
    text: &str,
    codec: PositionCodec,
) -> Result<CompletionItem, LspError> {
    let label = required_string(value, "label")?.to_owned();
    let kind = match value.get("kind") {
        Some(kind) => Some(u32_value(kind, "completion kind")?),
        None => None,
    };
    let detail = optional_string(value, "detail")?;
    let insert_text = optional_string(value, "insertText")?;
    let text_edit = value
        .get("textEdit")
        .map(|edit| completion_text_edit(edit, text, codec))
        .transpose()?;
    Ok(CompletionItem {
        label,
        kind,
        detail,
        insert_text,
        text_edit,
    })
}

/// Parses both standard `TextEdit` and `InsertReplaceEdit` response shapes.
fn completion_text_edit(
    value: &Value,
    text: &str,
    codec: PositionCodec,
) -> Result<CompletionTextEdit, LspError> {
    let new_text = required_string(value, "newText")?.to_owned();
    if let Some(range) = value.get("range") {
        return Ok(CompletionTextEdit {
            range: Some(decode_range(range, text, codec)?),
            insert_range: None,
            replace_range: None,
            new_text,
        });
    }
    let insert = value
        .get("insert")
        .ok_or_else(|| LspError::Protocol("completion insert range is missing".into()))?;
    let replace = value
        .get("replace")
        .ok_or_else(|| LspError::Protocol("completion replace range is missing".into()))?;
    let insert_range = decode_range(insert, text, codec)?;
    let replace_range = decode_range(replace, text, codec)?;
    if position_after(replace_range.start(), insert_range.start())
        || position_after(insert_range.end(), replace_range.end())
    {
        return Err(LspError::Protocol(
            "completion insert range must be contained by replace range".into(),
        ));
    }
    Ok(CompletionTextEdit {
        range: None,
        insert_range: Some(insert_range),
        replace_range: Some(replace_range),
        new_text,
    })
}

/// Decodes hover markup variants and an optional converted UTF-8 range.
pub(crate) fn hover_result(
    value: &Value,
    text: &str,
    codec: PositionCodec,
) -> Result<HoverResult, LspError> {
    if value.is_null() {
        return Ok(HoverResult {
            contents: Vec::new(),
            range: None,
        });
    }
    let raw_contents = value
        .get("contents")
        .ok_or_else(|| LspError::Protocol("hover contents are missing".into()))?;
    let contents = match raw_contents {
        Value::String(value) => vec![plain_content(value.clone())],
        Value::Array(items) => items
            .iter()
            .map(parse_hover_content)
            .collect::<Result<Vec<_>, _>>()?,
        Value::Object(_) => vec![parse_hover_content(raw_contents)?],
        _ => {
            return Err(LspError::Protocol(
                "hover contents have an invalid shape".into(),
            ));
        }
    };
    let range = value
        .get("range")
        .map(|range| decode_range(range, text, codec))
        .transpose()?;
    Ok(HoverResult { contents, range })
}

/// Converts one standard location or location link into UTF-8 ranges.
pub(crate) fn locations(
    value: &Value,
    sources: &HashMap<String, Arc<str>>,
    origin_source: &str,
    codec: PositionCodec,
) -> Result<Vec<LocationLink>, LspError> {
    if value.is_null() {
        return Ok(Vec::new());
    }
    let values = value
        .as_array()
        .map_or_else(|| vec![value], |items| items.iter().collect());
    values
        .into_iter()
        .map(|item| location_link(item, sources, origin_source, codec))
        .collect()
}

/// Decodes a location or `LocationLink` against the target document source snapshot.
fn location_link(
    value: &Value,
    sources: &HashMap<String, Arc<str>>,
    origin_source: &str,
    codec: PositionCodec,
) -> Result<LocationLink, LspError> {
    if let Some(target_uri) = value.get("targetUri").and_then(Value::as_str) {
        let text = source_for(sources, target_uri)?;
        let target_range = parse_context_range(required(value, "targetRange")?, &text, codec)?;
        let target_selection_range =
            parse_context_range(required(value, "targetSelectionRange")?, &text, codec)?;
        let origin_selection_range = value
            .get("originSelectionRange")
            .map(|range| parse_context_range(range, origin_source, codec))
            .transpose()?;
        return Ok(LocationLink {
            origin_selection_range,
            target_uri: target_uri.to_owned(),
            target_range,
            target_selection_range,
        });
    }
    let uri = required_string(value, "uri")?;
    let text = source_for(sources, uri)?;
    let range = parse_context_range(required(value, "range")?, &text, codec)?;
    Ok(LocationLink {
        origin_selection_range: None,
        target_uri: uri.to_owned(),
        target_range: range,
        target_selection_range: parse_context_range(required(value, "range")?, &text, codec)?,
    })
}

/// Decodes action arrays, including servers that return a bare Command object.
pub(crate) fn code_actions(
    value: &Value,
    sources: &HashMap<String, Arc<str>>,
    codec: PositionCodec,
) -> Result<Vec<CodeAction>, LspError> {
    if value.is_null() {
        return Ok(Vec::new());
    }
    let values = value
        .as_array()
        .ok_or_else(|| LspError::Protocol("codeAction result must be an array or null".into()))?;
    values
        .iter()
        .map(|action| code_action(action, sources, codec))
        .collect()
}

/// Parses an action and its optional edit or command.
fn code_action(
    value: &Value,
    sources: &HashMap<String, Arc<str>>,
    codec: PositionCodec,
) -> Result<CodeAction, LspError> {
    let command_only = value.get("command").is_some_and(Value::is_string);
    let command = if command_only {
        Some(parse_command(value)?)
    } else {
        value.get("command").map(parse_command).transpose()?
    };
    let title = match value.get("title").and_then(Value::as_str) {
        Some(title) => title.to_owned(),
        None if command_only => command
            .as_ref()
            .map(|command| command.title().to_owned())
            .ok_or_else(|| LspError::Protocol("command title is missing".into()))?,
        None => {
            return Err(LspError::Protocol(
                "code action title must be a string".into(),
            ));
        }
    };
    let kind = optional_string(value, "kind")?;
    let edit = value
        .get("edit")
        .map(|edit| WorkspaceEdit::from_value(edit, sources, codec))
        .transpose()?;
    Ok(CodeAction {
        title,
        kind,
        edit,
        command,
    })
}

/// Decodes LSP delta-encoded token tuples and converts spans to UTF-8 byte columns.
pub(crate) fn semantic_tokens(
    value: &Value,
    text: &str,
    codec: PositionCodec,
) -> Result<SemanticTokensOverlay, LspError> {
    if value.is_null() {
        return Ok(SemanticTokensOverlay {
            tokens: Vec::new(),
            result_id: None,
        });
    }
    let data = value
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| LspError::Protocol("semantic token data must be an array".into()))?;
    if data.len() % 5 != 0 {
        return Err(LspError::Protocol(
            "semantic token data length must be a multiple of five".into(),
        ));
    }
    let mut tokens = Vec::with_capacity(data.len() / 5);
    let mut previous_line = 0_u32;
    let mut previous_start = 0_u32;
    for tuple in data.chunks_exact(5) {
        let delta_line = u32_value(&tuple[0], "semantic token line delta")?;
        let delta_start = u32_value(&tuple[1], "semantic token start delta")?;
        let length = u32_value(&tuple[2], "semantic token length")?;
        let token_type = u32_value(&tuple[3], "semantic token type")?;
        let modifiers = u32_value(&tuple[4], "semantic token modifiers")?;
        if length == 0 {
            return Err(LspError::Protocol(
                "semantic token length must be nonzero".into(),
            ));
        }
        let line = previous_line
            .checked_add(delta_line)
            .ok_or_else(|| LspError::Protocol("semantic token line overflow".into()))?;
        let start = if delta_line == 0 {
            previous_start
                .checked_add(delta_start)
                .ok_or_else(|| LspError::Protocol("semantic token start overflow".into()))?
        } else {
            delta_start
        };
        let end = start
            .checked_add(length)
            .ok_or_else(|| LspError::Protocol("semantic token end overflow".into()))?;
        let line = usize::try_from(line)
            .map_err(|_| LspError::Protocol("semantic token line exceeds host range".into()))?;
        let start_column = usize::try_from(start)
            .map_err(|_| LspError::Protocol("semantic token start exceeds host range".into()))?;
        let end_column = usize::try_from(end)
            .map_err(|_| LspError::Protocol("semantic token end exceeds host range".into()))?;
        let utf8_start = codec.to_utf8_column(text, line, start_column)?;
        let utf8_end = codec.to_utf8_column(text, line, end_column)?;
        tokens.push(SemanticToken {
            line,
            start: utf8_start,
            length: utf8_end - utf8_start,
            token_type,
            modifiers,
        });
        previous_line = u32::try_from(line)
            .map_err(|_| LspError::Protocol("semantic token line exceeds wire range".into()))?;
        previous_start = start;
    }
    let result_id = match value.get("resultId") {
        Some(result) => Some(
            result
                .as_str()
                .ok_or_else(|| LspError::Protocol("semantic resultId must be a string".into()))?
                .to_owned(),
        ),
        None => None,
    };
    Ok(SemanticTokensOverlay { tokens, result_id })
}

/// Decodes a formatting response into sorted non-overlapping UTF-8 edits.
pub(crate) fn text_edits(
    value: &Value,
    text: &str,
    codec: PositionCodec,
) -> Result<Vec<TextEdit>, LspError> {
    let values = value
        .as_array()
        .ok_or_else(|| LspError::Protocol("formatting result must be an array".into()))?;
    let edits = values
        .iter()
        .map(|item| {
            let range = decode_range(required(item, "range")?, text, codec)?;
            let new_text = required_string(item, "newText")?;
            Ok(TextEdit::new(range, new_text))
        })
        .collect::<Result<Vec<_>, LspError>>()?;
    let _ = super::position::apply_text_edits(text, &edits)?;
    Ok(edits)
}

/// Converts one hover content representation into a typed display block.
fn parse_hover_content(value: &Value) -> Result<HoverContent, LspError> {
    if let Some(text) = value.as_str() {
        return Ok(plain_content(text.to_owned()));
    }
    let text = required_string(value, "value")?.to_owned();
    if let Some(kind) = value.get("kind") {
        let kind = match kind.as_str() {
            Some("markdown") => HoverMarkupKind::Markdown,
            Some("plaintext") => HoverMarkupKind::PlainText,
            Some(other) => {
                return Err(LspError::Protocol(format!(
                    "unsupported hover markup kind {other}"
                )));
            }
            None => {
                return Err(LspError::Protocol(
                    "hover markup kind must be a string".into(),
                ));
            }
        };
        return Ok(HoverContent {
            kind,
            language: None,
            value: text,
        });
    }
    let language = optional_string(value, "language")?;
    if language.is_some() {
        Ok(HoverContent {
            kind: HoverMarkupKind::Code,
            language,
            value: text,
        })
    } else {
        Ok(plain_content(text))
    }
}

/// Builds a plaintext hover block for string-only server representations.
fn plain_content(value: String) -> HoverContent {
    HoverContent {
        kind: HoverMarkupKind::PlainText,
        language: None,
        value,
    }
}

/// Parses one command object with optional opaque JSON arguments.
fn parse_command(value: &Value) -> Result<LspCommand, LspError> {
    let arguments = match value.get("arguments") {
        Some(arguments) => arguments
            .as_array()
            .ok_or_else(|| LspError::Protocol("command arguments must be an array".into()))?
            .clone(),
        None => Vec::new(),
    };
    Ok(LspCommand {
        title: required_string(value, "title")?.to_owned(),
        command: required_string(value, "command")?.to_owned(),
        arguments,
    })
}

/// Looks up one source snapshot needed to convert a server range.
fn source_for<'a>(sources: &'a HashMap<String, Arc<str>>, uri: &str) -> Result<Cow<'a, str>, LspError> {
    if let Some(found) = sources.get(uri) {
        return Ok(Cow::Borrowed(found.as_ref()));
    }
    let canonical = crate::codec::canonicalize_file_uri(uri);
    if let Some(found) = sources.get(&canonical) {
        return Ok(Cow::Borrowed(found.as_ref()));
    }
    if let Some((_, found)) = sources.iter().find(|(key, _)| crate::codec::canonicalize_file_uri(key) == canonical) {
        return Ok(Cow::Borrowed(found.as_ref()));
    }
    super::target_source::load_target_source(uri).map(Cow::Owned)
}

/// Returns a required object property.
fn required<'a>(value: &'a Value, name: &str) -> Result<&'a Value, LspError> {
    value
        .as_object()
        .and_then(|object| object.get(name))
        .ok_or_else(|| LspError::Protocol(format!("{name} is missing")))
}

/// Returns a required string property.
fn required_string<'a>(value: &'a Value, name: &str) -> Result<&'a str, LspError> {
    required(value, name)?
        .as_str()
        .ok_or_else(|| LspError::Protocol(format!("{name} must be a string")))
}

/// Returns an optional string property and rejects all other JSON value kinds.
fn optional_string(value: &Value, name: &str) -> Result<Option<String>, LspError> {
    match value.get(name) {
        Some(value) => value
            .as_str()
            .map(|text| Some(text.to_owned()))
            .ok_or_else(|| LspError::Protocol(format!("{name} must be a string"))),
        None => Ok(None),
    }
}

/// Converts one unsigned JSON integer to a checked 32-bit protocol value.
fn u32_value(value: &Value, label: &str) -> Result<u32, LspError> {
    value
        .as_u64()
        .and_then(|number| u32::try_from(number).ok())
        .ok_or_else(|| LspError::Protocol(format!("{label} must fit an unsigned 32-bit integer")))
}
