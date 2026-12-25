// @author kongweiguang
#![deny(unsafe_code)]

//! Prefix-derived Quick Open mode enum and live `:line[:col]` jump target parser.

/// Active Quick Open mode derived strictly from the leading character of the query string.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum QuickOpenMode {
    #[default]
    Files,
    GoToLine,
    Commands,
    Symbols,
}

impl QuickOpenMode {
    /// All four Quick Open modes in badge display order.
    pub(crate) const ALL: [Self; 4] = [Self::Files, Self::GoToLine, Self::Commands, Self::Symbols];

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
            Self::Files => "",
            Self::GoToLine => ":",
            Self::Commands => ">",
            Self::Symbols => "@",
        }
    }

    /// Strips the leading ASCII or full-width mode prefix and returns the inner filter text.
    #[must_use]
    pub(crate) fn strip_prefix(query: &str) -> &str {
        let mut chars = query.chars();
        match chars.next() {
            Some(':' | '\u{ff1a}' | '>' | '\u{ff1e}' | '@' | '\u{ff20}') => chars.as_str(),
            _ => query,
        }
    }

    /// Returns the localized Chinese mode pill label.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Files => "文件",
            Self::GoToLine => "行号",
            Self::Commands => "命令",
            Self::Symbols => "符号",
        }
    }

    /// Returns the localized search input placeholder hint for this mode.
    #[must_use]
    pub(crate) const fn placeholder(self) -> &'static str {
        match self {
            Self::Files => "输入文件名搜索…",
            Self::GoToLine => "输入 行号[:列号] 跳转…",
            Self::Commands => "输入命令名称搜索…",
            Self::Symbols => "输入符号名称筛选…",
        }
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
    /// Returns a concise localized error message for non-empty invalid input.
    #[must_use]
    pub(crate) const fn message(self) -> &'static str {
        match self {
            Self::Empty => "输入行号，例如 42 或 42:5",
            Self::InvalidSyntax => "格式无效，请输入 行号 或 行号:列号（仅支持正整数）",
        }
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

    let message = if clamped {
        format!("跳转到第 {line} 行，第 {col} 列（已限制至文档边界）")
    } else {
        format!("跳转到第 {line} 行，第 {col} 列")
    };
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
