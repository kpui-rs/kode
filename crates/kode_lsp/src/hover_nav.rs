// @author kongweiguang
#![deny(unsafe_code)]

//! Hover dwell scheduling, hover card formatting, definition jumps, and navigation history.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::diagnostics::Diagnostic;
use crate::features::{HoverMarkupKind, HoverResult, LocationLink, Utf8Range};

/// Default pointer dwell delay before triggering an automatic hover request.
pub const HOVER_DWELL_DURATION: Duration = Duration::from_millis(500);

/// Default maximum depth retained in each direction of the navigation history stack.
pub const DEFAULT_NAV_HISTORY_CAP: usize = 64;

/// Identity key for a pointer hover dwell target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HoverDwellKey {
    /// Logical editor view or pane identifier.
    pub view_id: u64,
    /// Document revision at the moment the pointer rested.
    pub doc_rev: u64,
    /// Document-absolute UTF-8 byte offset under the pointer.
    pub byte_offset: usize,
}

/// Emitted exactly once when a pointer target has remained stationary for the dwell duration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HoverDwellTrigger {
    /// The stationary target that reached the dwell deadline.
    pub key: HoverDwellKey,
    /// Generation fencing the dispatched hover request against later pointer movement.
    pub generation: u64,
}

/// Generation-fenced 500ms pointer dwell tracker for automatic hover popups.
#[derive(Clone, Debug)]
pub struct HoverDwellTracker {
    dwell: Duration,
    generation: u64,
    active_key: Option<HoverDwellKey>,
    started_at: Option<Instant>,
    fired: bool,
}

impl Default for HoverDwellTracker {
    /// Starts an idle tracker using [`HOVER_DWELL_DURATION`] (500ms).
    fn default() -> Self {
        Self::new(HOVER_DWELL_DURATION)
    }
}

impl HoverDwellTracker {
    /// Creates a new dwell tracker with a caller-specified threshold duration.
    #[must_use]
    pub const fn new(dwell: Duration) -> Self {
        Self {
            dwell,
            generation: 0,
            active_key: None,
            started_at: None,
            fired: false,
        }
    }

    /// Returns the currently active dwell generation.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns the currently tracked pointer target, if any.
    #[must_use]
    pub const fn active_key(&self) -> Option<HoverDwellKey> {
        self.active_key
    }

    /// Updates pointer position; resets the dwell timer and bumps generation on any key change.
    pub fn pointer_moved(&mut self, key: HoverDwellKey, now: Instant) -> u64 {
        if self.active_key == Some(key) {
            return self.generation;
        }
        self.generation = self.generation.saturating_add(1);
        self.active_key = Some(key);
        self.started_at = Some(now);
        self.fired = false;
        self.generation
    }

    /// Cancels any pending or active hover dwell (for example on pointer leave, scroll, or edit).
    pub fn cancel(&mut self) -> u64 {
        self.generation = self.generation.saturating_add(1);
        self.active_key = None;
        self.started_at = None;
        self.fired = false;
        self.generation
    }

    /// Fires at most once when the active target has dwelled for at least the configured duration.
    pub fn poll_due(&mut self, now: Instant) -> Option<HoverDwellTrigger> {
        if self.fired {
            return None;
        }
        let key = self.active_key?;
        let started_at = self.started_at?;
        if now.saturating_duration_since(started_at) >= self.dwell {
            self.fired = true;
            Some(HoverDwellTrigger {
                key,
                generation: self.generation,
            })
        } else {
            None
        }
    }

    /// Confirms whether a returned hover payload still belongs to the active pointer dwell target.
    #[must_use]
    pub fn accept_result(&self, key: HoverDwellKey, generation: u64) -> bool {
        self.generation == generation && self.active_key == Some(key)
    }
}

