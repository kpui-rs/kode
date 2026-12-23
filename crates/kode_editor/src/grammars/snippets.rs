// @author kongweiguang

//! Small snippet registry with ordered tabstops and common editor variables.

use std::collections::BTreeMap;
use std::ops::Range;

/// Named body stored by the local snippet engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snippet {
    prefix: String,
    body: String,
}

impl Snippet {
    /// Creates one snippet selected by an insertion prefix.
    #[must_use]
    pub fn new(prefix: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            prefix: prefix.into(),
            body: body.into(),
        }
    }

    /// Returns the snippet's insertion prefix.
    #[must_use]
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// Returns the source template body.
    #[must_use]
    pub fn body(&self) -> &str {
        &self.body
    }
}

/// Variable values available to a snippet expansion.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SnippetVariables {
    values: BTreeMap<String, String>,
}

impl SnippetVariables {
    /// Creates an empty variable context.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets or replaces one named snippet variable.
    #[must_use]
    pub fn with(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.values.insert(name.into(), value.into());
        self
    }

    /// Adds the common filename, path, selection, and current-line variables.
    #[must_use]
    pub fn with_editor_context(
        self,
        file_name: impl Into<String>,
        file_path: impl Into<String>,
        current_line: impl Into<String>,
        selected_text: impl Into<String>,
    ) -> Self {
        self.with("TM_FILENAME", file_name)
            .with("TM_FILEPATH", file_path)
            .with("TM_CURRENT_LINE", current_line)
            .with("TM_SELECTED_TEXT", selected_text)
    }

    /// Returns a variable value when the name exists in this context.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }
}

/// One tabstop index and its expanded text range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tabstop {
    index: u32,
    range: Range<usize>,
}

impl Tabstop {
    /// Returns the numbered stop; zero is the final cursor position.
    #[must_use]
    pub const fn index(&self) -> u32 {
        self.index
    }

    /// Returns the range to select or replace for this stop.
    #[must_use]
    pub fn range(&self) -> Range<usize> {
        self.range.clone()
    }
}

/// Expanded snippet text and tabstops in stable numeric order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SnippetExpansion {
    text: String,
    tabstops: Vec<Tabstop>,
}

impl SnippetExpansion {
    /// Returns the expanded UTF-8 text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Returns all tabstop positions, with index zero ordered last.
    #[must_use]
    pub fn tabstops(&self) -> &[Tabstop] {
        &self.tabstops
    }
}

/// Local snippet definitions indexed by their activation prefix.
#[derive(Clone, Debug, Default)]
pub struct SnippetEngine {
    snippets: BTreeMap<String, Snippet>,
}

impl SnippetEngine {
    /// Creates an empty snippet registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Installs or replaces a snippet with the same prefix.
    pub fn insert(&mut self, snippet: Snippet) -> Option<Snippet> {
        self.snippets.insert(snippet.prefix.clone(), snippet)
    }

    /// Removes one snippet prefix and returns the removed definition.
    pub fn remove(&mut self, prefix: &str) -> Option<Snippet> {
        self.snippets.remove(prefix)
    }

    /// Expands one registered prefix using the supplied variables.
    pub fn expand(&self, prefix: &str, variables: &SnippetVariables) -> Option<SnippetExpansion> {
        let snippet = self.snippets.get(prefix)?;
        Some(expand_body(snippet.body(), variables))
    }
}

/// Parses placeholders in one pass so every reported range refers to final output bytes.
fn expand_body(body: &str, variables: &SnippetVariables) -> SnippetExpansion {
    let mut output = String::with_capacity(body.len());
    let mut tabstops = Vec::new();
    let mut cursor = 0_usize;
    while cursor < body.len() {
        let Some(character) = body.get(cursor..).and_then(|tail| tail.chars().next()) else {
            break;
        };
        if character == '\\' {
            let escaped_start = cursor.saturating_add(1);
            if let Some(escaped) = body
                .get(escaped_start..)
                .and_then(|tail| tail.chars().next())
                && matches!(escaped, '$' | '}' | '\\')
            {
                output.push(escaped);
                cursor = escaped_start.saturating_add(escaped.len_utf8());
                continue;
            }
        }
        if character != '$' {
            output.push(character);
            cursor = cursor.saturating_add(character.len_utf8());
            continue;
        }
        if let Some((end, stop)) = parse_braced(body, cursor, &mut output, variables) {
            if let Some(stop) = stop {
                tabstops.push(stop);
            }
            cursor = end;
            continue;
        }
        if let Some((end, stop)) = parse_dollar(body, cursor, &mut output, variables) {
            if let Some(stop) = stop {
                tabstops.push(stop);
            }
            cursor = end;
            continue;
        }
        output.push('$');
        cursor = cursor.saturating_add(1);
    }
    tabstops.sort_by_key(|stop| (stop.index == 0, stop.index));
    SnippetExpansion {
        text: output,
        tabstops,
    }
}

