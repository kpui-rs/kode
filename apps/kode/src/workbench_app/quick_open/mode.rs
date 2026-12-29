// @author kongweiguang
#![deny(unsafe_code)]

//! Prefix-derived Quick Open mode enum and live `:line[:col]` jump target parser.

/// Active Quick Open mode derived strictly from the leading character of the query string.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum QuickOpenMode {
    /// Search Everywhere unified mode aggregating Files, Symbols, and Commands.
    All,
    #[default]
    Files,
    GoToLine,
    Commands,
    Symbols,
    /// `Ctrl+E` recent-files ping-pong. Opens the empty-query file list and preselects the
    /// previous file; it is deliberately excluded from `ALL` because it has no query prefix
    /// and must never appear as a mode pill.
    RecentFiles,
}

impl QuickOpenMode {
    /// All four prefix-derived Quick Open modes in legacy command-index order (`0..4`).
    pub(crate) const ALL: [Self; 4] = [Self::Files, Self::GoToLine, Self::Commands, Self::Symbols];
    /// Full Search Everywhere tab cycle order including `All`.
    pub(crate) const CYCLE: [Self; 5] = [
        Self::All,
        Self::Files,
        Self::GoToLine,
        Self::Commands,
        Self::Symbols,
    ];

    /// Derives the active mode strictly from the query prefix (ASCII or full-width Chinese IME).
    #[must_use]
    pub(crate) fn from_query(query: &str) -> Self {
        match query.chars().next() {
            Some(':' | '\u{ff1a}') => Self::GoToLine,
            Some('>' | '\u{ff1e}') => Self::Commands,
            Some('@' | '\u{ff20}') => Self::Symbols,
            _ => Self::Files,
        }
    }

    /// Returns the canonical prefix string representing this mode.
    #[must_use]
    pub(crate) const fn prefix(self) -> &'static str {
        match self {
            Self::All | Self::Files | Self::RecentFiles => "",
            Self::GoToLine => ":",
            Self::Commands => ">",
            Self::Symbols => "@",
        }
    }

    /// Returns whether `ch` is an ASCII or full-width prefix token matching `mode`.
    const fn matches_mode_prefix(mode: Self, ch: char) -> bool {
        match mode {
            Self::All | Self::Files | Self::RecentFiles => false,
            Self::GoToLine => matches!(ch, ':' | '\u{ff1a}'),
            Self::Commands => matches!(ch, '>' | '\u{ff1e}'),
            Self::Symbols => matches!(ch, '@' | '\u{ff20}'),
        }
    }

    /// Strips leading ASCII or full-width mode prefixes matching the active mode so
    /// redundant typed prefixes (for example `>>Fold` in Commands mode) still match cleanly.
    #[must_use]
    pub(crate) fn strip_prefix(query: &str) -> &str {
        let mode = Self::from_query(query);
        if mode == Self::Files {
            return query;
        }
        query.trim_start_matches(|ch| Self::matches_mode_prefix(mode, ch))
    }

    /// Returns the Fluent localization key for this mode pill label.
    #[must_use]
    pub(crate) const fn label_key(self) -> &'static str {
        match self {
            Self::All => "common-all",
            Self::Files | Self::RecentFiles => "cmd-qo-mode-files",
            Self::GoToLine => "cmd-qo-mode-line",
            Self::Commands => "cmd-qo-mode-commands",
            Self::Symbols => "cmd-qo-mode-symbols",
        }
    }

    /// Returns the localized mode pill label.
    #[must_use]
    pub(crate) fn label(self) -> String {
        if self == Self::All {
            return "All".to_owned();
        }
        crate::workbench_app::i18n::tr(self.label_key())
    }

    /// Returns the Fluent localization key for this mode's search input placeholder.
    #[must_use]
    pub(crate) const fn placeholder_key(self) -> &'static str {
        match self {
            Self::All | Self::Files | Self::RecentFiles => "cmd-qo-ph-files",
            Self::GoToLine => "cmd-qo-ph-line",
            Self::Commands => "cmd-qo-ph-commands",
            Self::Symbols => "cmd-qo-ph-symbols",
        }
    }

    /// Returns the localized search input placeholder hint for this mode.
    #[must_use]
    pub(crate) fn placeholder(self) -> String {
        if self == Self::All {
            return "Search everywhere: files, symbols, commands...".to_owned();
        }
        crate::workbench_app::i18n::tr(self.placeholder_key())
    }
}

/// Validated `:line[:col]` target preview computed live as the user types.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GoToLinePreview {
    /// 1-based target line clamped to active document bounds.
    pub(crate) line: u64,
    /// 1-based target column clamped to the target line's length plus one.
    pub(crate) col: u64,
    /// True when line or column was clamped to fit within the document.
    pub(crate) clamped: bool,
    /// Localized live preview string shown inside the modal.
    pub(crate) message: String,
}

