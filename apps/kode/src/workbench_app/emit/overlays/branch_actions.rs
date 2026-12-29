// @author kongweiguang
#![deny(unsafe_code)]

//! Branch picker ranking, virtual window sizing, and row action emitters (`Favorite`, `Merge`, `Rebase`, `Delete`).

use kode_core::i18n::ArgValue;
use kode_git::{BranchEntry, score_branch_query};
use kpui::prelude::{NodeKey, SlotWriter};

use crate::workbench_app::chrome::tokens::{BRANCH_PICKER_MAX_HEIGHT_PX, BRANCH_ROW_HEIGHT_PX};
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::tr_args;

/// Deterministic inner content width of the branch popover list, matching the IDEA popup grid.
pub(crate) const BRANCH_LIST_WIDTH_PX: f32 = 352.0;
const BRANCH_ANCHOR_TOP_PX: f32 = 42.0;
const BRANCH_BOTTOM_MARGIN_PX: f32 = 12.0;
const BRANCH_CHROME_PX: f32 = 196.0;
const BRANCH_NEW_FORM_PX: f32 = 132.0;
const BRANCH_ROW_GAP_PX: f32 = 2.0;

/// Returns the label of the primary pull action (`Pull --rebase` while `Alt` is held).
#[cfg(test)]
#[must_use]
pub(crate) const fn pull_action_label(alt_held: bool) -> &'static str {
    if alt_held { "Pull --rebase" } else { "Pull" }
}

/// Ranks `(name, full_ref)` pairs with contiguous-substring-first fuzzy scoring (zero fixed cap).
#[must_use]
pub(crate) fn rank_branch_ref_indices(entries: &[(&str, &str)], query: &str) -> Vec<usize> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return (0..entries.len()).collect();
    }
    let mut scored: Vec<(i32, usize)> = entries
        .iter()
        .enumerate()
        .filter_map(|(idx, (name, full_ref))| {
            let score = score_branch_query(name, trimmed)
                .or_else(|| score_branch_query(full_ref, trimmed))?;
            Some((score, idx))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, idx)| idx).collect()
}

/// Filters and ranks branches with contiguous-substring-first fuzzy scoring (zero fixed cap).
#[must_use]
pub(crate) fn filter_and_rank_branches<'a>(
    entries: &'a [BranchEntry],
    query: &str,
) -> Vec<&'a BranchEntry> {
    let refs: Vec<(&str, &str)> = entries.iter().map(|b| (b.name(), b.full_ref())).collect();
    rank_branch_ref_indices(&refs, query)
        .into_iter()
        .filter_map(|idx| entries.get(idx))
        .collect()
}

/// Returns `Some(label)` when the picker should show `Create branch "<query>"` fallback.
#[must_use]
pub(crate) fn create_branch_fallback_label_for_names(
    names: &[&str],
    query: &str,
) -> Option<String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return None;
    }
    let exact = names.iter().any(|name| name.eq_ignore_ascii_case(trimmed));
    (!exact).then(|| {
        tr_args(
            "git-branch-create-fallback",
            &[("branch", ArgValue::Str(trimmed))],
        )
    })
}

/// Returns `Some(label)` when the picker should show `Create branch "<query>"` fallback.
#[must_use]
pub(crate) fn create_branch_fallback_label(
    local: &[BranchEntry],
    remote: &[BranchEntry],
    query: &str,
) -> Option<String> {
    let names: Vec<&str> = local
        .iter()
        .chain(remote.iter())
        .map(BranchEntry::name)
        .collect();
    create_branch_fallback_label_for_names(&names, query)
}

/// Returns a bounded virtual viewport slice `[start..end)` over an arbitrary-length branch list.
#[must_use]
pub(crate) fn branch_virtual_slice(
    total: usize,
    scroll_offset: usize,
    visible_rows: usize,
) -> std::ops::Range<usize> {
    let start = scroll_offset.min(total);
    let end = start.saturating_add(visible_rows.max(1)).min(total);
    start..end
}

/// Clamps the persisted popup scroll row against the exact number of overflowing rows.
#[must_use]
pub(crate) fn clamp_branch_popup_scroll(total: usize, visible_rows: usize, scroll: usize) -> usize {
    scroll.min(total.saturating_sub(visible_rows.max(1)))
}

