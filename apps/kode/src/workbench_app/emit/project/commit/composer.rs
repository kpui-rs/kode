// @author kongweiguang
#![deny(unsafe_code)]

//! Commit composer backed by `kpui_kit::MultilineTextInput`, `Amend` stash, history, and Undo bar.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kode_core::i18n::ArgValue;
use kode_git::{CommitPanelMode, StageCheckState, UndoLastCommitPlan, plan_undo_last_commit};
use kpui::kernel::FocusSpec;
use kpui::kit::MultilineTextInput;
use kpui::prelude::{NodeKey, SlotWriter};

#[path = "composer_hints.rs"]
pub(crate) mod hints;

use self::hints::{RepoDraftStore, emit_commit_hints_for_context};
use super::actions::CommitE2Msg;
use super::widgets::emit_checkbox;
use crate::workbench_app::emit::common::{RenderContext, command_action, spacer, text_button};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;

pub(crate) use crate::workbench_app::chrome::tokens::COMPOSER_MIN_HEIGHT_PX;
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "Used by dynamic composer layout sizing.")
)]
pub(crate) use crate::workbench_app::chrome::tokens::{
    COMPOSER_LINE_HEIGHT_PX, COMPOSER_MAX_HEIGHT_PX,
};
/// Soft ruler warning threshold on commit subject line.
pub(crate) const SUBJECT_SOFT_WARN_CHARS: usize = 50;
/// Hard soft-wrap recommendation threshold on commit subject line.
pub(crate) const SUBJECT_SOFT_LIMIT_CHARS: usize = 72;
/// Maximum retained commit message history entries.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "Used by commit history ring buffer.")
)]
pub(crate) const MAX_MESSAGE_HISTORY: usize = 20;
/// Maximum diff context bytes forwarded to an optional AI commit-message generator.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "Enforced by AI commit context clamping.")
)]
pub(crate) const MAX_AI_DIFF_CONTEXT_BYTES: usize = 64 * 1024;

/// Cancellable handle for an in-flight AI commit-message task (cancelled on any typing).
#[derive(Clone, Debug)]
pub(crate) struct AiCommitTaskHandle {
    cancel_flag: Arc<AtomicBool>,
}

impl AiCommitTaskHandle {
    /// Creates a live AI task handle and returns `(handle, cancel_token)`.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Constructed by optional AI commit worker.")
    )]
    pub(crate) fn start() -> (Self, Arc<AtomicBool>) {
        let flag = Arc::new(AtomicBool::new(false));
        (
            Self {
                cancel_flag: Arc::clone(&flag),
            },
            flag,
        )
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
    #[allow(
        dead_code,
        reason = "Bound by Commit pre-commit reformat checkbox option."
    )]
    pub(crate) reformat_changed: bool,
    pub(crate) input: MultilineTextInput,
    pub(crate) stashed_new_draft: Option<String>,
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
    /// Creates an empty composer configured in default IDEA `Changelist` mode.
    pub(crate) fn new() -> Self {
        Self {
            mode: CommitPanelMode::Changelist,
            amend: false,
            reformat_changed: false,
            input: MultilineTextInput::new("")
                .with_placeholder(tr("git-commit-placeholder"))
                .with_min_height(COMPOSER_MIN_HEIGHT_PX),
            stashed_new_draft: None,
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
        self.input = self
            .input
            .clone()
            .with_placeholder(tr("git-commit-placeholder"));
    }

    /// Computes dynamic composer height clamped strictly to `2..=8` lines (`52..=172px`).
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Used by dynamic composer layout sizing.")
    )]
    pub(crate) fn desired_height_px(&self) -> f32 {
        let lines = self.text().split('\n').count().clamp(2, 8) as f32;
        (lines * COMPOSER_LINE_HEIGHT_PX + 12.0)
            .clamp(COMPOSER_MIN_HEIGHT_PX, COMPOSER_MAX_HEIGHT_PX)
    }

    /// Returns `(subject_len, warns_50, exceeds_72)` for the soft ruler indicator.
    pub(crate) fn subject_ruler(&self) -> (usize, bool, bool) {
        let subject = self.text().split('\n').next().unwrap_or("");
        let len = subject.chars().count();
        (
            len,
            len > SUBJECT_SOFT_WARN_CHARS,
            len > SUBJECT_SOFT_LIMIT_CHARS,
        )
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

    /// Toggles `Amend (Alt+M)` while losslessly preserving any unsent new draft.
    pub(crate) fn toggle_amend(&mut self, head_message: Option<&str>, now_ms: u64) {
        self.cancel_ai_on_edit();
        if !self.amend {
            self.stashed_new_draft = Some(self.text().to_owned());
            self.amend = true;
            if let Some(head_msg) = head_message {
                self.replace_all(head_msg, now_ms);
            }
        } else {
            self.amend = false;
            let restored = self.stashed_new_draft.take().unwrap_or_default();
            self.replace_all(&restored, now_ms);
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
        if let Some(root) = self.active_repo_root.as_deref() {
            self.repo_drafts.clear(root);
        }
        self.replace_all("", 0);
    }

    /// Truncates diff context fed into optional AI commit generation strictly to `64 KiB`.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Called by optional AI commit worker.")
    )]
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

