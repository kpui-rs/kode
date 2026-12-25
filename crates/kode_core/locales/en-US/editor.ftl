# Editor, tabs, find bar, and markdown preview labels.
editor-tab-new = New Tab
editor-tab-close = Close { $name }
editor-tab-pinned = Pinned { $name }
editor-tab-overflow = Hidden Tabs
editor-tab-split = Split Editor
editor-preview-source = Source
editor-preview-split = Split Preview
editor-preview-rendered = Preview
editor-find-placeholder = Find...
editor-find-replace = Replace
editor-find-replace-all = Replace All
editor-find-case-sensitive = Match Case
editor-find-whole-word = Match Whole Word
editor-find-regex = Regular Expression
editor-find-prev = Previous Match
editor-find-next = Next Match
editor-find-matches = { $count ->
    [0] No matches
    [one] { $count } match
   *[other] { $count } matches
}
editor-blame-toggle = Toggle Inline Blame
editor-welcome-title = Welcome
editor-lsp-trust-heading = Allow Starting Language Server: { $name }
editor-lsp-trust-prompt = About to execute the following external binary. Confirm the path is trusted:
editor-lsp-trust-workspace = Workspace: { $path }
editor-lsp-trust-approve = Trust & Start
editor-lsp-rename-heading = Rename '{ $symbol }' → '{ $new_name }'
editor-lsp-rename-file-edits = { $path } ({ $edits } edit(s))
editor-lsp-rename-apply = Apply Rename
