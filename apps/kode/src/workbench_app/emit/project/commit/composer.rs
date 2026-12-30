// @author kongweiguang
#![deny(unsafe_code)]

//! Tall 1:1 Commit composer backed by `kpui_kit::MultilineTextInput`, `Amend`,
//! `Last commit` recall, history cycling, pre-commit checks toggle, and action bar.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kode_git::{CommitPanelMode, StageCheckState};
use kpui::kernel::FocusSpec;
use kpui::kit::MultilineTextInput;
use kpui::prelude::{LayoutOverride, LayoutOverrideFlags, NodeKey, SemanticRole, SlotWriter};
use kpui::types::VectorCommand;

#[path = "composer_hints.rs"]
pub(crate) mod hints;

use self::hints::{CommitBlocker, CommitBlockerInput, RepoDraftStore, evaluate_commit_blocker, format_blocker_hint};
use super::actions::CommitE2Msg;
use super::repo_palette::{
    COMMIT_COMPOSER_BG_DARK, COMMIT_DIVIDER_DARK, COMMIT_FOCUS_BLUE, checks_icon_commands,
    effective_commit_panel_width, history_clock_commands, measure_button_label_width,
    rounded_rect_poly, rounded_rect_ring,
};
use super::widgets::{FIXED_ICON_PX, MINI_CHEVRON_PX, apply_fixed_size, emit_checkbox, emit_fixed_icon};
use crate::icons::KodeIcon;
use crate::workbench_app::emit::common::{RenderContext, command_action, icon_button_a11y, spacer};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;
use crate::workbench_app::shell_state::ActiveInput;
use crate::workbench_app::theme::UiTheme;

pub(crate) use crate::workbench_app::chrome::tokens::COMPOSER_MIN_HEIGHT_PX;
#[cfg_attr(not(test), allow(dead_code, reason = "Used by dynamic composer layout sizing."))]
pub(crate) use crate::workbench_app::chrome::tokens::{
    COMPOSER_LINE_HEIGHT_PX, COMPOSER_MAX_HEIGHT_PX,
};
/// Soft ruler warning threshold on commit subject line.
pub(crate) const SUBJECT_SOFT_WARN_CHARS: usize = 50;
/// Hard soft-wrap recommendation threshold on commit subject line.
pub(crate) const SUBJECT_SOFT_LIMIT_CHARS: usize = 72;
/// Maximum retained commit message history entries.
#[cfg_attr(not(test), allow(dead_code, reason = "Used by commit history ring buffer."))]
pub(crate) const MAX_MESSAGE_HISTORY: usize = 20;
/// Maximum diff context bytes forwarded to an optional AI commit-message generator.
#[cfg_attr(not(test), allow(dead_code, reason = "Enforced by AI commit context clamping."))]
pub(crate) const MAX_AI_DIFF_CONTEXT_BYTES: usize = 64 * 1024;
/// Tall multi-line commit message box height matching the reference panel (~38-42% of dock).
pub(crate) const COMPOSER_BOX_HEIGHT_PX: f32 = 196.0;
/// Composer mini-toolbar height (`28px`).
pub(crate) const COMPOSER_TOOLBAR_HEIGHT_PX: f32 = 28.0;
/// Bottom action bar height (`36px`).
pub(crate) const COMPOSER_ACTION_BAR_HEIGHT_PX: f32 = 36.0;

/// Cancellable handle for an in-flight AI commit-message task (cancelled on any typing).
#[derive(Clone, Debug)]
pub(crate) struct AiCommitTaskHandle {
    cancel_flag: Arc<AtomicBool>,
}

impl AiCommitTaskHandle {
    /// Creates a live AI task handle and returns `(handle, cancel_token)`.
    #[cfg_attr(not(test), allow(dead_code, reason = "Constructed by optional AI commit worker."))]
    pub(crate) fn start() -> (Self, Arc<AtomicBool>) {
        let flag = Arc::new(AtomicBool::new(false));
        (Self { cancel_flag: Arc::clone(&flag) }, flag)
    }

