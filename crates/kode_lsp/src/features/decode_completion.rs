// @author kongweiguang
#![deny(unsafe_code)]

//! Completion item and list decoding shared by typed feature requests and transactions.

use serde_json::Value;

use crate::error::LspError;
use crate::position::PositionCodec;

use super::decode::{
    optional_string, parse_command, parse_hover_content, plain_content, required_string, u32_value,
};
use super::position::decode_range;
use super::types::{
    CompletionItem, CompletionList, CompletionTextEdit, HoverContent, LspCommand, TextEdit,
    position_after,
};

/// Decodes a completion list or bare array into a [`CompletionList`].
pub(crate) fn completion_list(
    value: &Value,
    text: &str,
    codec: PositionCodec,
) -> Result<CompletionList, LspError> {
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
    let items = values
        .iter()
        .map(|item| completion_item(item, text, codec))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(CompletionList {
        is_incomplete,
        items,
    })
}

/// Decodes the array or completion-list object response into typed items.
pub(crate) fn completion_items(
    value: &Value,
    text: &str,
    codec: PositionCodec,
) -> Result<Vec<CompletionItem>, LspError> {
    completion_list(value, text, codec).map(CompletionList::into_items)
}

/// Decodes one completion item including resolve metadata, snippet format, and additional edits.
pub(crate) fn completion_item(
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
    let documentation = optional_documentation(value)?;
    let sort_text = optional_string(value, "sortText")?;
    let filter_text = optional_string(value, "filterText")?;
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
    let insert_text = optional_string(value, "insertText")?;
    let insert_text_format = match value.get("insertTextFormat") {
        Some(raw) => Some(u32_value(raw, "completion insertTextFormat")?),
        None => None,
    };
    let text_edit = value
        .get("textEdit")
        .map(|edit| completion_text_edit(edit, text, codec))
        .transpose()?;
    let additional_text_edits = decode_additional_edits(value, text, codec)?;
    let command = optional_command(value)?;
    Ok(CompletionItem {
        label,
        kind,
        detail,
        documentation,
        sort_text,
        filter_text,
        preselect,
        deprecated,
        tags,
        insert_text,
        insert_text_format,
        text_edit,
        additional_text_edits,
        command,
        raw_item: value.clone(),
    })
}

/// Parses optional LSP `documentation` (plain string or `MarkupContent`).
pub(crate) fn optional_documentation(value: &Value) -> Result<Option<HoverContent>, LspError> {
    match value.get("documentation") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(plain_content(text.clone()))),
        Some(obj @ Value::Object(_)) => parse_hover_content(obj).map(Some),
        Some(_) => Err(LspError::Protocol(
            "documentation must be a string or markup object".into(),
        )),
    }
}

/// Parses optional LSP `tags` integer array.
pub(crate) fn optional_tags(value: &Value) -> Result<Vec<u32>, LspError> {
    let Some(raw) = value.get("tags") else {
        return Ok(Vec::new());
    };
    if raw.is_null() {
        return Ok(Vec::new());
    }
    let array = raw
        .as_array()
        .ok_or_else(|| LspError::Protocol("completion tags must be an array".into()))?;
    array
        .iter()
        .map(|entry| u32_value(entry, "completion tag"))
        .collect()
}

/// Parses an optional LSP `command` object attached to a completion item.
pub(crate) fn optional_command(value: &Value) -> Result<Option<LspCommand>, LspError> {
    match value.get("command") {
        None | Some(Value::Null) => Ok(None),
        Some(obj) => parse_command(obj).map(Some),
    }
}

/// Decodes `additionalTextEdits` into validated UTF-8 [`TextEdit`] entries.
fn decode_additional_edits(
    value: &Value,
    text: &str,
    codec: PositionCodec,
) -> Result<Vec<TextEdit>, LspError> {
    let Some(raw) = value.get("additionalTextEdits") else {
        return Ok(Vec::new());
    };
    if raw.is_null() {
        return Ok(Vec::new());
    }
    let array = raw
        .as_array()
        .ok_or_else(|| LspError::Protocol("additionalTextEdits must be an array".into()))?;
    array
        .iter()
        .map(|edit| {
            let range = edit
                .get("range")
                .ok_or_else(|| LspError::Protocol("additionalTextEdit range is missing".into()))?;
            let new_text = required_string(edit, "newText")?;
            Ok(TextEdit::new(decode_range(range, text, codec)?, new_text))
        })
        .collect()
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