/// One structured display block inside a rendered hover tooltip card.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HoverBlock {
    /// Highlighted diagnostic summary shown above or alongside symbol docs.
    DiagnosticBanner {
        /// `true` for errors (`severity == 1`), `false` for warnings/info/hints.
        is_error: bool,
        /// Optional diagnostic code such as `"E0308"`.
        code: Option<String>,
        /// Human-readable diagnostic message.
        message: String,
    },
    /// Monospaced code signature or fenced markdown code block.
    CodeBlock {
        /// Optional language tag (for example `"rust"`).
        language: Option<String>,
        /// Code content without outer triple-backtick fences.
        code: String,
    },
    /// Prose markdown/plaintext paragraph line.
    TextLine(String),
}

/// Normalized hover card content ready for edge-clamped overlay rendering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HoverCardModel {
    /// Ordered blocks combining active diagnostics and formatted hover contents.
    pub blocks: Vec<HoverBlock>,
    /// Optional source range associated with the hover symbol.
    pub range: Option<Utf8Range>,
}

/// Formats LSP hover markup and active diagnostics at the cursor into one unified card model.
///
/// Returns `None` when neither diagnostics nor non-empty hover contents are present.
#[must_use]
pub fn format_hover_card(
    hover: Option<&HoverResult>,
    diagnostics: &[&Diagnostic],
) -> Option<HoverCardModel> {
    let mut blocks = Vec::new();
    for diag in diagnostics {
        let message = diag.message().trim();
        if !message.is_empty() {
            blocks.push(HoverBlock::DiagnosticBanner {
                is_error: diag.severity() == Some(1),
                code: diag.code().map(str::to_owned),
                message: message.to_owned(),
            });
        }
    }

    let range = hover.and_then(|h| h.range().cloned());
    if let Some(hover) = hover {
        for content in hover.contents() {
            match content.kind() {
                HoverMarkupKind::Code => {
                    let trimmed = content.value().trim();
                    if !trimmed.is_empty() {
                        blocks.push(HoverBlock::CodeBlock {
                            language: content.language().map(str::to_owned),
                            code: trimmed.to_owned(),
                        });
                    }
                }
                HoverMarkupKind::Markdown => parse_markdown_blocks(content.value(), &mut blocks),
                HoverMarkupKind::PlainText => {
                    for line in content.value().lines() {
                        let trimmed = line.trim();
                        if !trimmed.is_empty() {
                            blocks.push(HoverBlock::TextLine(trimmed.to_owned()));
                        }
                    }
                }
            }
        }
    }

    (!blocks.is_empty()).then_some(HoverCardModel { blocks, range })
}

/// Splits fenced markdown blocks into `CodeBlock` and `TextLine` entries cleanly.
fn parse_markdown_blocks(raw: &str, out: &mut Vec<HoverBlock>) {
    let mut in_fence = false;
    let mut fence_lang: Option<String> = None;
    let mut code_lines = Vec::new();

    for line in raw.lines() {
        let trimmed = line.trim_end_matches('\r');
        if let Some(rest) = trimmed.trim_start().strip_prefix("```") {
            if in_fence {
                let code = code_lines.join("\n");
                if !code.trim().is_empty() {
                    out.push(HoverBlock::CodeBlock {
                        language: fence_lang.take(),
                        code,
                    });
                } else {
                    fence_lang = None;
                }
                code_lines.clear();
                in_fence = false;
            } else {
                let lang = rest.trim();
                fence_lang = (!lang.is_empty()).then(|| lang.to_owned());
                in_fence = true;
            }
            continue;
        }
        if in_fence {
            code_lines.push(trimmed);
        } else {
            let text = trimmed.trim();
            if !text.is_empty() {
                out.push(HoverBlock::TextLine(text.to_owned()));
            }
        }
    }

    if in_fence && !code_lines.is_empty() {
        let code = code_lines.join("\n");
        if !code.trim().is_empty() {
            out.push(HoverBlock::CodeBlock {
                language: fence_lang,
                code,
            });
        }
    }
}

/// One editor navigation target using 1-based line and column coordinates.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NavLocation {
    /// Normalized display/workspace file path.
    pub path: String,
    /// One-based target line number.
    pub line: u64,
    /// One-based target column number.
    pub col: u64,
}