/// Parse errors produced by the `:line[:col]` jump input validator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GoToLineError {
    Empty,
    InvalidSyntax,
}

impl GoToLineError {
    /// Returns the Fluent localization key for this validation error.
    #[must_use]
    pub(crate) const fn message_key(self) -> &'static str {
        match self {
            Self::Empty => "cmd-qo-goto-empty",
            Self::InvalidSyntax => "cmd-qo-goto-invalid",
        }
    }

    /// Returns a concise localized error message for non-empty invalid input.
    #[must_use]
    pub(crate) fn message(self) -> String {
        crate::workbench_app::i18n::tr(self.message_key())
    }
}

/// Parses `:line[:col]` input, clamping line and column safely to document bounds.
///
/// `max_line` should be at least `1`. `line_len_at` receives the clamped 1-based line number
/// and returns that line's character/byte column count (so valid 1-based columns are `1..=len+1`).
pub(crate) fn parse_go_to_line(
    raw_after_colon: &str,
    max_line: u64,
    line_len_at: impl FnOnce(u64) -> u64,
) -> Result<GoToLinePreview, GoToLineError> {
    let trimmed = raw_after_colon.trim();
    if trimmed.is_empty() {
        return Err(GoToLineError::Empty);
    }
    let mut parts = trimmed.split(':');
    let line_part = parts.next().unwrap_or("").trim();
    let col_part = parts.next().map(str::trim);
    if parts.next().is_some() {
        return Err(GoToLineError::InvalidSyntax);
    }
    if line_part.is_empty() || !line_part.bytes().all(|b| b.is_ascii_digit()) {
        return Err(GoToLineError::InvalidSyntax);
    }
    let raw_line = line_part
        .parse::<u64>()
        .map_err(|_| GoToLineError::InvalidSyntax)?;

    let safe_max_line = max_line.max(1);
    let mut clamped = false;
    let line = if raw_line == 0 {
        clamped = true;
        1
    } else if raw_line > safe_max_line {
        clamped = true;
        safe_max_line
    } else {
        raw_line
    };

    let raw_col = match col_part {
        None | Some("") => 1_u64,
        Some(text) if text.bytes().all(|b| b.is_ascii_digit()) => text
            .parse::<u64>()
            .map_err(|_| GoToLineError::InvalidSyntax)?,
        Some(_) => return Err(GoToLineError::InvalidSyntax),
    };
    let max_col = line_len_at(line).saturating_add(1).max(1);
    let col = if raw_col == 0 {
        clamped = true;
        1
    } else if raw_col > max_col {
        clamped = true;
        max_col
    } else {
        raw_col
    };

    let message_key = if clamped {
        "cmd-qo-goto-clamped"
    } else {
        "cmd-qo-goto-preview"
    };
    let message = crate::workbench_app::i18n::tr_args(
        message_key,
        &[
            ("line", kode_core::i18n::ArgValue::Int(line as i64)),
            ("col", kode_core::i18n::ArgValue::Int(col as i64)),
        ],
    );
    Ok(GoToLinePreview {
        line,
        col,
        clamped,
        message,
    })
}

/// Splits a normalized relative path into `(directory_subtitle, filename_title)`.
#[must_use]
pub(crate) fn split_relative_dir_and_name(path: &str) -> (&str, &str) {
    match path.rsplit_once('/') {
        Some((dir, name)) => (dir, name),
        None => ("", path),
    }
}

/// Result of parsing an optional `:line[:col]` suffix from a Quick Open file query.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PathWithPosition<'a> {
    pub(crate) path: &'a str,
    pub(crate) line: Option<u64>,
    pub(crate) col: Option<u64>,
}

