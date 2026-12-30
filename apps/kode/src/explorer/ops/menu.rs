// @author kongweiguang

//! Ordered right-click context menu descriptors for the Kode Explorer tree.

/// Action identifier for every Explorer context menu entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExplorerMenuAction {
    NewFile,
    NewFolder,
    Rename,
    Trash,
    Cut,
    Copy,
    Paste,
    Duplicate,
    CopyPath,
    CopyRelativePath,
    CopyAsPrompt,
    OpenInTerminal,
    RevealInFileManager,
    ShowFileHistory,
    CompareWithBranch,
}

/// Declarative descriptor for one Explorer right-click context menu item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ExplorerMenuDescriptor {
    pub(crate) action: ExplorerMenuAction,
    pub(crate) label: &'static str,
    pub(crate) shortcut: &'static str,
    pub(crate) requires_non_root: bool,
    pub(crate) requires_clipboard: bool,
}

/// Complete ordered Explorer right-click context menu catalog (labels are Fluent keys).
pub(crate) const EXPLORER_CONTEXT_MENU: &[ExplorerMenuDescriptor] = &[
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::NewFile,
        label: "explorer-menu-new-file",
        shortcut: "",
        requires_non_root: false,
        requires_clipboard: false,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::NewFolder,
        label: "explorer-menu-new-folder",
        shortcut: "",
        requires_non_root: false,
        requires_clipboard: false,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::Rename,
        label: "explorer-menu-rename-f2",
        shortcut: "F2",
        requires_non_root: true,
        requires_clipboard: false,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::Trash,
        label: "explorer-menu-trash-bin",
        shortcut: "Delete",
        requires_non_root: true,
        requires_clipboard: false,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::Cut,
        label: "explorer-menu-cut",
        shortcut: "Ctrl+X",
        requires_non_root: true,
        requires_clipboard: false,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::Copy,
        label: "explorer-menu-copy",
        shortcut: "Ctrl+C",
        requires_non_root: true,
        requires_clipboard: false,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::Paste,
        label: "explorer-menu-paste",
        shortcut: "Ctrl+V",
        requires_non_root: false,
        requires_clipboard: true,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::Duplicate,
        label: "explorer-menu-duplicate",
        shortcut: "",
        requires_non_root: true,
        requires_clipboard: false,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::CopyPath,
        label: "explorer-menu-copy-path",
        shortcut: "",
        requires_non_root: false,
        requires_clipboard: false,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::CopyRelativePath,
        label: "explorer-menu-copy-rel-path",
        shortcut: "",
        requires_non_root: true,
        requires_clipboard: false,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::CopyAsPrompt,
        label: "explorer-menu-copy-prompt",
        shortcut: "",
        requires_non_root: true,
        requires_clipboard: false,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::OpenInTerminal,
        label: "explorer-menu-open-terminal",
        shortcut: "",
        requires_non_root: false,
        requires_clipboard: false,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::RevealInFileManager,
        label: "explorer-menu-reveal",
        shortcut: "",
        requires_non_root: false,
        requires_clipboard: false,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::ShowFileHistory,
        label: "git-show-file-history",
        shortcut: "",
        requires_non_root: false,
        requires_clipboard: false,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::CompareWithBranch,
        label: "git-compare-with-branch",
        shortcut: "",
        requires_non_root: true,
        requires_clipboard: false,
    },
];
