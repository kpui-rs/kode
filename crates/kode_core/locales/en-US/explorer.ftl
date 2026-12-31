# Explorer project tree and workspace file actions.
explorer-title = Project
explorer-header-new-file = New File
explorer-header-new-folder = New Folder
explorer-header-refresh = Refresh
explorer-header-collapse-all = Collapse All
explorer-header-locate = Locate Current File
explorer-header-more = More Options
explorer-menu-show-ignored = Show Ignored Files
explorer-menu-hide-ignored = Hide Ignored Files
explorer-menu-open = Open
explorer-menu-rename = Rename
explorer-menu-trash = Move to Trash
explorer-menu-copy-path = Copy Path
explorer-project-switch = Switch Project
explorer-project-recent = Recent Projects
explorer-project-empty = No recent projects
explorer-project-current = Current
explorer-project-current-heading = Current Project
explorer-file-count = { $count ->
    [one] { $count } file
   *[other] { $count } files
}
explorer-index-spawn-failed = Failed to start file index thread: { $err }
explorer-index-root-missing = Workspace directory does not exist: { $path }
explorer-menu-new-file = New File
explorer-menu-new-folder = New Folder
explorer-menu-rename-f2 = Rename
explorer-menu-trash-bin = Move to Recycle Bin
explorer-menu-cut = Cut
explorer-menu-copy = Copy
explorer-menu-paste = Paste
explorer-menu-copy-rel-path = Copy Relative Path
explorer-menu-copy-prompt = Copy as Prompt
explorer-menu-open-terminal = Open in Terminal
explorer-menu-reveal = Reveal in File Explorer
explorer-rename-title = Rename: { $name }
explorer-trash-kind-dir = folder
explorer-trash-kind-file = file
explorer-trash-confirm-msg = Move { $label } "{ $path }" to Recycle Bin?
explorer-trash-safe-note = If the system Recycle Bin is unavailable, Kode keeps the original file without permanently deleting it.
explorer-tree-a11y = File Tree
explorer-tree-empty = No files
explorer-dir-read-failed = Failed to read directory { $path }: { $err }

explorer-outline-empty = No symbols in current file
explorer-drag-rejected = Cannot move item here ({ $reason })
explorer-header-filter = Filter Files
explorer-filter-placeholder = Filter files...
explorer-filter-clear = Clear Explorer Filter
explorer-filter-empty = No matching files
explorer-filter-no-matches = No matches
explorer-drag-cycle = Cannot move a folder into itself or a subfolder
explorer-drag-collision = An item already exists at "{ $dest }"
explorer-drag-stale = Workspace changed during drag; please retry
explorer-drag-root-protected = The workspace root folder cannot be moved
explorer-drag-invalid-dest = Invalid destination folder

# Wave 24 Explorer
explorer-menu-duplicate = Duplicate
dialog-explorer-duplicated = Duplicated to: { $path }
explorer-trashed-batch = Moved { $count } items to Recycle Bin
explorer-menu-filter-files = Filter Files…
explorer-menu-sort-name = Sort by Name
explorer-menu-sort-type = Sort by Type
explorer-menu-show-dotfiles = Show Dotfiles
explorer-menu-hide-dotfiles = Hide Dotfiles

# Wave 33 Explorer UX
explorer-new-popup-title = New
explorer-new-popup-file = File
explorer-new-popup-directory = Directory
explorer-new-popup-rust-file = Rust File
explorer-menu-always-select-opened = Always Select Opened File

# Wave 48 Explorer depth
explorer-copied-path = Copied path: { $path }
explorer-reveal-failed = Failed to reveal "{ $path }": { $reason }
explorer-open-terminal-failed = Failed to open terminal in "{ $path }": { $reason }

# Wave 52 Explorer sort options
explorer-menu-folders-first = Folders Always on Top
explorer-setting-sort-by = Explorer Sort Order
explorer-setting-sort-by-desc = Sort siblings in the Project tree by name or file extension.
explorer-setting-folders-first-desc = Keep directories grouped above files when sorting the Project tree.

# Wave 56 Explorer multi-select drag-and-drop and delete safety
explorer-drag-same-parent = Item is already in this folder
explorer-drag-moved-one = Moved { $name }
explorer-drag-moved-batch = Moved { $count } items to { $dest }
explorer-drag-copied-one = Copied { $name }
explorer-drag-copied-batch = Copied { $count } items to { $dest }
explorer-drag-ghost-move-one = Moving { $name }
explorer-drag-ghost-move-many = Moving { $count } items
explorer-drag-ghost-copy-one = Copying { $name }
explorer-drag-ghost-copy-many = Copying { $count } items
explorer-drag-root-label = project root
explorer-trash-confirm-batch-msg = Delete { $count } selected items?
explorer-trash-confirm-batch-more = …and { $count } more
explorer-trash-confirm-batch-notice = Confirm moving { $count } selected items to Recycle Bin
explorer-permanent-delete-title = Permanently delete { $label } "{ $path }"?
explorer-permanent-delete-warning = Recycle Bin is unavailable on this volume. Deleting permanently cannot be undone.
explorer-permanent-delete-action = Permanently Delete
explorer-permanent-delete-skipped = Recycle Bin unavailable; confirm permanent delete or cancel ({ $remaining } remaining skipped)
explorer-permanent-delete-unavailable = Recycle Bin is unavailable on this volume; confirm permanent delete or cancel