/// Parses `path[:line[:col]]` (supporting ASCII `:` and full-width `U+FF1A`) without breaking Windows drive letters.
#[must_use]
pub(crate) fn parse_path_with_position(raw: &str) -> PathWithPosition<'_> {
    let trimmed = raw.trim();
    let is_sep = |ch: char| ch == ':' || ch == '\u{ff1a}';
    let mut seps = Vec::new();
    for (idx, ch) in trimmed.char_indices() {
        if is_sep(ch) {
            seps.push((idx, idx + ch.len_utf8()));
        }
    }
    if seps.is_empty() {
        return PathWithPosition {
            path: trimmed,
            line: None,
            col: None,
        };
    }
    // Try `:line:col` first, then `:line`, guarding drive prefixes like `C:\foo`.
    if seps.len() >= 2 {
        let (l_idx, l_end) = seps[seps.len() - 2];
        let (c_idx, c_end) = seps[seps.len() - 1];
        if !is_drive_colon(trimmed, l_idx)
            && let (Some(line), Some(col)) = (
                parse_positive_u64(&trimmed[l_end..c_idx]),
                parse_positive_u64(&trimmed[c_end..]),
            )
        {
            return PathWithPosition {
                path: trimmed[..l_idx].trim_end(),
                line: Some(line),
                col: Some(col),
            };
        }
    }
    let (last_idx, last_end) = seps[seps.len() - 1];
    if !is_drive_colon(trimmed, last_idx)
        && let Some(line) = parse_positive_u64(&trimmed[last_end..])
    {
        return PathWithPosition {
            path: trimmed[..last_idx].trim_end(),
            line: Some(line),
            col: None,
        };
    }
    PathWithPosition {
        path: trimmed,
        line: None,
        col: None,
    }
}

fn is_drive_colon(text: &str, colon_idx: usize) -> bool {
    colon_idx == 1 && text.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
}

fn parse_positive_u64(text: &str) -> Option<u64> {
    let trimmed = text.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    trimmed.parse::<u64>().ok().map(|v| v.max(1))
}

#[cfg(test)]
mod tests {
    use super::{PathWithPosition, QuickOpenMode, parse_path_with_position};
    use crate::workbench_app::quick_open::{QuickOpenItemKind, QuickOpenState};

    #[test]
    fn strip_prefix_collapses_redundant_matching_mode_prefixes() {
        assert_eq!(QuickOpenMode::strip_prefix(">>Fold"), "Fold");
        assert_eq!(QuickOpenMode::strip_prefix(">>\u{ff1e}Fold"), "Fold");
        assert_eq!(QuickOpenMode::strip_prefix("@@render"), "render");
        assert_eq!(QuickOpenMode::strip_prefix("@\u{ff20}render"), "render");
        assert_eq!(QuickOpenMode::strip_prefix("::12:3"), "12:3");
        assert_eq!(QuickOpenMode::strip_prefix(":\u{ff1a}7"), "7");
        assert_eq!(QuickOpenMode::strip_prefix(":42:5"), "42:5");
        assert_eq!(QuickOpenMode::strip_prefix(">:weird"), ":weird");
        assert_eq!(QuickOpenMode::strip_prefix("src/a.rs"), "src/a.rs");
    }

    #[test]
    fn redundant_prefix_in_active_mode_still_matches_items() {
        let mut state = QuickOpenState::new();
        state.open_with_mode(QuickOpenMode::Commands);
        assert!(state.push_text(">Fold"));
        assert_eq!(state.mode(), QuickOpenMode::Commands);
        assert!(
            state.items.iter().any(|item| matches!(
                item.kind,
                QuickOpenItemKind::Command {
                    id: "editor.fold_all",
                    ..
                }
            )),
            "expected >>Fold in Commands mode to match editor.fold_all, got {:?}",
            state.items
        );

        state.open_with_mode(QuickOpenMode::Symbols);
        state.set_active_document_context("src/lib.rs", "pub fn render_view() {}\n", 1);
        assert!(state.push_text("@render"));
        assert_eq!(state.mode(), QuickOpenMode::Symbols);
        assert!(
            state.items.iter().any(|item| item.title == "render_view"),
            "expected @@render in Symbols mode to match render_view"
        );

        state.open_with_mode(QuickOpenMode::GoToLine);
        state.set_active_document_context("src/lib.rs", "a\nb\nc\nd\n", 4);
        assert!(state.push_text(":3"));
        assert_eq!(state.mode(), QuickOpenMode::GoToLine);
        assert_eq!(state.go_to_line.as_ref().map(|p| p.line), Ok(3));
    }

    #[test]
    fn parses_path_line_col_with_drive_and_fullwidth_safety() {
        assert_eq!(
            parse_path_with_position("src/main.rs:42:7"),
            PathWithPosition {
                path: "src/main.rs",
                line: Some(42),
                col: Some(7),
            }
        );
        assert_eq!(
            parse_path_with_position("src/main.rs\u{ff1a}12"),
            PathWithPosition {
                path: "src/main.rs",
                line: Some(12),
                col: None,
            }
        );
        assert_eq!(
            parse_path_with_position(r"C:\repo\main.rs:9:3"),
            PathWithPosition {
                path: r"C:\repo\main.rs",
                line: Some(9),
                col: Some(3),
            }
        );
        assert_eq!(
            parse_path_with_position("foo:bar"),
            PathWithPosition {
                path: "foo:bar",
                line: None,
                col: None,
            }
        );
    }
}
