// @author kongweiguang
#![deny(unsafe_code)]

//! Six-channel `OutputHub` with `20,000`-line rings, `4 KiB` single-line truncation guard,
//! and a strictly read-only projection for `OutputChannel::Git` over shared `GitConsoleLog`.

use std::collections::VecDeque;

use kode_git::GitConsoleEntry;

/// Maximum lines retained inside each non-Git `OutputRingBuffer`.
pub(crate) const OUTPUT_CHANNEL_CAPACITY: usize = 20_000;
/// Maximum UTF-8 bytes kept from a single log line before appending `... [truncated]`.
pub(crate) const MAX_OUTPUT_LINE_BYTES: usize = 4 * 1024;
/// Suffix appended when an oversized log line is soft-truncated at [`MAX_OUTPUT_LINE_BYTES`].
pub(crate) const TRUNCATED_SUFFIX: &str = " ... [truncated]";

/// The six canonical Output panel channels (`kode/14` §4.3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum OutputChannel {
    #[default]
    Git,
    Lsp,
    Search,
    Tasks,
    PluginHost,
    System,
}

impl OutputChannel {
    pub(crate) const ALL: [Self; 6] = [
        Self::Git,
        Self::Lsp,
        Self::Search,
        Self::Tasks,
        Self::PluginHost,
        Self::System,
    ];

    /// Returns the human-readable channel label displayed in the Output toolbar.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Git => "Git",
            Self::Lsp => "LSP",
            Self::Search => "Search",
            Self::Tasks => "Tasks",
            Self::PluginHost => "Plugin Host",
            Self::System => "System",
        }
    }
}

/// Severity filter tag attached to each Output line.
#[cfg_attr(not(test), allow(dead_code, reason = "Logged by OutputChannel writers."))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum OutputLevel {
    Trace,
    #[default]
    Info,
    Warn,
    Error,
}

impl OutputLevel {
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Trace => "TRACE",
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }
}

/// One formatted log row inside an Output channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OutputLine {
    pub(crate) timestamp_ms: u64,
    pub(crate) level: OutputLevel,
    pub(crate) message: String,
    pub(crate) location: Option<(String, u64, u64)>,
}

impl OutputLine {
    /// Formats this row as `[HH:MM:SS.mmm] [LEVEL] <message>`.
    #[must_use]
    pub(crate) fn format_display(&self) -> String {
        let total_secs = self.timestamp_ms / 1_000;
        let ms = self.timestamp_ms % 1_000;
        let secs = total_secs % 60;
        let mins = (total_secs / 60) % 60;
        let hours = (total_secs / 3_600) % 24;
        format!(
            "[{hours:02}:{mins:02}:{secs:02}.{ms:03}] [{}] {}",
            self.level.label(),
            self.message
        )
    }
}

/// Bounded FIFO ring buffer storing up to `capacity` lines for one non-Git channel.
#[derive(Clone, Debug)]
pub(crate) struct OutputRingBuffer {
    pub(crate) capacity: usize,
    pub(crate) lines: VecDeque<OutputLine>,
    pub(crate) revision: u64,
}

#[cfg_attr(not(test), allow(dead_code, reason = "Driven by Output toolbar actions and subsystem writers."))]
impl OutputRingBuffer {
    /// Creates a bounded ring buffer with the supplied capacity (clamped `>= 1`).
    #[must_use]
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            lines: VecDeque::new(),
            revision: 0,
        }
    }

    /// Appends one line with UTF-8-safe `4 KiB` truncation and `path:line:col` extraction.
    pub(crate) fn push(&mut self, timestamp_ms: u64, level: OutputLevel, raw_message: &str) {
        let message = truncate_output_line(raw_message);
        let location = parse_inline_location(&message);
        self.lines.push_back(OutputLine {
            timestamp_ms,
            level,
            message,
            location,
        });
        while self.lines.len() > self.capacity {
            let _ = self.lines.pop_front();
        }
        self.revision = self.revision.saturating_add(1);
    }

    /// Clears all buffered lines and advances the revision token.
    pub(crate) fn clear(&mut self) {
        self.lines.clear();
        self.revision = self.revision.saturating_add(1);
    }

    #[must_use]
    pub(crate) fn len(&self) -> usize {
        self.lines.len()
    }
}