    /// Cancels the background generation immediately.
    pub(crate) fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::Release);
    }

    /// Returns whether cancellation has been signaled.
    #[allow(dead_code, reason = "Polled by optional AI commit worker loop.")]
    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancel_flag.load(Ordering::Acquire)
    }
}

/// Repository HEAD/parent metadata backing the conditional Undo Last Commit strip.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct UndoRepoSnapshot {
    pub(crate) is_unborn: bool,
    pub(crate) has_parent: bool,
    pub(crate) head_short_oid: Option<String>,
    pub(crate) head_subject: Option<String>,
}

/// Complete composer state wrapping a real `kpui_kit::MultilineTextInput`.
#[derive(Clone, Debug)]
pub(crate) struct CommitComposerState {
    pub(crate) mode: CommitPanelMode,
    pub(crate) amend: bool,
    pub(crate) reformat_changed: bool,
    pub(crate) ensure_final_newline: bool,
    pub(crate) input: MultilineTextInput,
    pub(crate) stashed_new_draft: Option<String>,
    pub(crate) amend_auto_filled: Option<String>,
    pub(crate) repo_drafts: RepoDraftStore,
    pub(crate) active_repo_root: Option<PathBuf>,
    pub(crate) message_history: VecDeque<String>,
    pub(crate) history_cursor: Option<usize>,
    pub(crate) ai_task: Option<AiCommitTaskHandle>,
    pub(crate) undo_root_confirm_open: bool,
    pub(crate) undo_snapshot: Option<UndoRepoSnapshot>,
}

impl Default for CommitComposerState {
    fn default() -> Self {
        Self::new()
    }
}

impl CommitComposerState {
    /// Creates an empty composer configured in default `Changelist` mode.
    pub(crate) fn new() -> Self {
        Self {
            mode: CommitPanelMode::Changelist,
            amend: false,
            reformat_changed: false,
            ensure_final_newline: false,
            input: MultilineTextInput::new("")
                .with_placeholder(tr("git-commit-placeholder"))
                .with_min_height(COMPOSER_MIN_HEIGHT_PX),
            stashed_new_draft: None,
            amend_auto_filled: None,
            repo_drafts: RepoDraftStore::default(),
            active_repo_root: None,
            message_history: VecDeque::new(),
            history_cursor: None,
            ai_task: None,
            undo_root_confirm_open: false,
            undo_snapshot: None,
        }
    }

    /// Returns the live commit message UTF-8 buffer.
    pub(crate) fn text(&self) -> &str {
        self.input.text()
    }

    /// Refreshes the localized placeholder while keeping buffer text, caret, selection, and undo.
    pub(crate) fn refresh_placeholder(&mut self) {
        self.input = self.input.clone().with_placeholder(tr("git-commit-placeholder"));
    }

    /// Computes dynamic composer height clamped strictly to `2..=8` lines (`52..=172px`).
    #[cfg_attr(not(test), allow(dead_code, reason = "Used by dynamic composer layout sizing."))]
    pub(crate) fn desired_height_px(&self) -> f32 {
        let lines = self.text().split('\n').count().clamp(2, 8) as f32;
        (lines * COMPOSER_LINE_HEIGHT_PX + 12.0)
            .clamp(COMPOSER_MIN_HEIGHT_PX, COMPOSER_MAX_HEIGHT_PX)
    }

    /// Returns `(subject_len, warns_50, exceeds_72)` for the soft ruler indicator.
    #[cfg_attr(not(test), allow(dead_code, reason = "Retained for subject-line ruler tests."))]
    pub(crate) fn subject_ruler(&self) -> (usize, bool, bool) {
        let subject = self.text().split('\n').next().unwrap_or("");
        let len = subject.chars().count();
        (len, len > SUBJECT_SOFT_WARN_CHARS, len > SUBJECT_SOFT_LIMIT_CHARS)
    }

