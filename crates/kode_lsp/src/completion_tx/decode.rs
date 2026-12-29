// @author kongweiguang
#![deny(unsafe_code)]

//! JSON decoding for transactional completion items retaining full LSP metadata.

use serde_json::Value;

use crate::error::LspError;
use crate::features::decode::{
    optional_command, optional_documentation, optional_tags,
};
use crate::features::position::decode_range;
use crate::features::TextEdit;
use crate::position::PositionCodec;

use super::CompletionEditItem;

/// Decodes LSP completion responses while retaining `additionalTextEdits` for atomic commit.
pub fn decode_completion_edit_items(
    value: &Value,
    source: &str,
    codec: PositionCodec,
) -> Result<Vec<CompletionEditItem>, LspError> {
    decode_completion_edit_list(value, source, codec).map(|(_incomplete, items)| items)
}

/// Decodes an LSP completion response as `(is_incomplete, items)`.
pub fn decode_completion_edit_list(
    value: &Value,
    source: &str,
    codec: PositionCodec,
) -> Result<(bool, Vec<CompletionEditItem>), LspError> {
    let (is_incomplete, values) = if value.is_null() {
        (false, &[][..])
    } else if let Some(items) = value.as_array() {
        (false, items.as_slice())
    } else {
        let incomplete = value
            .get("isIncomplete")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let items = value
            .get("items")
            .and_then(Value::as_array)
            .ok_or_else(|| LspError::Protocol("completion result items must be an array".into()))?
            .as_slice();
        (incomplete, items)
    };

    let decoded = values
        .iter()
        .map(|raw| decode_one_item(raw, source, codec))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((is_incomplete, decoded))
}

/// Decodes one JSON completion object including rich metadata and `additionalTextEdits`.
fn decode_one_item(
    value: &Value,
    source: &str,
    codec: PositionCodec,
) -> Result<CompletionEditItem, LspError> {
    let label = value
        .get("label")
        .and_then(Value::as_str)
        .ok_or_else(|| LspError::Protocol("completion label must be a string".into()))?
        .to_owned();
    let kind = optional_u32(value, "kind", "completion kind")?;
    let detail = optional_str(value, "detail", "completion detail")?;
    let documentation = optional_documentation(value)?;
    let sort_text = optional_str(value, "sortText", "completion sortText")?;
    let filter_text = optional_str(value, "filterText", "completion filterText")?;
    let preselect = value
        .get("preselect")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let tags = optional_tags(value)?;
    let deprecated = value
        .get("deprecated")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || tags.contains(&1);
    let insert_text = optional_str(value, "insertText", "completion insertText")?;
    let insert_text_format =
        optional_u32(value, "insertTextFormat", "completion insertTextFormat")?;
    let command = optional_command(value)?;

    let (primary_edit, insert_replace) = decode_primary_edit(value, source, codec)?;
    let additional_edits = decode_additional_edits(value, source, codec)?;

    Ok(CompletionEditItem {
        label,
        kind,
        detail,
        documentation,
        sort_text,
        filter_text,
        preselect,
        deprecated,
        tags,
        primary_edit,
        insert_replace,
        additional_edits,
        insert_text,
        insert_text_format,
        command,
        raw_item: value.clone(),
        fallback_range: None,
    })
}

type InsertReplaceTriple = (crate::features::Utf8Range, crate::features::Utf8Range, String);

fn decode_primary_edit(
    value: &Value,
    source: &str,
    codec: PositionCodec,
) -> Result<(Option<TextEdit>, Option<InsertReplaceTriple>), LspError> {
    let Some(text_edit) = value.get("textEdit") else {
        return Ok((None, None));
    };
    let new_text = text_edit
        .get("newText")
        .and_then(Value::as_str)
        .ok_or_else(|| LspError::Protocol("completion textEdit newText is missing".into()))?
        .to_owned();
    if let Some(range) = text_edit.get("range") {
        let decoded = decode_range(range, source, codec)?;
        return Ok((Some(TextEdit::new(decoded, new_text)), None));
    }
    let insert_val = text_edit
        .get("insert")
        .ok_or_else(|| LspError::Protocol("completion insert range is missing".into()))?;
    let replace_val = text_edit
        .get("replace")
        .ok_or_else(|| LspError::Protocol("completion replace range is missing".into()))?;
    let insert_range = decode_range(insert_val, source, codec)?;
    let replace_range = decode_range(replace_val, source, codec)?;
    Ok((None, Some((insert_range, replace_range, new_text))))
}

fn decode_additional_edits(
    value: &Value,
    source: &str,
    codec: PositionCodec,
) -> Result<Vec<TextEdit>, LspError> {
    let Some(raw_additional) = value.get("additionalTextEdits") else {
        return Ok(Vec::new());
    };
    let array = raw_additional.as_array().ok_or_else(|| {
        LspError::Protocol("completion additionalTextEdits must be an array".into())
    })?;
    let mut edits = Vec::with_capacity(array.len());
    for edit in array {
        let range = edit
            .get("range")
            .ok_or_else(|| LspError::Protocol("additionalTextEdit range is missing".into()))?;
        let new_text = edit.get("newText").and_then(Value::as_str).ok_or_else(|| {
            LspError::Protocol("additionalTextEdit newText must be a string".into())
        })?;
        edits.push(TextEdit::new(decode_range(range, source, codec)?, new_text));
    }
    Ok(edits)
}

fn optional_str(value: &Value, key: &str, label: &str) -> Result<Option<String>, LspError> {
    value
        .get(key)
        .map(|raw| {
            raw.as_str()
                .ok_or_else(|| LspError::Protocol(format!("{label} must be a string")))
                .map(str::to_owned)
        })
        .transpose()
}

fn optional_u32(value: &Value, key: &str, label: &str) -> Result<Option<u32>, LspError> {
    value
        .get(key)
        .map(|raw| {
            raw.as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| LspError::Protocol(format!("{label} must fit u32")))
        })
        .transpose()
}