/// Six-channel log hub whose `Git` channel projects read-only from shared `GitConsoleLog`.
#[cfg_attr(not(test), allow(dead_code, reason = "Driven by Output toolbar toggles and subsystem writers."))]
#[derive(Clone, Debug)]
pub(crate) struct OutputHub {
    pub(crate) active_channel: OutputChannel,
    pub(crate) min_level: OutputLevel,
    pub(crate) search_query: String,
    #[allow(dead_code, reason = "Bound by Output toolbar wrap and tail-lock toggles.")]
    pub(crate) word_wrap: bool,
    #[allow(dead_code, reason = "Bound by Output toolbar wrap and tail-lock toggles.")]
    pub(crate) tail_lock: bool,
    lsp: OutputRingBuffer,
    search: OutputRingBuffer,
    tasks: OutputRingBuffer,
    plugin_host: OutputRingBuffer,
    system: OutputRingBuffer,
}

impl Default for OutputHub {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg_attr(not(test), allow(dead_code, reason = "Driven by Output toolbar actions and subsystem writers."))]
impl OutputHub {
    /// Creates a hub seeded with an initial System entry confirming live persistence.
    #[must_use]
    pub(crate) fn new_initialized() -> Self {
        let mut hub = Self::new();
        hub.push(
            OutputChannel::System,
            OutputLevel::Info,
            0,
            "OutputHub initialized (Git channel projects shared GitConsoleLog)",
        );
        hub
    }

    /// Creates a hub with five `20,000`-line rings; `Git` stays zero-copy read-only over `GitConsoleLog`.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            active_channel: OutputChannel::Git,
            min_level: OutputLevel::Trace,
            search_query: String::new(),
            word_wrap: false,
            tail_lock: true,
            lsp: OutputRingBuffer::new(OUTPUT_CHANNEL_CAPACITY),
            search: OutputRingBuffer::new(OUTPUT_CHANNEL_CAPACITY),
            tasks: OutputRingBuffer::new(OUTPUT_CHANNEL_CAPACITY),
            plugin_host: OutputRingBuffer::new(OUTPUT_CHANNEL_CAPACITY),
            system: OutputRingBuffer::new(OUTPUT_CHANNEL_CAPACITY),
        }
    }

    /// Writes one log line to a non-Git channel (`Git` is strictly read-only over `GitConsoleLog`).
    pub(crate) fn push(
        &mut self,
        channel: OutputChannel,
        level: OutputLevel,
        timestamp_ms: u64,
        message: &str,
    ) -> bool {
        let Some(ring) = self.ring_mut(channel) else {
            return false;
        };
        ring.push(timestamp_ms, level, message);
        true
    }

    /// Clears a mutable channel buffer; returns `false` for read-only `OutputChannel::Git`.
    pub(crate) fn clear_channel(&mut self, channel: OutputChannel) -> bool {
        let Some(ring) = self.ring_mut(channel) else {
            return false;
        };
        ring.clear();
        true
    }

    /// Returns the buffered line count for a non-Git channel (`0` when reading `Git`).
    #[must_use]
    pub(crate) fn channel_len(&self, channel: OutputChannel) -> usize {
        self.ring(channel).map_or(0, OutputRingBuffer::len)
    }

    /// Returns filtered rows for `channel`, projecting `Git` straight from shared `git_entries`.
    #[must_use]
    pub(crate) fn filtered_lines(
        &self,
        channel: OutputChannel,
        git_entries: &[GitConsoleEntry],
    ) -> Vec<OutputLine> {
        let needle = self.search_query.trim().to_ascii_lowercase();
        let matches = |line: &OutputLine| {
            line.level >= self.min_level
                && (needle.is_empty() || line.message.to_ascii_lowercase().contains(&needle))
        };
        if channel == OutputChannel::Git {
            return project_git_console(git_entries)
                .into_iter()
                .filter(matches)
                .collect();
        }
        let Some(ring) = self.ring(channel) else {
            return Vec::new();
        };
        ring.lines
            .iter()
            .filter(|line| matches(line))
            .cloned()
            .collect()
    }

    /// Formats all filtered rows of `channel` for `Copy All`.
    #[must_use]
    pub(crate) fn copy_channel_text(
        &self,
        channel: OutputChannel,
        git_entries: &[GitConsoleEntry],
    ) -> String {
        self.filtered_lines(channel, git_entries)
            .into_iter()
            .map(|line| line.format_display())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn ring(&self, channel: OutputChannel) -> Option<&OutputRingBuffer> {
        match channel {
            OutputChannel::Git => None,
            OutputChannel::Lsp => Some(&self.lsp),
            OutputChannel::Search => Some(&self.search),
            OutputChannel::Tasks => Some(&self.tasks),
            OutputChannel::PluginHost => Some(&self.plugin_host),
            OutputChannel::System => Some(&self.system),
        }
    }

    #[cfg_attr(not(test), allow(dead_code, reason = "Reserved for Output toolbar read-only ring updates."))]
    fn ring_mut(&mut self, channel: OutputChannel) -> Option<&mut OutputRingBuffer> {
        match channel {
            OutputChannel::Git => None,
            OutputChannel::Lsp => Some(&mut self.lsp),
            OutputChannel::Search => Some(&mut self.search),
            OutputChannel::Tasks => Some(&mut self.tasks),
            OutputChannel::PluginHost => Some(&mut self.plugin_host),
            OutputChannel::System => Some(&mut self.system),
        }
    }
}