    /// Cancels any active AI generation task whenever the user edits the commit message.
    pub(crate) fn cancel_ai_on_edit(&mut self) {
        if let Some(handle) = self.ai_task.take() {
            handle.cancel();
        }
    }

    /// Inserts committed text into `MultilineTextInput` and cancels any running AI draft.
    pub(crate) fn push_text(&mut self, text: &str, now_ms: u64) -> bool {
        self.cancel_ai_on_edit();
        self.history_cursor = None;
        self.input.paste(text, now_ms)
    }

    /// Replaces the entire message buffer cleanly (used by template / history / amend).
    pub(crate) fn replace_all(&mut self, text: &str, now_ms: u64) {
        self.cancel_ai_on_edit();
        self.input.session_mut().select_all();
        let _ = self.input.paste(text, now_ms);
    }

    /// Toggles `Amend (Alt+M)` preserving drafts when untouched auto-filled text is unchecked.
    pub(crate) fn toggle_amend(&mut self, head_message: Option<&str>, now_ms: u64) {
        self.cancel_ai_on_edit();
        if !self.amend {
            self.stashed_new_draft = Some(self.text().to_owned());
            self.amend = true;
            if let Some(head_msg) = head_message.map(str::trim).filter(|s| !s.is_empty()) {
                self.amend_auto_filled = Some(head_msg.to_owned());
                self.replace_all(head_msg, now_ms);
            } else {
                self.amend_auto_filled = None;
            }
        } else {
            self.amend = false;
            let auto_filled = self.amend_auto_filled.take();
            let untouched = auto_filled.as_deref().is_some_and(|auto| self.text() == auto);
            let stashed = self.stashed_new_draft.take();
            if untouched {
                self.replace_all(stashed.as_deref().unwrap_or_default(), now_ms);
            }
        }
    }

    /// Records a committed message into the bounded 20-entry history ring.
    pub(crate) fn record_history(&mut self, message: &str) {
        let trimmed = message.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Some(pos) = self.message_history.iter().position(|m| m == trimmed) {
            let _ = self.message_history.remove(pos);
        }
        if self.message_history.len() >= MAX_MESSAGE_HISTORY {
            let _ = self.message_history.pop_front();
        }
        self.message_history.push_back(trimmed.to_owned());
        self.history_cursor = None;
    }

    /// Records a successful commit message and resets Amend/draft state cleanly.
    pub(crate) fn clear_after_commit(&mut self, committed_message: &str) {
        self.record_history(committed_message);
        self.amend = false;
        self.stashed_new_draft = None;
        self.amend_auto_filled = None;
        if let Some(root) = self.active_repo_root.as_deref() {
            self.repo_drafts.clear(root);
        }
        self.replace_all("", 0);
    }

    /// Truncates diff context fed into optional AI commit generation strictly to `64 KiB`.
    #[cfg_attr(not(test), allow(dead_code, reason = "Called by optional AI commit worker."))]
    pub(crate) fn clamp_ai_context(diff: &str) -> &str {
        if diff.len() <= MAX_AI_DIFF_CONTEXT_BYTES {
            return diff;
        }
        let mut end = MAX_AI_DIFF_CONTEXT_BYTES;
        while end > 0 && !diff.is_char_boundary(end) {
            end -= 1;
        }
        &diff[..end]
    }
}

