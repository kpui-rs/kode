// @author kongweiguang
#![deny(unsafe_code)]

//! State for the floating Find/Replace in Files modal, 4-way scopes, and syntax-highlighted preview.

use super::single_line_input::SingleLineInput;

/// Four-way search scope selector matching IDEA/Winc Find in Files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum FindModalScope {
    #[default]
    Project,
    Directory,
    OpenFiles,
    CurrentFile,
}

impl FindModalScope {
    /// Canonical pill order displayed in the Find in Files header bar.
    pub(crate) const ALL: [Self; 4] = [
        Self::Project,
        Self::Directory,
        Self::OpenFiles,
        Self::CurrentFile,
    ];

    /// Fluent message key for this scope pill.
    #[must_use]
    pub(crate) const fn label_key(self) -> &'static str {
        match self {
            Self::Project => "search-scope-project",
            Self::Directory => "search-scope-directory",
            Self::OpenFiles => "search-scope-open-files",
            Self::CurrentFile => "search-scope-current-file",
        }
    }

    /// Localized display label for this scope pill.
    #[must_use]
    pub(crate) fn localized_label(self) -> String {
        kode_core::i18n::t(self.label_key())
    }
}

/// Active editable input field inside the floating Find/Replace in Files modal or sidebar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SearchModalField {
    #[default]
    Query,
    Include,
    Exclude,
    Replace,
}

/// Coarse syntax category for coloring tokens inside the Find in Files preview pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreviewTokenKind {
    Keyword,
    StringLit,
    Comment,
    Number,
    TypeName,
    Function,
}

/// One byte-ranged syntax highlight span inside a preview line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModalPreviewToken {
    pub(crate) start_byte: usize,
    pub(crate) end_byte: usize,
    pub(crate) kind: PreviewTokenKind,
}

/// One line rendered inside the Find in Files context preview pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModalPreviewLine {
    pub(crate) line_number: u64,
    pub(crate) text: String,
    pub(crate) is_target: bool,
    pub(crate) match_bytes: Option<(usize, usize)>,
    pub(crate) tokens: Vec<ModalPreviewToken>,
}

/// Cached multi-line syntax-highlighted context snapshot for the currently selected hit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModalPreviewContext {
    pub(crate) path: String,
    pub(crate) target_line: u64,
    pub(crate) lines: Vec<ModalPreviewLine>,
}

/// Maximum number of deduplicated search queries retained in MRU history.
pub(crate) const MAX_SEARCH_HISTORY: usize = 32;

/// Bounded, deduplicated MRU search query history with draft preservation during Up/Down cycling.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SearchHistory {
    entries: Vec<String>,
    cursor: Option<usize>,
    draft: String,
}

impl SearchHistory {
    /// Creates an empty search query history ring.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Inserts `query` at the front (deduped), ignoring blank strings and enforcing the MRU cap.
    pub(crate) fn push(&mut self, query: &str) {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return;
        }
        self.entries.retain(|item| item != query);
        self.entries.insert(0, query.to_owned());
        if self.entries.len() > MAX_SEARCH_HISTORY {
            self.entries.truncate(MAX_SEARCH_HISTORY);
        }
        self.reset_cursor();
    }

    /// Steps backward to an older query (Up arrow), stashing `current` when leaving live input.
    pub(crate) fn step_prev(&mut self, current: &str) -> Option<String> {
        if self.entries.is_empty() {
            return None;
        }
        let next_idx = match self.cursor {
            None => {
                self.draft = current.to_owned();
                0
            }
            Some(idx) => idx.saturating_add(1).min(self.entries.len() - 1),
        };
        if self.cursor == Some(next_idx) {
            return None;
        }
        self.cursor = Some(next_idx);
        self.entries.get(next_idx).cloned()
    }

    /// Steps forward to a newer query (Down arrow), restoring the stashed draft past index `0`.
    pub(crate) fn step_next(&mut self) -> Option<String> {
        let idx = self.cursor?;
        if idx == 0 {
            self.cursor = None;
            return Some(std::mem::take(&mut self.draft));
        }
        let next_idx = idx - 1;
        self.cursor = Some(next_idx);
        self.entries.get(next_idx).cloned()
    }

    /// Exits history navigation after direct user editing.
    pub(crate) fn reset_cursor(&mut self) {
        self.cursor = None;
        self.draft.clear();
    }

    /// Returns stored queries ordered newest-first.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn entries(&self) -> &[String] {
        &self.entries
    }
}

