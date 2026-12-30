// @author kongweiguang

//! Overlay emitters for the 4 filter dropdowns, commit context menu, reset guard, and conflict banner.

mod w22_overlays;

pub(super) use super::super::super::overlays::git_log_menu::emit_commit_context_menu;
pub(super) use self::w22_overlays::{
    emit_branch_context_menu, emit_branch_delete_confirm_dialog, emit_tag_prompt_dialog,
};

use kode_core::i18n::ArgValue;
use kpui::prelude::{NodeKey, Route, SlotWriter};

use super::super::super::common::{RenderContext, command_action, spacer};
use super::log_models::{DestructiveResetGuard, RepoOpBannerModel};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;

/// Optional route hooks supplied by Integration Owner once shared `messages.rs` adds Wave 9 variants.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct GitLogW9Routes {
    pub(crate) toggle_dropdown: Option<Route<u64>>,
    pub(crate) select_branch_filter: Option<Route<u64>>,
    pub(crate) select_author_filter: Option<Route<u64>>,
    pub(crate) select_date_preset: Option<Route<u64>>,
    pub(crate) select_path_filter: Option<Route<u64>>,
    pub(crate) clear_filter_dimension: Option<Route<u64>>,
    pub(crate) open_commit_menu: Option<Route<u64>>,
    pub(crate) commit_menu_action: Option<Route<u64>>,
    pub(crate) confirm_reset_hard: Option<Route<u64>>,
    pub(crate) cancel_reset_hard: Option<Route<u64>>,
    pub(crate) repo_op_continue: Option<Route<u64>>,
    pub(crate) repo_op_abort: Option<Route<u64>>,
}

/// Emits the active `RepoOpState` conflict banner with Continue and Abort actions.
pub(super) fn emit_repo_op_banner(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    banner: &RepoOpBannerModel,
    routes: GitLogW9Routes,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, styles.log_options_bar, |writer| {
        writer.container(
            node.child(1),
            context.styles.shell.frame.fit_row,
            |writer| {
                let title_style = if banner.conflict_paths.is_empty() {
                    context.styles.text.accent
                } else {
                    context.styles.text.warn
                };
                writer.text_styled(node.child(1).child(1), title_style, &banner.title);
                spacer(writer, context, node.child(1).child(2));
                if banner.can_continue {
                    let cont = node.child(1).child(3);
                    writer.begin_container(cont, styles.log_chip_active);
                    if let Some(route) = routes.repo_op_continue {
                        writer.on_click(route.bind(0));
                    }
                    writer.text_styled(
                        cont.child(1),
                        context.styles.text.accent,
                        &banner.continue_label,
                    );
                    writer.end();
                }
                if banner.can_abort {
                    let abort = node.child(1).child(4);
                    writer.begin_container(abort, styles.log_chip);
                    if let Some(route) = routes.repo_op_abort {
                        writer.on_click(route.bind(0));
                    }
                    writer.text_styled(
                        abort.child(1),
                        context.styles.text.error,
                        &banner.abort_label,
                    );
                    writer.end();
                }
            },
        );
        if !banner.conflict_paths.is_empty() {
            let preview = banner
                .conflict_paths
                .iter()
                .take(4)
                .cloned()
                .collect::<Vec<_>>()
                .join(" · ");
            writer.text_styled(node.child(2), context.styles.text.dim, &preview);
        }
    });
}

