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
    CopyPath,
    CopyRelativePath,
    CopyAsPrompt,
    OpenInTerminal,
    RevealInFileManager,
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

/// Complete ordered Explorer right-click context menu catalog.
pub(crate) const EXPLORER_CONTEXT_MENU: &[ExplorerMenuDescriptor] = &[
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::NewFile,
        label: "新建文件",
        shortcut: "",
        requires_non_root: false,
        requires_clipboard: false,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::NewFolder,
        label: "新建文件夹",
        shortcut: "",
        requires_non_root: false,
        requires_clipboard: false,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::Rename,
        label: "重命名 (F2)",
        shortcut: "F2",
        requires_non_root: true,
        requires_clipboard: false,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::Trash,
        label: "删除到回收站",
        shortcut: "Delete",
        requires_non_root: true,
        requires_clipboard: false,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::Cut,
        label: "剪切",
        shortcut: "Ctrl+X",
        requires_non_root: true,
        requires_clipboard: false,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::Copy,
        label: "复制",
        shortcut: "Ctrl+C",
        requires_non_root: true,
        requires_clipboard: false,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::Paste,
        label: "粘贴",
        shortcut: "Ctrl+V",
        requires_non_root: false,
        requires_clipboard: true,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::CopyPath,
        label: "复制路径",
        shortcut: "",
        requires_non_root: false,
        requires_clipboard: false,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::CopyRelativePath,
        label: "复制相对路径",
        shortcut: "",
        requires_non_root: true,
        requires_clipboard: false,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::CopyAsPrompt,
        label: "作为提示词复制",
        shortcut: "",
        requires_non_root: true,
        requires_clipboard: false,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::OpenInTerminal,
        label: "在终端打开",
        shortcut: "",
        requires_non_root: false,
        requires_clipboard: false,
    },
    ExplorerMenuDescriptor {
        action: ExplorerMenuAction::RevealInFileManager,
        label: "在资源管理器中显示",
        shortcut: "",
        requires_non_root: false,
        requires_clipboard: false,
    },
];