/// Emits the `28px` mini-toolbar: `[checkbox] Amend (M)`, blue `Last commit v`, clock, checks `v`.
///
/// The legacy `29/50` character counter is intentionally removed to match the 1:1 reference panel.
fn emit_composer_toolbar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    composer: &CommitComposerState,
) {
    let e2 = &context.routes.commit_e2;
    let check_state = if composer.amend {
        StageCheckState::FullyStaged
    } else {
        StageCheckState::Unstaged
    };
    let amend_label = tr("git-amend-label");
    let last_label = tr("git-commit-last-commit-link");
    let history_a11y = tr("git-commit-history-a11y");
    let checks_a11y = tr("git-commit-checks-a11y");
    let colors = context.shell.theme.colors();
    let checks_color = if composer.reformat_changed || composer.ensure_final_newline { colors.accent } else { colors.text_muted };
    writer.begin_container(node, context.styles.shell.frame.fit_row);
    apply_fixed_size(writer, effective_commit_panel_width(context), COMPOSER_TOOLBAR_HEIGHT_PX);
    // `fit_row` and `topbar_group` already apply a 4px gap; avoid extra gap boxes that clip EN controls at 268px.
    emit_gap_box(writer, context, node.child(1), 4.0);
    writer.begin_container(node.child(2), context.styles.shell.frame.topbar_group);
    writer.on_click(command_action(context, Command::ToggleAmend));
    emit_checkbox(writer, context, node.child(3), check_state, Some(command_action(context, Command::ToggleAmend)), &amend_label);
    writer.text_styled(node.child(5), context.styles.text.body, &amend_label);
    writer.end();
    writer.begin_container(node.child(7), context.styles.shell.frame.topbar_group);
    writer.on_click(e2.bind(CommitE2Msg::ToggleLastCommitMenu.encode()));
    writer.a11y(SemanticRole::ToggleButton, &last_label);
    writer.text_styled(node.child(8), context.styles.text.accent, &last_label);
    emit_fixed_icon(writer, context, node.child(9), KodeIcon::ChevronDown.source(), context.styles.text.accent, MINI_CHEVRON_PX);
    writer.end();
    writer.begin_container(node.child(11), context.styles.shell.controls.header_icon_button);
    apply_fixed_size(writer, 20.0, 22.0);
    writer.on_click(e2.bind(CommitE2Msg::CycleMessageHistory.encode()));
    writer.a11y(SemanticRole::Button, &history_a11y);
    writer.canvas(node.child(12), context.styles.shell.frame.topbar_group, history_clock_commands(colors.text_muted));
    apply_fixed_size(writer, FIXED_ICON_PX, FIXED_ICON_PX);
    writer.end();
    writer.begin_container(node.child(14), context.styles.shell.frame.topbar_group);
    writer.on_click(e2.bind(CommitE2Msg::ToggleChecksMenu.encode()));
    writer.a11y(SemanticRole::ToggleButton, &checks_a11y);
    writer.canvas(node.child(15), context.styles.shell.frame.topbar_group, checks_icon_commands(checks_color));
    apply_fixed_size(writer, FIXED_ICON_PX, FIXED_ICON_PX);
    emit_fixed_icon(writer, context, node.child(16), KodeIcon::ChevronDown.source(), context.styles.text.dim, MINI_CHEVRON_PX);
    writer.end();
    writer.end();
}

/// Emits the responsive 1:1 bottom Commit Composer pinned flush below the tree.
pub(crate) fn emit_composer(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    _checked_count: usize,
) {
    let composer = &context.shell.commit_composer;
    let is_focused = context.shell.active_input == ActiveInput::Commit;
    let has_head = composer
        .undo_snapshot
        .as_ref()
        .map_or_else(|| context.view.branches.local().iter().any(|b| b.is_current()), |s| !s.is_unborn);
    let warning = match evaluate_commit_blocker(CommitBlockerInput {
        entries: &context.view.commit_entries,
        message: composer.text(),
        amend: composer.amend,
        has_head,
        first_dirty_staged_path: None,
    }) {
        Some(reason @ (CommitBlocker::UnresolvedConflicts { .. } | CommitBlocker::DirtyStagedFiles { .. })) => {
            let hint = format_blocker_hint(&reason);
            (!hint.is_empty()).then_some((reason, hint))
        }
        _ => None,
    };
    let bottom_h = if context.drawer == crate::workbench_app::shell_state::DrawerMode::Split {
        context.w10.map_or(crate::workbench_app::geometry::TERMINAL_DEFAULT, |w| {
            w.layout_prefs.effective_bottom_height(context.viewport.height.0, context.diff_toolbar)
        })
    } else {
        0.0
    };
    let s = context.shell;
    let extra_banners_h = hints::extra_banners_height(s);
    let (box_h, total_h) = hints::compute_composer_layout_heights(
        context.viewport.height.0, bottom_h, s.settings.v5.ui_font_size, warning.is_some(), extra_banners_h,
    );
    writer.begin_container(node, context.styles.shell.dock.body);
    if let Ok(ov) = LayoutOverride::new_checked(0.0, total_h, 0.0, 0.0, LayoutOverrideFlags::FIXED_H) {
        writer.set_layout_override(ov);
    }
    emit_composer_toolbar(writer, context, node.child(1), composer);
    emit_tall_message_box(writer, context, node.child(10), composer, is_focused, box_h);
    emit_critical_warning(writer, context, node.child(15), warning.as_ref());
    emit_action_bar(writer, context, node.child(12));
    writer.end();
}

