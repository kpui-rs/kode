# Confirmation, close negotiation, rebase, and notification dialogs.
dialog-close-title = Unsaved Changes
dialog-close-save = Save and Close
dialog-close-discard = Discard Changes
dialog-close-cancel = Cancel
dialog-problems-current = Current File
dialog-problems-workspace = Workspace
dialog-problems-empty-file = No errors or warnings in current file
dialog-problems-empty-workspace = No errors or warnings in workspace
dialog-notifications-title = Notifications
dialog-notifications-empty = No notifications
dialog-notifications-clear = Clear All
dialog-reset-hard-title = Confirm Hard Reset
dialog-reset-hard-confirm = Reset Hard
dialog-shortcuts-title = Keyboard Shortcuts
dialog-shortcuts-press-keys = Press desired key combination...
dialog-host-action-failed = System operation failed ({ $action }): { $reason }
dialog-explorer-cut = Cut: { $target }
dialog-explorer-copied = Copied: { $target }
dialog-explorer-pasted = Paste complete ({ $count } items)
dialog-explorer-trashed = Moved to Trash: { $path }
dialog-replace-no-matches = No matches to replace
dialog-replace-prepare-skipped = Unable to prepare replace ({ $count } files skipped)
dialog-replace-one-done = Replaced 1 match: { $path }
dialog-replace-dirty-conflict = File has unsaved changes; added to conflict queue: { $path }
dialog-replace-external-skipped = File modified externally; skipped replace: { $path }
dialog-replace-failed = Replace failed for { $path }: { $reason }
dialog-replace-all-summary = Replaced { $files ->
    [one] { $files } file
   *[other] { $files } files
} / { $hits ->
    [one] { $hits } match
   *[other] { $hits } matches
} (reloaded { $reloaded }, conflicts { $conflicts }, skipped { $skipped }, failed { $failed })
dialog-lsp-completion-suppressed = Completion suppressed (IME composing or document changed)
dialog-lsp-edit-stale = Document changed; discarded stale completion edit
dialog-lsp-edit-range = Invalid completion edit range
dialog-lsp-edit-overlap = Completion edit ranges overlap; canceled
dialog-lsp-edit-line-oob = Completion edit line out of bounds
dialog-lsp-edit-utf8 = Completion edit column not on a UTF-8 boundary
dialog-workspace-switched = Switched workspace: { $title }
dialog-goto-def-pending = Go to Definition will be enabled with LSP integration
dialog-move-tab-new-window = Requested opening tab in a new window
dialog-lsp-no-definition = No definition found
dialog-lsp-no-type-definition = No type definition found
dialog-lsp-no-implementation = No implementation found
dialog-lsp-definitions = Definitions
dialog-lsp-type-definitions = Type Definitions
dialog-lsp-implementations = Implementations
dialog-lsp-references = References
dialog-lsp-no-server = No language server is running
dialog-lsp-no-document = No active document
dialog-lsp-document-not-open = The active document is not open on the language server
dialog-lsp-invalid-offset = The symbol position is no longer valid
dialog-lsp-worker-failed = Could not start a language server worker: { $detail }
dialog-lsp-request-id-exhausted = Language server request identifiers are exhausted
dialog-lsp-controller-busy = The workbench is busy
dialog-lsp-open-failed = Could not open the target: { $detail }
dialog-lsp-not-file = The target is not a file
dialog-lsp-default-symbol = symbol
dialog-lsp-default-rename = { $symbol }_renamed
dialog-lsp-no-references = No references found
dialog-lsp-no-rename = No rename edits available at cursor
dialog-lsp-format-noop = Document already formatted
dialog-lsp-format-done = Formatted document ({ $count } edit(s))
dialog-lsp-rename-applied = { $count ->
    [one] Applied rename in { $count } file
   *[other] Applied rename across { $count } files
}
dialog-lsp-err-timeout = Language server request timed out
dialog-lsp-err-disconnected = Language server disconnected
dialog-lsp-err-cancelled = Language server request canceled
dialog-lsp-err-stale = Document changed before language server replied
dialog-lsp-err-generic = Language server error: { $detail }
dialog-lsp-no-code-actions = No code actions available at cursor
dialog-lsp-code-action-no-edit = Code action does not include a workspace edit
dialog-lsp-code-action-applied = Applied "{ $title }" across { $count } file(s)
dialog-lsp-ws-symbols-title = Workspace Symbols
dialog-lsp-ws-symbols-empty = No matching workspace symbols