/// Interactive state for the floating Find/Replace in Files modal and live validation banner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SearchModalState {
    pub(crate) selected_index: usize,
    pub(crate) scroll_offset: usize,
    pub(crate) scope: FindModalScope,
    pub(crate) directory_scope: String,
    pub(crate) current_file_scope: Option<String>,
    pub(crate) focused_field: SearchModalField,
    pub(crate) show_filters: bool,
    pub(crate) query_input: SingleLineInput,
    pub(crate) include_input: SingleLineInput,
    pub(crate) exclude_input: SingleLineInput,
    pub(crate) replace_input: SingleLineInput,
    /// Mirrored directly from `SearchPanelController::regex_error()`.
    pub(crate) regex_error: Option<String>,
    /// Mirrored directly from `SearchPanelController::results_stale()`.
    pub(crate) results_stale: bool,
    /// Mirrored directly from `SearchPanelController::replace_enabled()`.
    pub(crate) replace_enabled: bool,
    pub(crate) preview_context: Option<ModalPreviewContext>,
    pub(crate) history: SearchHistory,
}

impl Default for SearchModalState {
    fn default() -> Self {
        Self {
            selected_index: 0,
            scroll_offset: 0,
            scope: FindModalScope::Project,
            directory_scope: String::new(),
            current_file_scope: None,
            focused_field: SearchModalField::Query,
            show_filters: true,
            query_input: SingleLineInput::new(),
            include_input: SingleLineInput::new(),
            exclude_input: SingleLineInput::new(),
            replace_input: SingleLineInput::new(),
            regex_error: None,
            results_stale: false,
            replace_enabled: true,
            preview_context: None,
            history: SearchHistory::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MatchDirection {
    Forward,
    Backward,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ControllerValidationSnapshot<'a> {
    pub(crate) regex_error: Option<&'a str>,
    pub(crate) results_stale: bool,
    pub(crate) replace_enabled: bool,
}

impl SearchModalState {
    /// Moves selection down/up by `delta` with clamping and updates scroll window.
    pub(crate) fn move_selection(&mut self, delta: isize, hit_count: usize, visible_rows: usize) {
        if hit_count == 0 {
            self.selected_index = 0;
            self.scroll_offset = 0;
            return;
        }
        let max_idx = hit_count - 1;
        let next = if delta >= 0 {
            self.selected_index
                .saturating_add(delta as usize)
                .min(max_idx)
        } else {
            self.selected_index.saturating_sub(delta.unsigned_abs())
        };
        self.selected_index = next;
        let cap = visible_rows.max(1);
        if self.selected_index < self.scroll_offset {
            self.scroll_offset = self.selected_index;
        } else if self.selected_index >= self.scroll_offset.saturating_add(cap) {
            self.scroll_offset = self.selected_index + 1 - cap;
        }
    }

    /// Cycles focus across visible modal fields (`Tab` / `Shift+Tab`) in top-to-bottom visual order.
    pub(crate) fn cycle_field(&mut self, replace_mode: bool, direction: MatchDirection) {
        let mut fields = vec![SearchModalField::Query];
        if replace_mode {
            fields.push(SearchModalField::Replace);
        }
        if self.show_filters {
            fields.push(SearchModalField::Include);
            fields.push(SearchModalField::Exclude);
        }
        let idx = fields
            .iter()
            .position(|&f| f == self.focused_field)
            .unwrap_or(0);
        let next = match direction {
            MatchDirection::Backward => (idx + fields.len() - 1) % fields.len(),
            MatchDirection::Forward => (idx + 1) % fields.len(),
        };
        self.focused_field = fields[next];
    }

    /// Mirrors controller validation state so UI banners and Replace buttons never guess.
    pub(crate) fn sync_controller_validation(&mut self, snapshot: ControllerValidationSnapshot<'_>) {
        self.regex_error = snapshot.regex_error.map(str::to_owned);
        self.results_stale = snapshot.results_stale;
        self.replace_enabled = snapshot.replace_enabled;
    }

    /// Returns whether Replace All may safely execute against the displayed results.
    #[must_use]
    pub(crate) fn can_replace_all(&self, hit_count: usize) -> bool {
        hit_count > 0
            && self.replace_enabled
            && !self.results_stale
            && self.regex_error.is_none()
    }
}

/// Lightweight keyword/string/comment highlighter for multi-line preview context snippets.
#[must_use]
pub(crate) fn tokenize_preview_line(path: &str, line: &str) -> Vec<ModalPreviewToken> {
    let ext = path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_code = matches!(
        ext.as_str(),
        "rs" | "js" | "jsx" | "ts" | "tsx" | "java" | "go" | "c" | "cpp" | "h" | "hpp" | "py"
    );
    if !is_code || line.is_empty() {
        return Vec::new();
    }
    let bytes = line.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0_usize;
    while i < bytes.len() {
        if let Some((end, kind)) = scan_next_token(line, bytes, i, ext == "py") {
            tokens.push(ModalPreviewToken {
                start_byte: i,
                end_byte: end,
                kind,
            });
            i = end;
        } else {
            i = next_token_advance(bytes, i);
        }
    }
    tokens
}

fn scan_next_token(
    line: &str,
    bytes: &[u8],
    start: usize,
    is_python: bool,
) -> Option<(usize, PreviewTokenKind)> {
    let b = bytes[start];
    if (b == b'/' && bytes.get(start + 1) == Some(&b'/')) || (is_python && b == b'#') {
        return Some((bytes.len(), PreviewTokenKind::Comment));
    }
    if b == b'"' || b == b'\'' {
        let mut i = start + 1;
        while i < bytes.len() {
            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if bytes[i] == b {
                i += 1;
                break;
            }
            i += 1;
        }
        return Some((i, PreviewTokenKind::StringLit));
    }
    if b.is_ascii_digit() {
        let mut i = start;
        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'.') {
            i += 1;
        }
        return Some((i, PreviewTokenKind::Number));
    }
    if b.is_ascii_alphabetic() || b == b'_' {
        let mut i = start;
        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
            i += 1;
        }
        let word = &line[start..i];
        let kind = if is_keyword(word) {
            Some(PreviewTokenKind::Keyword)
        } else if bytes.get(i) == Some(&b'(') {
            Some(PreviewTokenKind::Function)
        } else if word.chars().next().is_some_and(char::is_uppercase) {
            Some(PreviewTokenKind::TypeName)
        } else {
            None
        };
        return kind.map(|k| (i, k));
    }
    None
}

fn next_token_advance(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
            i += 1;
        }
        i
    } else {
        start + 1
    }
}

fn is_keyword(word: &str) -> bool {
    matches!(
        word,
        "fn" | "pub"
            | "let"
            | "mut"
            | "const"
            | "static"
            | "struct"
            | "enum"
            | "impl"
            | "trait"
            | "use"
            | "mod"
            | "match"
            | "if"
            | "else"
            | "for"
            | "while"
            | "loop"
            | "return"
            | "async"
            | "await"
            | "where"
            | "type"
            | "crate"
            | "self"
            | "Self"
            | "function"
            | "class"
            | "import"
            | "export"
            | "def"
            | "true"
            | "false"
    )
}
