// @author kongweiguang

//! Streaming NUL/0x1E `git log -z` paging, doubling prefetch, file/line history, and debouncer.

use std::ffi::OsString;

use super::{GitLogFilter, RawCommitRecord};
use crate::git::{GitCliRepo, GitError, GitObjectId, ObjectFormat};

/// Initial commit batch size fetched when opening Git Log or resetting filters.
pub const INITIAL_LOG_BATCH: usize = 500;
/// Automatic in-memory commit window cap before requiring explicit older-history loads.
pub const MAX_LOG_WINDOW: usize = 20_000;
/// Trigger prefetching when scroll position enters this many rows of the loaded tail.
pub const LOG_PREFETCH_ROWS: usize = 100;
/// Filter bar keystroke debounce interval in milliseconds.
pub const LOG_FILTER_DEBOUNCE_MS: u64 = 300;
/// Explicit older-history page step beyond `MAX_LOG_WINDOW`.
pub const LOG_LOAD_OLDER_STEP: usize = 5_000;

/// Machine-readable NUL/RS format string immune to newlines, pipes, and Unicode in subjects.
pub const STREAM_LOG_FORMAT: &str = "--pretty=format:%H%x1e%P%x1e%an%x1e%ae%x1e%at%x1e%s%x1e%D%x00";

/// Computes the next doubling batch size (`500 -> 1000 -> 2000 -> ... -> 20_000`).
#[must_use]
pub const fn next_doubling_batch(current_batch: usize) -> usize {
    if current_batch == 0 {
        return INITIAL_LOG_BATCH;
    }
    let doubled = current_batch.saturating_mul(2);
    if doubled > MAX_LOG_WINDOW {
        MAX_LOG_WINDOW
    } else if doubled < INITIAL_LOG_BATCH {
        INITIAL_LOG_BATCH
    } else {
        doubled
    }
}

/// Returns `true` when scrolling near the loaded tail should prefetch the next doubling page.
#[must_use]
pub const fn should_prefetch_more(
    scroll_offset: usize,
    visible_rows: usize,
    loaded_len: usize,
    has_more: bool,
) -> bool {
    if !has_more || loaded_len >= MAX_LOG_WINDOW {
        return false;
    }
    let bottom = scroll_offset.saturating_add(visible_rows);
    loaded_len.saturating_sub(bottom) <= LOG_PREFETCH_ROWS
}

/// Builds shell-free `git log -z` arguments with backup-ref exclusion and literal pathspecs.
#[must_use]
pub fn build_stream_log_args(
    skip: usize,
    max_count: usize,
    filter: &GitLogFilter,
) -> Vec<OsString> {
    let bounded = max_count.clamp(1, MAX_LOG_WINDOW);
    let mut args = vec![
        OsString::from("log"),
        OsString::from("--topo-order"),
        OsString::from("--decorate-refs-exclude=refs/kode-backup/*"),
        OsString::from("--decorate-refs-exclude=refs/kode-backups/*"),
        OsString::from(STREAM_LOG_FORMAT),
        OsString::from(format!("--skip={skip}")),
        OsString::from(format!("--max-count={bounded}")),
    ];
    let query = filter.query.trim();
    if !query.is_empty() && !is_hex_prefix(query) {
        args.push(OsString::from(format!("--grep={query}")));
        if !filter.case_sensitive {
            args.push(OsString::from("--regexp-ignore-case"));
        }
        if !filter.regex {
            args.push(OsString::from("--fixed-strings"));
        }
    }
    if let Some(author) = filter.author.as_deref().filter(|s| !s.trim().is_empty()) {
        args.push(OsString::from(format!("--author={}", author.trim())));
        if !filter.case_sensitive {
            args.push(OsString::from("--regexp-ignore-case"));
        }
    }
    if let Some(from) = filter.date_from.as_deref().filter(|s| !s.trim().is_empty()) {
        args.push(OsString::from(format!("--since={}", from.trim())));
    }
    if let Some(to) = filter.date_to.as_deref().filter(|s| !s.trim().is_empty()) {
        args.push(OsString::from(format!("--until={}", to.trim())));
    }
    if let Some(branch) = filter.branch.as_deref().filter(|s| !s.trim().is_empty()) {
        args.push(OsString::from(branch.trim()));
    } else {
        // Exclude internal backup refs from traversal reachability so reset backups stay hidden.
        args.push(OsString::from("--exclude=refs/kode-backup/*"));
        args.push(OsString::from("--exclude=refs/kode-backups/*"));
        args.push(OsString::from("--all"));
    }
    if let Some(path) = filter.path.as_deref().filter(|s| !s.trim().is_empty()) {
        args.push(OsString::from("--"));
        args.push(OsString::from(path.trim()));
    }
    args
}