/// Emits the preflight destructive `Reset --hard` confirmation dialog as a modal scrim overlay.
pub(super) fn emit_destructive_reset_dialog(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    guard: &DestructiveResetGuard,
    routes: GitLogW9Routes,
) {
    let controls = &context.styles.shell.controls;
    let styles = &context.styles.shell.git_diff;
    writer.begin_container(node, controls.scrim);
    crate::workbench_app::emit::overlays::mark_scrim_a11y(writer);
    if let Some(route) = routes.cancel_reset_hard {
        writer.on_click(route.bind(0));
    }
    let dialog = node.child(1);
    writer.begin_container(dialog, controls.dialog);
    writer.on_click(command_action(context, Command::Noop));
    let title = tr_args(
        "git-reset-confirm-title",
        &[("short", ArgValue::Str(&guard.short_oid))],
    );
    writer.text_styled(dialog.child(1), context.styles.text.error, &title);
    writer.text_styled(
        dialog.child(2),
        context.styles.text.muted,
        &guard.backup_note,
    );
    if !guard.affected_paths.is_empty() {
        let list = guard
            .affected_paths
            .iter()
            .take(8)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        writer.text_styled(dialog.child(3), context.styles.text.body, &list);
    }
    if !guard.untracked_paths.is_empty() {
        let list = guard
            .untracked_paths
            .iter()
            .take(4)
            .cloned()
            .collect::<Vec<_>>()
            .join(" · ");
        let note = tr_args(
            "git-reset-keep-untracked",
            &[
                ("count", ArgValue::Int(guard.untracked_paths.len() as i64)),
                ("list", ArgValue::Str(&list)),
            ],
        );
        writer.text_styled(dialog.child(4), context.styles.text.dim, &note);
    }
    writer.container(
        dialog.child(5),
        context.styles.shell.frame.fit_row,
        |writer| {
            spacer(writer, context, dialog.child(5).child(1));
            let cancel = dialog.child(5).child(2);
            writer.begin_container(cancel, styles.log_chip);
            if let Some(route) = routes.cancel_reset_hard {
                writer.on_click(route.bind(0));
            }
            let cancel_label = tr("common-cancel");
            writer.text_styled(cancel.child(1), context.styles.text.body, &cancel_label);
            writer.end();
            let confirm = dialog.child(5).child(3);
            writer.begin_container(confirm, styles.log_chip_active);
            if let Some(route) = routes.confirm_reset_hard {
                writer.on_click(route.bind(0));
            }
            let confirm_label = tr("git-reset-confirm-btn");
            writer.text_styled(
                confirm.child(1),
                context.styles.text.error,
                &confirm_label,
            );
            writer.end();
        },
    );
    writer.end();
    writer.end();
}

#[cfg(test)]
pub(super) mod scrim_a11y_tests {
    use super::*;
    use kpui::prelude::{
        AppRuntime, AppSetup, Application, HeadlessHost, Px, SemanticRole, Size, ValueState,
    };

    pub(super) type EmitFn = fn(&mut SlotWriter, &RenderContext<'_>);

    struct ScrimProbe {
        inner: crate::workbench_app::WorkbenchApp,
        styles: Option<crate::workbench_app::chrome::ThemeStyleSets>,
        emit_fn: EmitFn,
    }

    impl Application for ScrimProbe {
        type State = ValueState<crate::workbench_app::messages::WorkbenchState>;
        type Message = crate::workbench_app::messages::WorkbenchMsg;
        type Routes = crate::workbench_app::messages::WorkbenchRoutes;

        fn initial_state(&self) -> Self::State {
            <crate::workbench_app::WorkbenchApp as Application>::initial_state(&self.inner)
        }
        fn register(
            &mut self,
            setup: &mut AppSetup<'_, Self::State, Self::Message>,
        ) -> Result<Self::Routes, kpui::kernel::RegisterError> {
            self.styles = Some(crate::workbench_app::chrome::register_styles(
                setup,
                Px(crate::workbench_app::chrome::tokens::CODE_FONT),
            )?);
            <crate::workbench_app::WorkbenchApp as Application>::register(&mut self.inner, setup)
        }
        fn emit(
            &self,
            state: &Self::State,
            routes: &Self::Routes,
            _scope: kpui::types::ScopeId,
            writer: &mut SlotWriter,
        ) {
            let Some(style_sets) = self.styles.as_ref() else {
                return;
            };
            let styles =
                style_sets.get_preset_with_ui_font(crate::theme::KodeThemeId::KodeDark, 13);
            let tier = style_sets.editor_font_tier_preset(crate::theme::KodeThemeId::KodeDark, 14);
            let view = crate::workbench_app::model::WorkbenchView::empty_adapter();
            let ctx = RenderContext {
                styles: &styles,
                editor_font_tier: tier,
                routes,
                view: &view,
                shell: &state.0.shell,
                paths: state.0.paths.as_ref(),
                viewport: Size::new(Px(1280.0), Px(820.0)),
                drawer: crate::workbench_app::shell_state::DrawerMode::Split,
                diff_toolbar: false,
                left_visible: true,
                right_visible: false,
                has_commit_changes: false,
                notice: None,
                tab_spaces: 4,
                editor_selection: None,
                editor_bracket_pair: None,
                editor_find_matches: &[],
                editor_active_find: None,
                terminal_selection: None,
                recent_workspaces: &[],
                workspace_root: "",
                split_secondary: None,
                lsp_bridge: None,
                w10: None,
                ime_composition: None,
                diagnostics_fanout: None,
                lsp_manager_snapshot: None,
                formatter_snapshot: None,
                plugin_snapshot: None,
                missing_on_disk_views: &[],
            };
            (self.emit_fn)(writer, &ctx);
        }
        fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
            <crate::workbench_app::WorkbenchApp as Application>::reducer()
        }
    }