/// Computes how many branch rows fit inside the current viewport without any popover overflow.
#[must_use]
pub(crate) fn branch_visible_rows(viewport_height: f32, new_branch_open: bool) -> usize {
    if !viewport_height.is_finite() || viewport_height <= 0.0 {
        return 1;
    }
    let form_reserve = if new_branch_open {
        BRANCH_NEW_FORM_PX
    } else {
        0.0
    };
    let available = (viewport_height
        - BRANCH_ANCHOR_TOP_PX
        - BRANCH_BOTTOM_MARGIN_PX
        - BRANCH_CHROME_PX
        - form_reserve)
        .max(0.0);
    let pitch = BRANCH_ROW_HEIGHT_PX + BRANCH_ROW_GAP_PX;
    let by_viewport = ((available + BRANCH_ROW_GAP_PX) / pitch).floor() as usize;
    let by_token =
        ((BRANCH_PICKER_MAX_HEIGHT_PX + BRANCH_ROW_GAP_PX) / pitch).floor() as usize;
    by_viewport.clamp(1, by_token.max(1))
}

/// Returns the exact laid-out height of `rows` fixed branch rows separated by the card gap.
#[must_use]
pub(crate) fn branch_list_height(rows: usize) -> f32 {
    if rows == 0 {
        return 0.0;
    }
    let count = rows as f32;
    count * BRANCH_ROW_HEIGHT_PX + (count - 1.0) * BRANCH_ROW_GAP_PX
}

/// Emits favorite, merge, rebase, and delete controls for one inactive local branch row.
pub(super) fn emit_local_branch_ops(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    branch: &BranchEntry,
    ref_id: u64,
) {
    use crate::icons::KodeIcon;
    use crate::workbench_app::emit::project::commit::actions::CommitE2Msg;
    use kpui::prelude::{IconId, SemanticRole};

    let star = if context
        .shell
        .w6
        .branch_prefs
        .favorites
        .contains(branch.full_ref())
    {
        "★"
    } else {
        "☆"
    };
    let fav_lbl = tr_args("git-branch-favorite-a11y", &[("branch", ArgValue::Str(branch.name()))]);
    let merge_lbl = tr_args("git-branch-merge-a11y", &[("branch", ArgValue::Str(branch.name()))]);
    let rebase_lbl = format!("Rebase onto {}", branch.name()); // I18N-ALLOW: pending Gate 4 shared FTL key
    let del_lbl = tr_args("git-branch-delete-a11y", &[("branch", ArgValue::Str(branch.name()))]);
    writer.begin_container(row.child(20), context.styles.shell.git_diff.diff_icon_btn);
    writer.on_click(context.routes.extra_w9.branch_toggle_favorite.bind(ref_id));
    writer.a11y(SemanticRole::ToggleButton, &fav_lbl);
    writer.text_static(row.child(21), context.styles.text.accent, star);
    writer.end();
    super::super::common::icon_source_button_a11y(
        writer,
        row.child(22),
        context.styles.shell.git_diff.diff_icon_btn,
        KodeIcon::GitPull.source(),
        context.styles.text.muted,
        context.routes.extra_w9.branch_merge.bind(ref_id),
        (SemanticRole::Button, &merge_lbl),
    );
    super::super::common::icon_source_button_a11y(
        writer,
        row.child(24),
        context.styles.shell.git_diff.diff_icon_btn,
        KodeIcon::GitBranch.source(),
        context.styles.text.accent,
        context.routes.commit_e2.bind(CommitE2Msg::BranchRebase(ref_id).encode()),
        (SemanticRole::Button, &rebase_lbl),
    );
    super::super::common::icon_button_a11y(
        writer,
        row.child(23),
        context.styles.shell.git_diff.diff_icon_btn,
        IconId::Trash,
        context.styles.text.muted,
        context.routes.extra_w9.branch_delete.bind(ref_id),
        (SemanticRole::Button, &del_lbl),
    );
}

/// Emits a `Rebase onto <remote>` control on inactive remote branch rows.
pub(super) fn emit_remote_branch_ops(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    branch: &BranchEntry,
    ref_id: u64,
) {
    use crate::icons::KodeIcon;
    use crate::workbench_app::emit::project::commit::actions::CommitE2Msg;
    use kpui::prelude::SemanticRole;

    let rebase_lbl = format!("Rebase onto {}", branch.name()); // I18N-ALLOW: pending Gate 4 shared FTL key
    super::super::common::icon_source_button_a11y(
        writer,
        row.child(24),
        context.styles.shell.git_diff.diff_icon_btn,
        KodeIcon::GitBranch.source(),
        context.styles.text.accent,
        context.routes.commit_e2.bind(CommitE2Msg::BranchRebase(ref_id).encode()),
        (SemanticRole::Button, &rebase_lbl),
    );
}