/// Emits the tall dark rounded multi-line message box (`#1E1F22`, 1px border, radius `4px`).
fn emit_tall_message_box(
    writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey,
    composer: &CommitComposerState, is_focused: bool, box_h: f32,
) {
    let colors = context.shell.theme.colors();
    let dark = context.shell.theme == UiTheme::Dark;
    let bg = if dark { COMMIT_COMPOSER_BG_DARK } else { colors.input_bg };
    let border = if is_focused { COMMIT_FOCUS_BLUE } else if dark { COMMIT_DIVIDER_DARK } else { colors.input_border };
    let panel_w = effective_commit_panel_width(context);
    let box_w = (panel_w - 16.0).max(120.0);

    // Outer row provides `margin: 4px 8px 8px 8px` around the bordered box.
    writer.begin_container(node.child(90), context.styles.shell.frame.fit_row);
    apply_fixed_size(writer, panel_w, box_h + 12.0);
    emit_gap_box(writer, context, node.child(91), 8.0);

    // Stacked box container owns TextBox a11y + click-to-focus.
    writer.begin_container(node, context.styles.shell.controls.popup_scrim);
    apply_fixed_size(writer, box_w, box_h);
    writer.on_click(command_action(context, Command::FocusCommit));
    writer.a11y(SemanticRole::TextBox, "Commit message");
    writer.a11y_value(composer.text());

    let cmds = vec![
        VectorCommand::FillPolygon {
            points: rounded_rect_poly(0.0, 0.0, box_w, box_h, 4.0, false),
            color: bg,
        },
        VectorCommand::FillPolygon {
            points: rounded_rect_ring(0.0, 0.0, box_w, box_h, 4.0, 1.0),
            color: border,
        },
    ];
    writer.canvas(node.child(92), context.styles.shell.frame.topbar_group, cmds);
    apply_fixed_size(writer, box_w, box_h);

    // Inner padded column places placeholder and editable text strictly at top-left.
    writer.begin_container(node.child(93), context.styles.shell.dock.body);
    apply_fixed_size(writer, box_w, box_h);
    emit_v_gap_box(writer, context, node.child(94), 8.0);
    writer.begin_container(node.child(95), context.styles.shell.frame.fit_row);
    emit_gap_box(writer, context, node.child(96), 8.0);
    if is_focused && let Some(ime) = context.ime_composition.filter(|c| !c.is_empty()) {
        crate::workbench_app::emit::editor::ime_preedit::emit_field_with_preedit(
            writer,
            context,
            node.child(11),
            composer.text(),
            context.styles.text.body,
            ime,
        );
    } else if composer.text().is_empty() {
        let placeholder = tr("git-commit-placeholder");
        writer.text_styled(node.child(11), context.styles.text.dim, &placeholder);
    } else {
        composer.input.emit_interactive(
            writer,
            node.child(11),
            context.styles.text.body,
            FocusSpec::tab_stop(0),
        );
    }
    writer.end();
    writer.end();
    writer.end();
    emit_gap_box(writer, context, node.child(97), 8.0);
    writer.end();
}

