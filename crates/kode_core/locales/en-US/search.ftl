# Workspace search and Find in Files modal labels.
search-title = Find in Files
search-placeholder = Search text...
search-include-placeholder = Files to include (e.g. *.rs)
search-exclude-placeholder = Files to exclude (e.g. target/*)
search-open-window = Open in Find Window
search-open-tab = Open in Tab
search-replace-all = Replace All
search-no-results = No results found
search-results-count = { $count ->
    [0] No results
    [one] { $count } result
   *[other] { $count } results
}
search-panel-title = Search
search-in-project-placeholder = Search in project…
search-glob-include = Include: *.rs, src/**
search-glob-exclude = Exclude: target/**
search-replace-placeholder = Replace with…
search-replace-one = Replace
search-replace-all-short = All
search-in-selection-short = Sel
search-find-short = Find…
search-replace-confirm-prompt = Replace { $hits } matches across { $files } files?
search-replace-confirm = Confirm Replace
search-replace-cancel = Cancel
search-replace-no-matches = No matches to replace
search-doc-changed = Document changed; search again before replacing
search-run-find-first = Run search before replacing all
search-replaced-count = Replaced { $count } occurrences
search-replaced-count-undo = Replaced { $count } occurrences (single undo)
search-summary-clean = Replaced { $files ->
    [one] { $files } file
   *[other] { $files } files
} ({ $hits ->
    [one] { $hits } match
   *[other] { $hits } matches
})
search-summary-issues = Replaced { $files ->
    [one] { $files } file
   *[other] { $files } files
} ({ $hits ->
    [one] { $hits } match
   *[other] { $hits } matches
}) · Skipped { $skipped } · Failed { $failed }

# WP-AST-I18N-2: Search lifecycle and error strings
search-status-ready = Ready
search-status-searching = Searching…
search-status-truncated = · truncated
search-status-filtered = { $hits } matches ({ $files } files filtered) · { $count } scanned{ $reason }
search-status-complete = { $hits } matches · { $count } files{ $reason }
search-err-replace-all-cancelled = Document changed; replace all cancelled
search-err-regex-invalid = Invalid regex or document exceeds limit: { $err }
search-err-regex-syntax = Invalid regex: { $err }

search-editor-header = { $count ->
    [one] # Search: { $query } ({ $count } match)
   *[other] # Search: { $query } ({ $count } matches)
}

# Wave 11 Find in Files scopes and filter labels
search-scope-project = Project
search-scope-directory = Directory
search-scope-open-files = Open Files
search-scope-current-file = Current File
search-label-include = Include:
search-label-exclude = Exclude:
search-label-replace = Replace:
search-replace-regex-hint = Replacement ($1, $2 supported in regex mode)
search-query-a11y = Find in Files query

# Wave 24 Search
search-scope-no-active-file = No active file for this scope
search-replace-hit-a11y = Replace match

# Wave 26 Search Engine
search-preserve-case-a11y = Preserve case when replacing
search-include-ignored-a11y = Include ignored files (.gitignore)

# Wave 27 Compact Find/Replace Modal
search-summary-no-matches = No matches
search-summary-matches-files = { $matches ->
    [one] 1 match in { $files ->
        [one] 1 file
       *[other] { $files } files
    }
   *[other] { $matches } matches in { $files ->
        [one] 1 file
       *[other] { $files } files
    }
}
search-summary-matches-files-updating = { $matches ->
    [one] 1 match in { $files ->
        [one] 1 file
       *[other] { $files } files
    } (updating...)
   *[other] { $matches } matches in { $files ->
        [one] 1 file
       *[other] { $files } files
    } (updating...)
}
search-file-mask-label = File mask:
search-file-mask-a11y = Filter by file mask glob
search-file-mask-dropdown-a11y = Choose file mask preset
search-pin-a11y = Pin dialog
search-filter-popover-a11y = Search filter options
search-clear-query-a11y = Clear search query
search-history-a11y = Search history
search-replace-placeholder-short = Replace
search-tab-in-project = In Project
search-tab-directory = Directory
search-tab-open-files = Open Files
search-tab-scope = Scope
search-scope-pill-project = Project Files
search-scope-pill-open = Open Buffers
search-scope-pill-no-dir = Active Dir
search-open-in-new-tab = Open results in new tab
search-footer-ctrl-enter-hint = Ctrl+Enter
search-filter-include-ignored = Include ignored files (.gitignore)
search-filter-exclude-target = Exclude target/**
search-filter-exclude-node = Exclude node_modules/**
search-filter-clear-excludes = Clear exclude globs