/// Parses NUL-terminated, `0x1E`-separated `git log -z` bytes without trimming stdout.
pub fn parse_stream_log_nul(
    raw: &[u8],
    format: ObjectFormat,
) -> Result<Vec<RawCommitRecord>, GitError> {
    let mut records = Vec::new();
    for chunk in raw.split(|&b| b == 0) {
        if chunk.is_empty() {
            continue;
        }
        // Git inserts a single `\n` between `-z`-delimited pretty records when using `%x00`.
        let record_bytes = chunk.strip_prefix(b"\n").unwrap_or(chunk);
        if record_bytes.is_empty() {
            continue;
        }
        let text = String::from_utf8_lossy(record_bytes);
        let fields: Vec<&str> = text.split('\x1e').collect();
        if fields.len() < 7 {
            return Err(GitError::InvalidGitOutput { command: "git log" });
        }
        let oid = GitObjectId::parse(fields[0].to_owned(), format)?;
        let parents = fields[1]
            .split(' ')
            .filter(|part| !part.is_empty())
            .map(|part| GitObjectId::parse(part.to_owned(), format))
            .collect::<Result<Vec<_>, _>>()?;
        let timestamp = fields[4].parse::<i64>().unwrap_or(0);
        let date = format_unix_date(timestamp);
        let refs = fields[6]
            .split(',')
            .map(str::trim)
            .filter(|item| !item.is_empty())
            .map(ToOwned::to_owned)
            .collect();
        records.push(RawCommitRecord {
            oid,
            parents,
            author: fields[2].to_owned(),
            author_email: fields[3].to_owned(),
            timestamp,
            date,
            subject: fields[5].to_owned(),
            refs,
        });
    }
    Ok(records)
}

/// Loads one streaming page from `repo` using literal pathspecs and NUL/0x1E framing.
pub fn load_stream_page(
    repo: &GitCliRepo,
    skip: usize,
    max_count: usize,
    filter: &GitLogFilter,
) -> Result<(Vec<RawCommitRecord>, bool), GitError> {
    let args = build_stream_log_args(skip, max_count, filter);
    let requested = max_count.clamp(1, MAX_LOG_WINDOW);
    let raw = run_literal_git_log(repo, &args)?;
    let parsed = parse_stream_log_nul(&raw, repo.object_format())?;
    let has_more = parsed.len() == requested;
    Ok((parsed, has_more))
}

/// Loads single-file history with optional `--follow` rename tracking.
pub fn load_file_history(
    repo: &GitCliRepo,
    path: &str,
    follow: bool,
    max_count: usize,
) -> Result<Vec<RawCommitRecord>, GitError> {
    let mut args = vec![
        OsString::from("log"),
        OsString::from("--topo-order"),
        OsString::from("--decorate-refs-exclude=refs/kode-backup/*"),
        OsString::from(STREAM_LOG_FORMAT),
        OsString::from(format!("--max-count={}", max_count.clamp(1, MAX_LOG_WINDOW))),
    ];
    if follow {
        args.push(OsString::from("--follow"));
    }
    args.push(OsString::from("--"));
    args.push(OsString::from(path));
    let raw = run_literal_git_log(repo, &args)?;
    parse_stream_log_nul(&raw, repo.object_format())
}