impl NavLocation {
    /// Creates a normalized navigation target.
    #[must_use]
    pub fn new(path: impl Into<String>, line: u64, col: u64) -> Self {
        Self {
            path: normalize_path(&path.into()),
            line: line.max(1),
            col: col.max(1),
        }
    }

    /// Converts an LSP `LocationLink` (0-based coordinates, `file:///` URI) to a `NavLocation`.
    #[must_use]
    pub fn from_location_link(link: &LocationLink) -> Self {
        let path = uri_to_path(link.target_uri());
        let start = link.target_selection_range().start();
        Self::new(
            path,
            (start.line() as u64).saturating_add(1),
            (start.character() as u64).saturating_add(1),
        )
    }
}

/// Bounded back/forward history stack backing `Alt+Left` / `Alt+Right` navigation.
#[derive(Clone, Debug)]
pub struct NavHistory {
    cap: usize,
    back: VecDeque<NavLocation>,
    forward: VecDeque<NavLocation>,
}

impl Default for NavHistory {
    /// Creates a navigation stack capped at [`DEFAULT_NAV_HISTORY_CAP`] (64) entries.
    fn default() -> Self {
        Self::new(DEFAULT_NAV_HISTORY_CAP)
    }
}

impl NavHistory {
    /// Creates a bounded navigation stack retaining at most `cap` entries per direction.
    #[must_use]
    pub const fn new(cap: usize) -> Self {
        Self {
            cap,
            back: VecDeque::new(),
            forward: VecDeque::new(),
        }
    }

    /// Returns whether `Alt+Left` can move to an older location.
    #[must_use]
    pub fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    /// Returns whether `Alt+Right` can move to a newer location.
    #[must_use]
    pub fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// Returns the number of entries in the back stack.
    #[must_use]
    pub fn back_len(&self) -> usize {
        self.back.len()
    }

    /// Returns the number of entries in the forward stack.
    #[must_use]
    pub fn forward_len(&self) -> usize {
        self.forward.len()
    }

    /// Records a jump from `from` to `to`, deduplicating adjacent stops and clearing forward history.
    ///
    /// Returns the normalized destination location so callers can immediately navigate there.
    pub fn record_and_jump(&mut self, from: NavLocation, to: NavLocation) -> NavLocation {
        if self.cap == 0 || from == to {
            return to;
        }
        self.forward.clear();
        if self.back.back() != Some(&from) {
            if self.back.len() >= self.cap {
                self.back.pop_front();
            }
            self.back.push_back(from);
        }
        to
    }

    /// Moves one step back (`Alt+Left`), saving `current` onto the forward stack.
    pub fn navigate_back(&mut self, current: NavLocation) -> Option<NavLocation> {
        let target = self.back.pop_back()?;
        if self.cap > 0 && self.forward.back() != Some(&current) {
            if self.forward.len() >= self.cap {
                self.forward.pop_front();
            }
            self.forward.push_back(current);
        }
        Some(target)
    }

    /// Moves one step forward (`Alt+Right`), saving `current` onto the back stack.
    pub fn navigate_forward(&mut self, current: NavLocation) -> Option<NavLocation> {
        let target = self.forward.pop_back()?;
        if self.cap > 0 && self.back.back() != Some(&current) {
            if self.back.len() >= self.cap {
                self.back.pop_front();
            }
            self.back.push_back(current);
        }
        Some(target)
    }

    /// Clears both history stacks (for example when switching workspaces).
    pub fn clear(&mut self) {
        self.back.clear();
        self.forward.clear();
    }
}

/// Converts a `file://` URI into a clean slash-normalized filesystem path.
fn uri_to_path(uri: &str) -> String {
    let stripped = uri
        .strip_prefix("file:///")
        .or_else(|| uri.strip_prefix("file://"))
        .unwrap_or(uri);
    let normalized = normalize_path(stripped);
    #[cfg(not(windows))]
    {
        if uri.starts_with("file:///") && !normalized.starts_with('/') {
            return format!("/{normalized}");
        }
    }
    normalized
}

/// Normalizes Windows directory separators to forward slashes for deduplication.
fn normalize_path(raw: &str) -> String {
    raw.replace('\\', "/")
}
