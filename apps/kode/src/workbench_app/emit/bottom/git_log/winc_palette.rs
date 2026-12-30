// @author kongweiguang

//! Theme-derived Winc palette helpers for the 1:1 bottom Git Log panel.

use kode_core::i18n::ArgValue;
use kpui::types::Color;

use crate::workbench_app::i18n::{tr, tr_args, tr_count};
use crate::workbench_app::theme::ThemeColors;

/// Alpha applied to non-selected commit graph lines so the active line stands out clearly.
pub(crate) const GRAPH_FADED_ALPHA: f32 = 0.55;

/// Shared deterministic 10-color repository badge palette (matches Commit Panel & Branch Popup).
pub(crate) const GIT_REPO_BADGE_PALETTE: [u32; 10] = [
    0xFF4D8A5A, 0xFF6E63B5, 0xFF3F8E85, 0xFF8C539E, 0xFF8D5E46,
    0xFF8A7643, 0xFF8A566B, 0xFF2B8C5B, 0xFF4C7BBF, 0xFF7D6E5D,
];

/// Warm amber color used for `HEAD`, active local tag marks, and favorite stars.
pub(crate) const AMBER_TAG_COLOR: Color = Color::from_rgba8_unpremultiplied(0xE0, 0xA8, 0x4C, 0xFF);
/// Teal color used for paired/local ref icons inside subtle dark bordered pills.
pub(crate) const TEAL_REF_COLOR: Color = Color::from_rgba8_unpremultiplied(0x3F, 0x8E, 0x85, 0xFF);
/// Vivid blue selection fill matching the dark reference selected commit row.
pub(crate) const VIVID_SELECT_BG: Color = Color::from_rgba8_unpremultiplied(0x2E, 0x43, 0x6E, 0xFF);

/// Returns the active selected-row background matching `log_styles::interactive_log_row`.
///
/// Dark polarity uses the deep navy highlight (`#2E436E`), while Light polarity uses the pale
/// `list_selected_focused` token so dark text remains crisp and high-contrast.
#[must_use]
pub(crate) const fn selected_log_row_bg(is_dark: bool, colors: ThemeColors) -> Color {
    if is_dark {
        VIVID_SELECT_BG
    } else {
        colors.active_row
    }
}

/// Returns the high-contrast primary text style for a selected Git Log row in either polarity.
#[must_use]
pub(crate) const fn selected_log_primary_style(
    styles: &crate::workbench_app::chrome::ChromeStyles,
    is_dark: bool,
) -> kpui::prelude::StyleId {
    if is_dark {
        styles.text.white
    } else {
        styles.text.body
    }
}

/// Returns the high-contrast secondary text style for a selected Git Log row in either polarity.
#[must_use]
pub(crate) const fn selected_log_secondary_style(
    styles: &crate::workbench_app::chrome::ChromeStyles,
    is_dark: bool,
) -> kpui::prelude::StyleId {
    if is_dark {
        styles.text.body
    } else {
        styles.text.muted
    }
}
/// Reference active underline / accent highlight blue.
#[allow(dead_code, reason = "Shared reference highlight constant")]
pub(crate) const ACCENT_BLUE: Color = Color::from_rgba8_unpremultiplied(0x35, 0x74, 0xF0, 0xFF);

/// Deterministically hashes a repository name to its fallback `0xAARRGGBB` badge color.
#[must_use]
pub(crate) fn repo_badge_color_u32(repo_name: &str) -> u32 {
    let mut h: u32 = 2_166_136_261;
    for b in repo_name.bytes() {
        h ^= u32::from(b.to_ascii_lowercase());
        h = h.wrapping_mul(16_777_619);
    }
    GIT_REPO_BADGE_PALETTE[(h as usize) % GIT_REPO_BADGE_PALETTE.len()]
}

/// Assigns a zero-collision palette color by sorting unique lowercase workspace repo names.
#[must_use]
pub(crate) fn repo_badge_color_u32_in_workspace(repo_name: &str, all_repo_names: &[String]) -> u32 {
    if all_repo_names.is_empty() {
        return repo_badge_color_u32(repo_name);
    }
    let target = repo_name.to_ascii_lowercase();
    let mut sorted: Vec<String> = all_repo_names
        .iter()
        .map(|name| name.to_ascii_lowercase())
        .collect();
    sorted.sort();
    sorted.dedup();
    if let Ok(idx) = sorted.binary_search(&target) {
        GIT_REPO_BADGE_PALETTE[idx % GIT_REPO_BADGE_PALETTE.len()]
    } else {
        repo_badge_color_u32(repo_name)
    }
}