/// Expands `${n:default}` and `${VARIABLE}` forms without nested grammar interpretation.
fn parse_braced(
    body: &str,
    dollar: usize,
    output: &mut String,
    variables: &SnippetVariables,
) -> Option<(usize, Option<Tabstop>)> {
    if body.as_bytes().get(dollar + 1) != Some(&b'{') {
        return None;
    }
    let content_start = dollar.saturating_add(2);
    let close = body
        .get(content_start..)?
        .find('}')?
        .saturating_add(content_start);
    let content = body.get(content_start..close)?;
    if let Some((number, default)) = content.split_once(':') {
        let index = parse_index(number)?;
        let start = output.len();
        output.push_str(default);
        let stop = Tabstop {
            index,
            range: start..output.len(),
        };
        Some((close.saturating_add(1), Some(stop)))
    } else if let Some(index) = parse_index(content) {
        let stop = Tabstop {
            index,
            range: output.len()..output.len(),
        };
        Some((close.saturating_add(1), Some(stop)))
    } else if let Some(value) = variables.get(content) {
        output.push_str(value);
        Some((close.saturating_add(1), None))
    } else {
        output.push_str(body.get(dollar..=close)?);
        Some((close.saturating_add(1), None))
    }
}

/// Expands `$n` and `$VARIABLE` forms, preserving unknown variable names literally.
fn parse_dollar(
    body: &str,
    dollar: usize,
    output: &mut String,
    variables: &SnippetVariables,
) -> Option<(usize, Option<Tabstop>)> {
    let bytes = body.as_bytes();
    let mut end = dollar.saturating_add(1);
    if bytes.get(end).is_some_and(u8::is_ascii_digit) {
        while bytes.get(end).is_some_and(u8::is_ascii_digit) {
            end = end.saturating_add(1);
        }
        let index = parse_index(body.get(dollar + 1..end)?)?;
        let stop = Tabstop {
            index,
            range: output.len()..output.len(),
        };
        return Some((end, Some(stop)));
    }
    if bytes
        .get(end)
        .is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'_')
    {
        end = end.saturating_add(1);
        while bytes
            .get(end)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        {
            end = end.saturating_add(1);
        }
        let name = body.get(dollar + 1..end)?;
        if let Some(value) = variables.get(name) {
            output.push_str(value);
        } else {
            output.push_str(body.get(dollar..end)?);
        }
        return Some((end, None));
    }
    None
}

/// Parses a decimal tabstop identifier without accepting an overflowing index.
fn parse_index(value: &str) -> Option<u32> {
    value.parse::<u32>().ok()
}

#[cfg(test)]
mod tests {
    use super::{Snippet, SnippetEngine, SnippetVariables};

    /// Verifies variables, defaults, numbered stops, and final cursor order.
    #[test]
    fn snippets_expand_variables_and_tabstops() {
        let mut engine = SnippetEngine::new();
        engine.insert(Snippet::new(
            "log",
            "const $1 = ${2:value}; // $TM_FILENAME$0",
        ));
        let variables = SnippetVariables::new()
            .with_editor_context("main.rs", "src/main.rs", "let x = 1", "x")
            .with("CURRENT_YEAR", "2026");
        let expanded = engine.expand("log", &variables).unwrap();
        assert_eq!(expanded.text(), "const  = value; // main.rs");
        let indexes = expanded
            .tabstops()
            .iter()
            .map(|stop| stop.index())
            .collect::<Vec<_>>();
        assert_eq!(indexes, vec![1, 2, 0]);
        assert_eq!(expanded.tabstops()[1].range(), 9..14);
    }
}