/// Read-only projection mapping shared `kode_git::GitConsoleEntry` records into `OutputLine`s.
#[must_use]
pub(crate) fn project_git_console(entries: &[GitConsoleEntry]) -> Vec<OutputLine> {
    entries
        .iter()
        .map(|entry| {
            let level = match entry.exit_code {
                Some(0) | None => OutputLevel::Info,
                Some(_) => OutputLevel::Error,
            };
            let code_label = entry
                .exit_code
                .map_or_else(|| "running".to_owned(), |c| format!("exit {c}"));
            let raw = if entry.stderr_redacted.is_empty() {
                format!(
                    "[{}] {} ({}ms, {})",
                    entry.repo_name, entry.command_label, entry.duration_ms, code_label
                )
            } else {
                format!(
                    "[{}] {} ({}ms, {}) | {}",
                    entry.repo_name,
                    entry.command_label,
                    entry.duration_ms,
                    code_label,
                    entry.stderr_redacted
                )
            };
            let message = truncate_output_line(&raw);
            let location = parse_inline_location(&message);
            OutputLine {
                timestamp_ms: entry.timestamp_ms,
                level,
                message,
                location,
            }
        })
        .collect()
}

/// Truncates any single log line above [`MAX_OUTPUT_LINE_BYTES`] on a valid UTF-8 boundary.
#[must_use]
pub(crate) fn truncate_output_line(raw: &str) -> String {
    if raw.len() <= MAX_OUTPUT_LINE_BYTES {
        return raw.to_owned();
    }
    let mut end = MAX_OUTPUT_LINE_BYTES;
    while end > 0 && !raw.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = String::with_capacity(end + TRUNCATED_SUFFIX.len());
    out.push_str(&raw[..end]);
    out.push_str(TRUNCATED_SUFFIX);
    out
}

/// Extracts an optional `path:line:col` jump target embedded inside a log line.
fn parse_inline_location(message: &str) -> Option<(String, u64, u64)> {
    for token in message.split_whitespace() {
        let trimmed = token.trim_matches(|c: char| matches!(c, '(' | ')' | ',' | ';' | '"' | '\''));
        let mut parts = trimmed.rsplitn(3, ':');
        let col_str = parts.next()?;
        let line_str = parts.next()?;
        let path = parts.next()?;
        if let (Ok(line), Ok(col)) = (line_str.parse::<u64>(), col_str.parse::<u64>())
            && !path.is_empty()
            && line > 0
            && (path.contains('/') || path.contains('\\') || path.contains('.'))
        {
            return Some((path.to_owned(), line, col.max(1)));
        }
    }
    None
}