/// Converts a `0xAARRGGBB` packed color into `kpui::types::Color`.
#[must_use]
pub(crate) fn argb_to_color(argb: u32) -> Color {
    let a = ((argb >> 24) & 0xFF) as u8;
    let r = ((argb >> 16) & 0xFF) as u8;
    let g = ((argb >> 8) & 0xFF) as u8;
    let b = (argb & 0xFF) as u8;
    Color::from_rgba8_unpremultiplied(r, g, b, a)
}

/// Converts a repository name to its deterministic `kpui::types::Color` badge color.
#[allow(dead_code, reason = "Retained single-repo fallback badge helper")]
#[must_use]
pub(crate) fn repo_badge_color(repo_name: &str) -> Color {
    argb_to_color(repo_badge_color_u32(repo_name))
}

/// Converts a repository name to its collision-free workspace palette color.
#[must_use]
pub(crate) fn repo_badge_color_in_workspace(repo_name: &str, all_repo_names: &[String]) -> Color {
    argb_to_color(repo_badge_color_u32_in_workspace(repo_name, all_repo_names))
}

/// Collects all known workspace repository names from multi-repo UI state or Git Log state.
pub(crate) fn collect_workspace_repo_names(
    context: &crate::workbench_app::emit::common::RenderContext<'_>,
) -> Vec<String> {
    if !context.shell.w6.git_multi.repos.is_empty() {
        return context
            .shell
            .w6
            .git_multi
            .repos
            .iter()
            .map(|r| r.name.clone())
            .collect();
    }
    context.view.git_log.all_repo_names.clone()
}

/// Formats a Git timestamp string strictly as `YYYY-MM-DD HH:mm` for dense table alignment.
#[must_use]
pub(crate) fn format_full_timestamp(raw_date: &str) -> String {
    let mut tokens = raw_date.split_whitespace();
    let date_part = tokens.next().unwrap_or(raw_date);
    let time_part = tokens.next().unwrap_or("");
    let hhmm = time_part.get(0..5).unwrap_or("");
    if date_part.len() >= 10 && !hhmm.is_empty() {
        format!("{} {hhmm}", &date_part[0..10])
    } else if date_part.len() >= 10 {
        date_part[0..10].to_owned()
    } else {
        date_part.chars().take(16).collect()
    }
}

/// Resolved Winc color slots derived from the active Kode theme (`Dark` or `Light`).
#[allow(dead_code, reason = "Full theme-derived palette table retained for sub-emitters")]
#[derive(Clone, Copy, Debug)]
pub(crate) struct WincLogPalette {
    pub(crate) is_dark: bool,
    pub(crate) bg: Color,
    pub(crate) selected_bg: Color,
    pub(crate) separator: Color,
    pub(crate) text: Color,
    pub(crate) text_muted: Color,
    pub(crate) text_dim: Color,
    pub(crate) accent: Color,
    pub(crate) text_on_accent: Color,
    pub(crate) warning: Color,
    pub(crate) added: Color,
    pub(crate) deleted: Color,
    pub(crate) badges: [(Color, Color); 8],
}

impl WincLogPalette {
    /// Builds the palette directly from the active `ThemeColors` token table.
    #[must_use]
    pub(crate) const fn from_theme(colors: ThemeColors, is_dark: bool) -> Self {
        Self {
            is_dark,
            bg: colors.card,
            selected_bg: colors.active_row,
            separator: colors.divider,
            text: colors.text_body,
            text_muted: colors.text_muted,
            text_dim: colors.text_dim,
            accent: colors.accent,
            text_on_accent: Color::WHITE,
            warning: colors.warn,
            added: colors.git_a,
            deleted: colors.git_d,
            badges: colors.project_badges,
        }
    }

    /// Returns the avatar `(fill, ink)` pair using djb2 email hashing.
    #[must_use]
    pub(crate) fn avatar_colors(&self, email: &str) -> (Color, Color) {
        let hash = email
            .bytes()
            .fold(5381_u32, |acc, byte| acc.wrapping_mul(33) ^ u32::from(byte));
        self.badges[(hash as usize) % self.badges.len()]
    }
}