/// Surfaces only actionable conflict or dirty-file blockers (never redundant empty-state text).
fn emit_critical_warning(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    warning: Option<&(CommitBlocker, String)>,
) {
    if let Some((reason, hint)) = warning {
        let style = match reason {
            CommitBlocker::UnresolvedConflicts { .. } => context.styles.text.error,
            _ => context.styles.text.warn,
        };
        writer.begin_container(node, context.styles.shell.frame.fit_row);
        apply_fixed_size(writer, effective_commit_panel_width(context), hints::COMPOSER_WARNING_HEIGHT_PX);
        emit_gap_box(writer, context, node.child(1), 4.0);
        writer.text_styled(node.child(2), style, hint);
        writer.end();
    }
}

/// Computes symmetric `[Commit]` and `[Commit and Push...]` widths that fit inside `panel_w`.
pub(crate) fn action_bar_button_widths(panel_w: f32, commit_label: &str, push_label: &str) -> (f32, f32) {
    let font_px = crate::workbench_app::chrome::tokens::font_scale().sm().0;
    let commit_w = (measure_button_label_width(commit_label, font_px) + 32.0).ceil().clamp(68.0, 92.0);
    let max_push_w = (panel_w - commit_w - 46.0).max(112.0);
    let push_w = (measure_button_label_width(push_label, font_px) + 36.0).ceil().clamp(112.0, max_push_w);
    (commit_w, push_w)
}

/// Emits the `36px` bottom action bar: left-aligned `Commit`, `Commit and Push...`, far-right gear.
fn emit_action_bar(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let (commit_label, push_label, gear_label) = (tr("git-commit-submit-label"), tr("git-commit-submit-and-push-label"), tr("git-commit-options-a11y"));
    let panel_w = effective_commit_panel_width(context);
    let (commit_w, push_w) = action_bar_button_widths(panel_w, &commit_label, &push_label);
    let e2 = &context.routes.commit_e2;

    writer.begin_container(node, context.styles.shell.frame.fit_row);
    apply_fixed_size(writer, panel_w, COMPOSER_ACTION_BAR_HEIGHT_PX);
    // `fit_row` supplies 4px gaps; 2px outer boxes yield 6px left/right margins maximizing button room.
    emit_gap_box(writer, context, node.child(1), 2.0);
    writer.begin_container(node.child(13), context.styles.shell.controls.button_for(&commit_label, true));
    apply_fixed_size(writer, commit_w, 26.0);
    writer.on_click(command_action(context, Command::CommitSelected));
    writer.a11y(SemanticRole::Button, &commit_label);
    writer.text_styled(node.child(13).child(1), context.styles.text.white, &commit_label);
    writer.end();

    let push_style = context.styles.shell.controls.button_tiers[5];
    writer.begin_container(node.child(14), push_style);
    if let Ok(ov) = LayoutOverride::new_checked(push_w, 26.0, 0.0, 0.0, LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H) {
        writer.set_layout_override(ov);
    }
    writer.on_click(command_action(context, Command::CommitAndPush));
    writer.a11y(SemanticRole::Button, &push_label);
    writer.text_styled(node.child(14).child(1), context.styles.text.body, &push_label);
    writer.end();

    spacer(writer, context, node.child(17));
    icon_button_a11y(writer, node.child(18), context.styles.shell.controls.header_icon_button, KodeIcon::Settings, context.styles.text.muted, e2.bind(CommitE2Msg::ToggleCommitOptions.encode()), (SemanticRole::Button, &gear_label));
    emit_gap_box(writer, context, node.child(19), 2.0);
    writer.end();
}

fn emit_gap_box(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey, w: f32) {
    writer.begin_container(node, context.styles.shell.frame.topbar_group);
    apply_fixed_size(writer, w, 1.0);
    writer.end();
}

fn emit_v_gap_box(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey, h: f32) {
    writer.begin_container(node, context.styles.shell.frame.topbar_group);
    apply_fixed_size(writer, 1.0, h);
    writer.end();
}