/// Emits the micro toolbar containing the vector Amend checkbox, spacer, and right-aligned counter.
fn emit_composer_toolbar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    composer: &CommitComposerState,
) {
    let check_state = if composer.amend {
        StageCheckState::FullyStaged
    } else {
        StageCheckState::Unstaged
    };
    let amend_label = tr("git-amend-label");
    writer.container(node, context.styles.shell.frame.fit_row, |writer| {
        writer.begin_container(node.child(1), context.styles.shell.frame.fit_row);
        writer.on_click(command_action(context, Command::ToggleAmend));
        emit_checkbox(
            writer,
            context,
            node.child(2),
            check_state,
            Some(command_action(context, Command::ToggleAmend)),
            &amend_label,
        );
        writer.text_styled(node.child(3), context.styles.text.body, &amend_label);
        writer.end();

        spacer(writer, context, node.child(5));

        let (len, warns, over) = composer.subject_ruler();
        let ruler_style = if over {
            context.styles.text.error
        } else if warns {
            context.styles.text.warn
        } else {
            context.styles.text.dim
        };
        let counter = format!("{len}/50");
        writer.text_styled(node.child(4), ruler_style, &counter);
    });
}

/// Emits the optional `Last: ... · Undo` strip, micro toolbar, `MultilineTextInput`, and action buttons.
pub(crate) fn emit_composer(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    checked_count: usize,
) {
    let composer = &context.shell.commit_composer;
    writer.container(node, context.styles.shell.dock.commit_footer, |writer| {
        emit_undo_last_commit_bar(writer, context, node.child(20));
        emit_composer_toolbar(writer, context, node.child(1), composer);

        // Real MultilineTextInput editor surface (auto-grows 2..=8 lines, IME/Undo/selection).
        writer.begin_container(node.child(10), context.styles.shell.dock.input);
        writer.on_click(command_action(context, Command::FocusCommit));
        writer.a11y(kpui::prelude::SemanticRole::TextBox, "Commit message");
        writer.a11y_value(composer.text());
        if context.shell.active_input == crate::workbench_app::shell_state::ActiveInput::Commit
            && let Some(ime) = context.ime_composition.filter(|c| !c.is_empty())
        {
            crate::workbench_app::emit::editor::ime_preedit::emit_field_with_preedit(
                writer,
                context,
                node.child(11),
                composer.text(),
                context.styles.text.body,
                ime,
            );
        } else {
            composer.input.emit_interactive(
                writer,
                node.child(11),
                context.styles.text.body,
                FocusSpec::tab_stop(0),
            );
        }
        writer.end();

        emit_commit_hints_for_context(writer, context, node.child(15));

        // Action row: Commit (N) + Commit & Push (two-step commit then oid-bound push).
        writer.container(
            node.child(12),
            context.styles.shell.frame.fit_row,
            |writer| {
                let commit_label = tr_args(
                    "git-commit-btn-count",
                    &[("count", ArgValue::Int(checked_count as i64))],
                );
                text_button(
                    writer,
                    node.child(13),
                    context
                        .styles
                        .shell
                        .controls
                        .button_for(&commit_label, true),
                    &commit_label,
                    context.styles.text.white,
                    command_action(context, Command::CommitSelected),
                );
                let push_label = tr("git-commit-and-push-btn");
                text_button(
                    writer,
                    node.child(14),
                    context.styles.shell.controls.button_for(&push_label, false),
                    &push_label,
                    context.styles.text.body,
                    command_action(context, Command::CommitAndPush),
                );
            },
        );
    });
}

/// Emits the conditional `Last: ... · Undo` strip respecting unborn, pushed, and root-commit guards.
fn emit_undo_last_commit_bar(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    if !context.view.repo_op_state.is_normal() {
        return;
    }
    let current = context
        .view
        .branches
        .local()
        .iter()
        .find(|b| b.is_current());
    let ahead = current.map_or(0, |b| b.ahead().min(u64::from(u32::MAX)) as u32);
    let has_upstream = current.is_some_and(|b| b.upstream().is_some());
    let has_partial_staging = context
        .view
        .commit_entries
        .iter()
        .any(|entry| entry.stage_state() == StageCheckState::PartiallyStaged);
    let (is_unborn, has_parent) = context
        .shell
        .commit_composer
        .undo_snapshot
        .as_ref()
        .map_or_else(
            || {
                let unborn = current.is_none() && context.view.branches.local().is_empty();
                let parent = !unborn && context.view.git_log.commits.len() >= 2;
                (unborn, parent)
            },
            |snap| (snap.is_unborn, snap.has_parent),
        );
    let plan = plan_undo_last_commit(kode_git::UndoCommitInputs {
        is_unborn,
        has_parent,
        ahead_of_upstream: ahead,
        has_upstream,
        has_partial_staging,
    });
    let label = context
        .shell
        .commit_composer
        .undo_snapshot
        .as_ref()
        .and_then(|snap| match (&snap.head_short_oid, &snap.head_subject) {
            (Some(short), Some(subject)) => Some(tr_args(
                "git-last-commit-full",
                &[
                    ("short", ArgValue::Str(short)),
                    ("subject", ArgValue::Str(subject)),
                ],
            )),
            (Some(short), None) => Some(tr_args(
                "git-last-commit-short",
                &[("short", ArgValue::Str(short))],
            )),
            _ => None,
        })
        .unwrap_or_else(|| tr("git-last-commit-fallback"));
    match plan {
        UndoLastCommitPlan::Hidden => {}
        UndoLastCommitPlan::SoftResetHeadParent { .. } => {
            writer.container(node, context.styles.shell.frame.fit_row, |writer| {
                writer.text_styled(node.child(1), context.styles.text.dim, &label);
                let undo_label = tr("git-undo-btn");
                text_button(
                    writer,
                    node.child(2),
                    context.styles.shell.controls.button_for(&undo_label, false),
                    &undo_label,
                    context.styles.text.accent,
                    context
                        .routes
                        .commit_e2
                        .bind(CommitE2Msg::UndoLastCommit.encode()),
                );
            });
        }
        UndoLastCommitPlan::RootCommitDisabled { .. } => {}
    }
}