/// Loads line-range evolution history via `git log -L start,end:file --no-patch`.
pub fn load_selection_history(
    repo: &GitCliRepo,
    path: &str,
    start_line: usize,
    end_line: usize,
    max_count: usize,
) -> Result<Vec<RawCommitRecord>, GitError> {
    let first = start_line.max(1);
    let last = end_line.max(first);
    let args = vec![
        OsString::from("log"),
        OsString::from("--no-patch"),
        OsString::from(STREAM_LOG_FORMAT),
        OsString::from(format!("--max-count={}", max_count.clamp(1, MAX_LOG_WINDOW))),
        OsString::from(format!("-L{first},{last}:{path}")),
    ];
    let raw = run_literal_git_log(repo, &args)?;
    parse_stream_log_nul(&raw, repo.object_format())
}

fn run_literal_git_log(repo: &GitCliRepo, args: &[OsString]) -> Result<Vec<u8>, GitError> {
    let output = crate::git::command::run(repo.worktree_dir(), args, None, None, "git log")?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    // Unborn repositories have no commits yet; surface empty history rather than an error.
    if stderr.contains("does not have any commits yet") {
        return Ok(Vec::new());
    }
    Err(GitError::CommandFailed {
        command: "git log",
        status: output.status.code(),
        stderr: crate::log_graph::redact_sensitive_text(stderr.trim()),
    })
}

/// Deterministic `300ms` filter debouncer with generation cancellation tracking.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilterDebouncer {
    pending_query: Option<String>,
    deadline_ms: Option<u64>,
    generation: u64,
    debounce_ms: u64,
}

impl FilterDebouncer {
    /// Creates a debouncer configured with `LOG_FILTER_DEBOUNCE_MS` (`300ms`).
    #[must_use]
    pub const fn new() -> Self {
        Self::with_delay_ms(LOG_FILTER_DEBOUNCE_MS)
    }

    /// Creates a debouncer with an explicit delay in milliseconds.
    #[must_use]
    pub const fn with_delay_ms(debounce_ms: u64) -> Self {
        Self {
            pending_query: None,
            deadline_ms: None,
            generation: 0,
            debounce_ms,
        }
    }

    /// Returns the monotonic generation assigned to the latest query update.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns the pending query text awaiting debounce expiry, if any.
    #[must_use]
    pub fn pending_query(&self) -> Option<&str> {
        self.pending_query.as_deref()
    }

    /// Records a keystroke, cancelling any prior pending timer and advancing `generation`.
    pub fn on_keystroke(&mut self, query: String, now_ms: u64) -> u64 {
        self.generation = self.generation.saturating_add(1);
        self.pending_query = Some(query);
        self.deadline_ms = Some(now_ms.saturating_add(self.debounce_ms));
        self.generation
    }

    /// Returns `(generation, query)` once the debounce window has elapsed at `now_ms`.
    pub fn poll_due(&mut self, now_ms: u64) -> Option<(u64, String)> {
        let deadline = self.deadline_ms?;
        if now_ms < deadline {
            return None;
        }
        self.deadline_ms = None;
        let query = self.pending_query.take()?;
        Some((self.generation, query))
    }

    /// Immediately dispatches any pending query (for example when pressing `Enter`).
    pub fn flush_now(&mut self) -> Option<(u64, String)> {
        self.deadline_ms = None;
        let query = self.pending_query.take()?;
        Some((self.generation, query))
    }

    /// Cancels any pending debounced search without clearing `generation`.
    pub fn cancel(&mut self) {
        self.deadline_ms = None;
        self.pending_query = None;
    }
}

fn is_hex_prefix(query: &str) -> bool {
    (4..=40).contains(&query.len()) && query.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Converts Unix epoch seconds into compact `YYYY-MM-DD HH:mm` without pulling in a date crate.
fn format_unix_date(epoch_secs: i64) -> String {
    let days = epoch_secs.div_euclid(86_400);
    let secs_of_day = epoch_secs.rem_euclid(86_400);
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    // Howard Hinnant's civil-from-days algorithm.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02} {hour:02}:{minute:02}")
}
