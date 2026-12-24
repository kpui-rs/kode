// @author kongweiguang

//! Real Explorer tree rows with file-type tints, Git status coloring, and viewport virtualization.

use kode_core::workspace::GitFileStatus;
use kpui::prelude::{IconId, SlotWriter, StyleId};

use super::super::common::{RenderContext, git_style, key};
use crate::workbench_app::shell_state::{ListViewport, side_dock_visible_rows};

const EXPLORER_HEADER_OVERHEAD_PX: f32 = 40.0;
const ROW_HEIGHT_PX: f32 = 24.0;

/// Semantic icon tint group derived from a file name or extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FileTint {
    Rust,
    Config,
    Markdown,
    Script,
    DotGit,
    Default,
}

/// Emits the viewport-bounded Explorer slice without touching the filesystem during emission.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/project/tree");
    let rows = &context.view.explorer_rows;
    let visible_rows = side_dock_visible_rows(
        context.viewport.height.0,
        context.drawer,
        context.diff_toolbar,
        EXPLORER_HEADER_OVERHEAD_PX,
        ROW_HEIGHT_PX,
    );
    let vp = ListViewport::new(
        context.shell.w6.scroll.explorer,
        visible_rows,
        2,
        rows.len(),
    );
    let range = vp.visible_range();
    let has_scroll = vp
        .scrollbar_thumb(visible_rows as f32 * ROW_HEIGHT_PX)
        .is_some();

    writer.container(node, context.styles.shell.dock.body, |writer| {
        if rows.is_empty() {
            writer.text_static(node.child(1), context.styles.text.dim, "暂无文件");
        }
        for row in &rows[range] {
            let directory = row.has_children;
            let path_id = context.intern(&row.path);
            let action = if directory {
                context.routes.toggle_dir.bind(path_id)
            } else {
                context.routes.open_file.bind(path_id)
            };
            let style = if row.selected {
                context.styles.shell.dock.tree_row_selected
            } else {
                context.styles.shell.dock.tree_row
            };
            let icon_style = if directory {
                context.styles.text.muted
            } else {
                file_icon_style(context, &row.label)
            };
            let label_style = file_label_style(context, row.status);
            writer.row(row.key, style, |writer| {
                writer.on_click(action);
                let indentation = "  ".repeat(usize::from(row.depth));
                writer.text_styled(node.child(1), context.styles.text.dim, &indentation);
                if directory {
                    let chevron = if row.expanded {
                        IconId::ChevronDown
                    } else {
                        IconId::ChevronRight
                    };
                    writer.icon(node.child(2), chevron, context.styles.text.dim);
                }
                let file_icon = if !directory {
                    IconId::File
                } else if row.expanded {
                    IconId::FolderOpen
                } else {
                    IconId::Folder
                };
                writer.icon(node.child(3), file_icon, icon_style);
                writer.text_styled(node.child(4), label_style, &row.label);
                if let Some(badge) = row.badge {
                    writer.text_static(node.child(5), git_style(context, row.status), badge);
                }
            });
        }
        if has_scroll {
            writer.begin_container(node.child(999), context.styles.shell.dock.scrollbar_track);
            writer.begin_container(node.child(1000), context.styles.shell.dock.scrollbar_thumb);
            writer.end();
            writer.end();
        }
    });
}

/// Classifies a filename into a crisp visual icon tint category.
fn classify_file_tint(label: &str) -> FileTint {
    let lower = label.to_ascii_lowercase();
    if lower.starts_with(".git") {
        return FileTint::DotGit;
    }
    match lower.rsplit_once('.').map(|(_, ext)| ext) {
        Some("rs") => FileTint::Rust,
        Some("toml" | "json" | "jsonc" | "yml" | "yaml") => FileTint::Config,
        Some("md" | "mdx") => FileTint::Markdown,
        Some("ts" | "js" | "tsx" | "jsx" | "mjs" | "cjs") => FileTint::Script,
        _ => FileTint::Default,
    }
}

/// Maps a filename to a pre-registered theme style for crisp file-type differentiation.
fn file_icon_style(context: &RenderContext<'_>, label: &str) -> StyleId {
    match classify_file_tint(label) {
        FileTint::Rust => context.styles.syntax.keyword,
        FileTint::Config | FileTint::Script => context.styles.text.warn,
        FileTint::Markdown => context.styles.text.accent,
        FileTint::DotGit => context.styles.text.dim,
        FileTint::Default => context.styles.text.muted,
    }
}

/// Applies a subtle Git status tint on modified, added, deleted, conflicted, or ignored filenames.
const fn file_label_style(context: &RenderContext<'_>, status: GitFileStatus) -> StyleId {
    match status {
        GitFileStatus::Clean => context.styles.text.body,
        GitFileStatus::Ignored => context.styles.text.dim,
        _ => git_style(context, status),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_explorer_file_extensions_consistently() {
        assert_eq!(classify_file_tint("main.rs"), FileTint::Rust);
        assert_eq!(classify_file_tint("Cargo.toml"), FileTint::Config);
        assert_eq!(classify_file_tint("settings.json"), FileTint::Config);
        assert_eq!(classify_file_tint("ci.yaml"), FileTint::Config);
        assert_eq!(classify_file_tint("README.md"), FileTint::Markdown);
        assert_eq!(classify_file_tint("app.tsx"), FileTint::Script);
        assert_eq!(classify_file_tint("index.js"), FileTint::Script);
        assert_eq!(classify_file_tint(".gitignore"), FileTint::DotGit);
        assert_eq!(classify_file_tint("LICENSE"), FileTint::Default);
    }
}
