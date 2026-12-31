# Editor, tabs, find bar, and markdown preview labels.
editor-tab-new = New Tab
editor-tab-close = Close { $name }
editor-tab-pinned = Pinned { $name }
editor-tab-overflow = Hidden Tabs
editor-tab-split = Split Editor
editor-preview-source = Markdown Code
editor-preview-split = Markdown Split
editor-preview-rendered = Markdown Preview
editor-find-placeholder = Find...
editor-find-replace = Replace
editor-find-replace-all = Replace All
editor-find-case-sensitive = Match Case
editor-find-whole-word = Match Whole Word
editor-find-regex = Regular Expression
editor-find-preserve-case = Preserve Case
editor-find-in-selection = In Selection
editor-find-prev = Previous Match
editor-find-next = Next Match
editor-find-close = Close Find
editor-find-matches = { $count ->
    [0] No matches
    [one] { $count } match
   *[other] { $count } matches
}
editor-blame-toggle = Toggle Inline Blame
editor-welcome-title = Welcome
editor-lsp-rename-heading = Rename '{ $symbol }' → '{ $new_name }'
editor-lsp-rename-input-a11y = Rename symbol
editor-lsp-rename-file-edits = { $edits ->
    [one] { $path } ({ $edits } edit)
   *[other] { $path } ({ $edits } edits)
}
editor-lsp-rename-apply = Apply Rename
editor-tab-menu-close = Close
editor-tab-menu-close-others = Close Others
editor-tab-menu-close-right = Close Tabs to the Right
editor-tab-menu-close-left = Close Tabs to the Left
editor-tab-menu-close-saved = Close Saved
editor-tab-menu-close-all = Close All
editor-tab-menu-toggle-pin = Pin / Unpin
editor-tab-menu-rename = Rename
editor-tab-menu-split-right = Split Right
editor-tab-menu-split-down = Split Down
editor-tab-menu-move-window = Move to New Window
editor-tab-menu-move-opposite = Move to Opposite Group
editor-tab-menu-copy-path = Copy Path
editor-tab-menu-copy-rel = Copy Relative Path
editor-tab-menu-reveal = Reveal in File Manager
editor-tabbar-a11y = Editor Tabs
editor-diff-tab-label = Diff · { $name }
editor-empty-open-file = Open a file to start editing
editor-empty-file = Empty file
editor-preview-back-source = Back to Source
editor-preview-csv-summary = CSV { $count } row(s) · offset { $start }..{ $end }
editor-preview-csv-filtered = CSV filter "{ $query }" · { $count } match(es) · offset { $start }
editor-preview-empty-parens = (Empty file)
editor-preview-open-hex = Open as Hex
editor-preview-view-source = View Source
editor-preview-toc = Table of Contents (TOC)
editor-clipboard-queue-full = Paste queue is full; please try again later
editor-clipboard-commit-too-large = Commit message exceeds 16 KiB limit; paste cancelled
editor-clipboard-write-failed = Clipboard write failed; kept existing selection
editor-vim-qa-requested = Requested to close all tabs (:qa!)
editor-vim-ex-sub-done = Executed Ex substitute (single-step Undo available)
editor-vim-unknown-ex = Unknown Ex command: :{ $cmd }
editor-a11y-pane = Editor
editor-empty-hint = Open a file to start editing · Double Shift Search · Ctrl+Shift+N Open File · Ctrl+Alt+S Settings
editor-find-input-label = Find
editor-find-replace-input-label = Replace with
editor-find-replace-short = Replace
editor-find-replace-all-short = All
editor-preview-backdrop-checker = Checkerboard
editor-preview-backdrop-dark = Dark
editor-preview-backdrop-light = Light
editor-preview-released = { $format } · { $width }×{ $height } px · bitmap released (offscreen)
editor-preview-svg-title = SVG · { $nodes } nodes · { $paths } paths · { $count } primitives · { $zoom }%
editor-preview-svg-meta = Backdrop: { $backdrop } · Safe offline vector mode
editor-preview-fit = Fit
editor-preview-image-alt = [Image: { $alt }] ({ $src })
editor-preview-link-copied = Copied link: { $url }
editor-preview-link-anchor-missing = Heading anchor not found: { $anchor }
editor-preview-link-file-missing = Linked file not found: { $path }
editor-preview-link-blocked = Blocked link outside workspace: { $path }

editor-md-mode-source = Source only
editor-md-mode-split = Split preview
editor-md-mode-preview = Preview only

# WP-P5-HYGIENE: UI-flowing editor/preview diagnostics
editor-err-svg-read = SVG read failed: { $err }
editor-err-md-preview-src = Markdown preview source failed: { $err }
editor-err-md-preview-parse = Markdown preview parse failed: { $err }
editor-err-csv-index = CSV preview index failed: { $err }
editor-err-csv-view = CSV preview view failed: { $err }
editor-err-csv-open = CSV preview file could not open: { $err }
editor-err-svg-validate = SVG validation failed: { $err }
editor-err-invalid-utf8 = Invalid UTF-8 content: { $err }

# Missing-on-disk recovery banner
editor-missing-on-disk-notice = This file was deleted or moved on disk.
editor-missing-on-disk-restore = Save to Restore
editor-missing-on-disk-close = Close Tab
editor-tab-missing-on-disk = { $name } (missing on disk)
editor-word-wrap-on = Word Wrap: On
editor-word-wrap-off = Word Wrap: Off
editor-nav-history-oldest = Already at the oldest navigation location
editor-nav-history-newest = Already at the newest navigation location
km-act-goto-matching-bracket = Jump to Matching Bracket
cmd-edit-toggle-case = Toggle Case
editor-quick-fix-lightbulb-a11y = Show Quick Fixes (Alt+Enter)
editor-quick-fix-menu-a11y = Quick Fixes