/// Premixes a translucent foreground color onto an opaque background so adjacent row segments
/// never double-darken where their endpoints meet.
#[must_use]
pub(crate) fn blend_over(background: Color, foreground: Color) -> Color {
    let [br, bg, bb, ba] = background.to_rgba8_premul();
    let [fr, fg, fb, fa] = foreground.to_rgba8_premul();
    let alpha = f32::from(fa) / 255.0;
    let inv = 1.0 - alpha;
    let mix = |f: u8, b: u8| ((f32::from(f) + f32::from(b) * inv).round().clamp(0.0, 255.0)) as u8;
    let out_a = ((f32::from(fa) + f32::from(ba) * inv).round().clamp(0.0, 255.0)) as u8;
    Color::from_rgba8_unpremultiplied(mix(fr, br), mix(fg, bg), mix(fb, bb), out_a)
}

/// Formats a Unicode minus sign (`U+2212`) count matching diffstat typography.
#[allow(dead_code, reason = "Retained diffstat typography helper")]
#[must_use]
pub(crate) fn format_removed(count: u64) -> String {
    format!("\u{2212}{count}")
}

/// Formats a commit count with localized singular/plural phrasing.
#[must_use]
pub(crate) fn format_commit_count(count: usize, has_more: bool) -> String {
    if has_more {
        tr_args(
            "git-log-commit-count-more",
            &[("count", ArgValue::Int(count as i64))],
        )
    } else {
        tr_count("git-log-commit-count", count as i64)
    }
}

/// Computes a compact Winc-style relative timestamp hint when more informative than a raw date.
#[allow(dead_code, reason = "Retained helper for compact tooltip and relative-date formatting")]
#[must_use]
pub(crate) fn relative_time_hint(author_date: &str, now_epoch_secs: i64) -> Option<String> {
    let date_part = author_date.split_whitespace().next()?;
    let mut parts = date_part.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    let commit_days = days_from_civil(year, month, day);
    let now_days = now_epoch_secs.div_euclid(86_400);
    let diff = now_days - commit_days;
    if diff < 0 {
        None
    } else if diff == 0 {
        Some(tr("git-log-time-today"))
    } else if diff == 1 {
        Some(tr("git-log-time-yesterday"))
    } else if diff < 30 {
        Some(tr_count("git-log-time-days-ago", diff))
    } else if diff < 365 {
        Some(tr_count("git-log-time-months-ago", diff / 30))
    } else {
        None
    }
}

/// Formats a commit timestamp for Winc's right-aligned monospace Date column.
#[allow(dead_code, reason = "Retained for relative list-time formatting; rows use YYYY-MM-DD HH:mm")]
#[must_use]
pub(crate) fn format_list_time(raw_date: &str, now_epoch_secs: i64) -> String {
    let mut tokens = raw_date.split_whitespace();
    let date_part = tokens.next().unwrap_or(raw_date);
    let time_part = tokens.next().unwrap_or("");
    let hhmm = time_part.get(0..5).unwrap_or("");
    let mut parts = date_part.split('-');
    let (Some(y_s), Some(m_s), Some(d_s)) = (parts.next(), parts.next(), parts.next()) else {
        return date_part.chars().take(10).collect();
    };
    let (Ok(year), Ok(month), Ok(day)) = (
        y_s.parse::<i64>(),
        m_s.parse::<u32>(),
        d_s.parse::<u32>(),
    ) else {
        return date_part.chars().take(10).collect();
    };
    let commit_days = days_from_civil(year, month, day);
    let now_days = now_epoch_secs.div_euclid(86_400);
    let diff = now_days - commit_days;
    if diff == 0 && !hhmm.is_empty() {
        format!("{} {hhmm}", tr("git-log-time-today"))
    } else if diff == 1 && !hhmm.is_empty() {
        format!("{} {hhmm}", tr("git-log-time-yest-short"))
    } else {
        let now_year = civil_year_from_days(now_days);
        if year == now_year && !hhmm.is_empty() {
            format!("{month:02}-{day:02} {hhmm}")
        } else {
            format!("{year:04}-{month:02}-{day:02}")
        }
    }
}

/// Howard Hinnant's civil-date to Unix day conversion.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = u64::from(month);
    let d = u64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

/// Returns the UTC Gregorian year corresponding to Unix day count `days`.
#[allow(dead_code, reason = "Used by retained format_list_time helper")]
fn civil_year_from_days(days: i64) -> i64 {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let mut year = yoe as i64 + era * 400;
    if month <= 2 {
        year += 1;
    }
    year
}