    pub(super) fn assert_scrim_is_region(scrim_key: NodeKey, label: &str, emit_fn: EmitFn) {
        let dir = std::env::temp_dir().join(format!(
            "kode-w44-gitlog-scrim-{label}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let controller = std::rc::Rc::new(std::cell::RefCell::new(
            crate::workbench_app::controller::KodeWorkbench::new(&dir)
                .unwrap_or_else(|e| panic!("wb: {e}")),
        ));
        let inner = crate::workbench_app::WorkbenchApp::new(
            controller,
            &kode_core::WorkbenchSettings::new(),
        );
        let mut rt = AppRuntime::new(
            ScrimProbe {
                inner,
                styles: None,
                emit_fn,
            },
            HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        )
        .unwrap_or_else(|e| panic!("rt: {e}"));
        let root = rt.create_scope().unwrap_or_else(|e| panic!("scope: {e}"));
        rt.dispatch_message(crate::workbench_app::messages::WorkbenchMsg::Noop)
            .unwrap_or_else(|e| panic!("noop: {e}"));
        rt.rebuild_frame().unwrap_or_else(|e| panic!("frame: {e}"));
        let kernel = rt.kernel();
        let idx = kernel
            .committed_scope_slots(root)
            .unwrap_or(&[])
            .iter()
            .position(|slot| slot.key == scrim_key)
            .unwrap_or_else(|| panic!("missing scrim slot for {label}"));
        let a11y = kernel.committed_a11y(root, idx as u32);
        assert_eq!(
            a11y.map(|(role, _)| role),
            Some(SemanticRole::Region),
            "{label} scrim must expose SemanticRole::Region, got {a11y:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn destructive_reset_scrim_exposes_region_role_not_button() {
        assert_scrim_is_region(
            NodeKey::from_str("kode/git_log/reset_dialog_overlay"),
            "reset",
            |writer, ctx| {
                let guard = DestructiveResetGuard {
                    target_oid: "0123456789abcdef".to_owned(),
                    short_oid: "0123456".to_owned(),
                    repo_gen: 1,
                    repo_root: std::path::PathBuf::from("."),
                    affected_paths: vec!["main.rs".to_owned()],
                    untracked_paths: Vec::new(),
                    backup_note: "backup".to_owned(),
                    confirmed: false,
                };
                emit_destructive_reset_dialog(
                    writer,
                    ctx,
                    NodeKey::from_str("kode/git_log/reset_dialog_overlay"),
                    &guard,
                    GitLogW9Routes::default(),
                );
            },
        );
    }
}
