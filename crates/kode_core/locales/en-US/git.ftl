# Git commit, branch picker, log graph, and diff labels.
git-panel-commit = Commit
git-panel-log = Git Log
git-branch-switch = Switch Branch
git-branch-filter = Filter branches...
git-branch-pull = Pull
git-branch-pull-rebase = Pull --rebase
git-branch-push = Push
git-branch-fetch = Fetch
git-branch-new = New Branch
git-branch-new-worktree = New Worktree
git-branch-group-favorites = Favorites
git-branch-group-recent = Recent
git-branch-group-local = Local
git-branch-group-remote = Remote
git-branch-empty = No branches found
git-branch-create-checkout = Checkout after creation
git-commit-placeholder = Commit Message
git-commit-amend = Amend
git-commit-button = Commit ({ $count })
git-commit-no-changes = No changes
git-group-status = Group by Status
git-group-directory = Group by Directory
git-group-flat = Flat List
git-diff-title = Diff
git-conflicts-count = { $count ->
    [0] No conflicts
    [one] { $count } conflict
   *[other] { $count } conflicts
}
git-branch-not-found = Local branch '{ $branch }' not found
git-branch-delete-current = Cannot delete currently checked out branch '{ $branch }'; switch to another branch first
git-branch-delete-worktree = Branch '{ $branch }' is checked out in another worktree and cannot be deleted
git-branch-delete-unmerged-warn = Branch '{ $branch }' is not fully merged into HEAD; deleting it may orphan commits
git-branch-merge-busy = Cannot merge while { $op } is in progress; continue or abort first
git-branch-merge-not-found = Branch '{ $branch }' to merge was not found
git-branch-merge-self = Cannot merge branch '{ $branch }' into itself
git-branch-merge-dirty-warn = Workspace has uncommitted changes; consider committing or stashing before merging
git-branch-delete-rejected = Branch deletion rejected
git-branch-delete-unmerged-confirm = Branch is not merged; explicit force delete confirmation is required
git-branch-merge-rejected = Branch merge rejected
git-branch-merging = Merging '{ $branch }' in background…
git-stage-conflict = Resolve conflicts before staging: { $path }
git-stage-folder-conflict = Folder contains conflicts; resolve them before staging: { $path }
git-committed-and-pushed = Committed and pushed { $short }
git-committed = Committed { $short }
git-committed-and-pushed-subject = Committed and pushed { $short }: { $subject }
git-committed-subject = Committed { $short }: { $subject }
git-committing = Committing…
git-committed-hook = Committed { $short } (hook modified or unexpected state; auto-push paused)
git-committed-push-failed = Committed { $short }, push failed: { $reason }
git-committed-push-pending = Committed { $short }, push pending retry: { $reason }
git-committed-staged = Committed staged changes { $short }
git-committed-staged-hook = Committed staged changes { $short } (modified by hook)
git-pushed-ref = Pushed { $short } -> { $branch }
git-push-rejected-no-force = Push rejected (no force push): { $reason }
git-push-failed = Push failed: { $reason }
git-push-unknown = Push returned unknown state
git-push-diverged = Repository { $repo } branch { $branch } has diverged; resolve or confirm --force-with-lease
git-push-label = Push { $label }
git-push-success = Pushed { $count } commits to { $label }
git-push-bg = Pushing { $count } commits in background…
git-push-force-label = Force Push ({ $remote }/{ $branch })
git-push-force-done = Force pushed to { $remote }/{ $branch } (--force-with-lease)
git-push-force-bg = Force pushing to { $remote }/{ $branch }…
git-update-up-to-date = Project is already up to date
git-update-ff = Fast-forwarded to { $short }
git-update-diverged-title = Branch diverged (choose Rebase, Merge, or Cancel)
git-update-diverged-notice = Update paused: branch diverged ({ $message })
git-update-no-upstream-title = No upstream tracking branch configured
git-update-failed = Update failed: { $message }
git-branch-created-switched = Created and switched to branch { $name }
git-branch-created = Created branch { $name }
git-branch-switched = Switched to branch { $name }
git-branch-deleted-force = Force deleted branch (-D): { $name }
git-branch-deleted = Deleted branch: { $name }
git-branch-delete-failed = Delete branch failed
git-fetch-done = Finished git fetch --prune
git-op-conflict-count = { $label } has { $count } conflict files; resolve then continue or abort
git-backup-ref-suffix = (backup ref kept: { $ref })
git-op-failed-plain = { $label } failed{ $suffix }
git-op-failed-stderr = { $label } failed: { $stderr }{ $suffix }
git-merge-up-to-date = Current branch is already up to date
git-hunk-prev = Prev
git-hunk-next = Next
git-hunk-revert = Revert
git-hunk-show-full-diff = Show Full Diff
git-merge-done = Merge complete
git-merge-done-detail = Merge complete: { $detail }
git-merge-conflicts = Merge has { $count } conflict files; continue or abort in Git Log
git-merge-failed = Merge branch failed
git-merge-failed-stderr = Merge branch failed: { $stderr }
git-op-running-bg = Running { $op } in background…
git-diverged-rebase-label = Rebase Update
git-diverged-rebase-done = Rebased update (git pull --rebase)
git-diverged-merge-label = Merge Update
git-diverged-merge-done = Merged update (git pull --no-rebase)
git-staging-mode-notice = Switched to Staging mode; verify staged changes before committing
git-undo-busy = Repository is running rebase/merge; cannot undo last commit
git-undo-hidden = Current commit cannot be undone (unborn or already pushed)
git-undo-soft-label = Soft undo last commit
git-undo-soft-done = Soft-undid last commit (git reset --soft HEAD~1)
git-undo-soft-bg = Soft-undoing last commit (git reset --soft HEAD~1)…
git-undo-root-empty = Current branch has no commits to undo
git-undo-root-has-parent = HEAD has a parent commit; use soft undo instead of deleting HEAD
git-undo-root-label = Undo root commit
git-undo-root-done = Rewound root commit to unborn branch
git-undo-root-bg = Rewinding root commit…
git-gitignore-invalid = Invalid .gitignore path: { $path }
git-gitignore-added = Added to .gitignore: { $path }
git-gitignore-exists = Already in .gitignore: { $path }
git-amend-label = Amend (M)
git-commit-btn-count = Commit ({ $count })
git-commit-and-push-btn = Commit & Push
git-last-commit-full = Last: { $short } { $subject }
git-last-commit-short = Last: { $short }
git-last-commit-fallback = Last Commit
git-undo-btn = Undo
git-drawer-stashes = Stashes (0)
git-drawer-worktrees = Worktrees (1)
git-drawer-recent = Recent History
git-reset-backup-note = A recoverable backup ref refs/kode-backup/reset-<timestamp> will be created first ({ $tracked } tracked changes, { $untracked } untracked files; untracked files are kept).
git-reset-unconfirmed = Hard reset not confirmed; canceled
git-reset-stale-repo = Repository state changed (expected gen={ $expected }, current gen={ $current }); re-check affected paths
git-reset-backup-failed = Failed to create hard reset backup ref: { $err }
git-menu-stale = Commit menu expired (expected gen={ $expected }, current gen={ $current }); right-click again
git-copy-hash-label = Hash
git-copy-msg-label = Commit message
git-copied-item = Copied { $label }
git-create-branch-from = Creating branch from commit { $short }
git-cherry-pick-label = Cherry-Pick
git-cherry-pick-bg = Cherry-picking commit { $short }…
git-cherry-pick-done = Cherry-picked commit { $short }
git-revert-label = Revert
git-revert-bg = Reverting commit { $short }…
git-revert-done = Reverted commit { $short }
git-checkout-busy = Cannot checkout commit while { $op } is in progress
git-checkout-dirty = Workspace has uncommitted changes; commit or stash first
git-checkout-label = Checkout Commit
git-checkout-bg = Checking out detached commit { $short }…
git-checkout-done = Checked out detached commit { $short }
git-reset-mixed-busy = Cannot run Mixed reset while { $op } is in progress
git-reset-mixed-label = Mixed Reset
git-reset-mixed-bg = Mixed-resetting to { $short }…
git-reset-mixed-done = Mixed-reset to { $short } (working tree changes kept)
git-op-already-running = { $op } is already in progress; continue or abort first
git-continue-conflicts = { $count } conflict files remain unresolved; cannot continue
git-continue-unsupported = Continuing { $op } is not supported yet
git-continue-label = Continue Operation
git-continue-bg = Continuing { $op }…
git-continue-done = Completed { $op }
git-abort-unsupported = Aborting { $op } is not supported yet
git-abort-label = Abort Operation
git-abort-bg = Aborting { $op }…
git-abort-done = Aborted { $op }
git-diff-side-index = Index
git-diff-side-worktree = Worktree
git-diff-side-index-full = Index (Staged)
git-diff-side-worktree-full = Worktree (Working)
git-diff-side-empty = Empty Commit
git-diff-side-parent = Parent
git-diff-side-current = Current
git-diff-summary-fallback = Diff summary fallback: { $reason } (old { $old } B / new { $new } B)
git-diff-back-to-log = ← Back to Log
git-diff-ln-ln = Ln · Ln
git-diff-collapse-unchanged = ↕ Collapse { $count } unchanged lines
git-diff-expand-unchanged = ↕ { $count } unchanged lines
git-diff-no-changes = No differences
git-no-uncommitted = No uncommitted changes in workspace
git-uncommitted-missing = Selected uncommitted file no longer exists
git-uncommitted-no-menu = Uncommitted row does not support commit actions menu
git-commit-not-in-list = Selected commit is no longer in the list
git-menu-not-open = Commit context menu is not open
git-reset-none-pending = No hard reset awaiting confirmation
git-reset-hard-label = Hard Reset
git-reset-hard-done = Hard-reset to { $short } (backup ref: { $ref })
git-reset-hard-bg = Hard-resetting to { $short } (backup ref: { $ref })…
git-no-conflict-op = No active conflict operation
git-uncommitted-label = Uncommitted Changes
git-uncommitted-stale = Uncommitted snapshot expired (expected gen={ $expected }, current gen={ $current }); refresh and retry
git-filter-branch = Branch
git-filter-author = Author
git-filter-user = User
git-filter-date = Date
git-filter-path = Path
git-filter-query-hint = Text or hash
git-date-all = All
git-date-today = Today
git-date-7d = Last 7 days
git-date-30d = Last 30 days
git-date-1y = Last 1 year
git-menu-copy-hash = Copy Hash
git-menu-copy-msg = Copy Commit Message
git-menu-branch-here = New Branch Here
git-menu-checkout = Checkout Commit
git-menu-cherry-pick = Cherry-Pick
git-menu-revert = Revert
git-menu-reset-mixed = Reset Mixed Here
git-menu-reset-hard = Reset Hard Here
git-op-merge-name = Merge
git-op-merge-continue = Continue Merge
git-op-merge-abort = Abort Merge
git-op-rebase-name = Rebase
git-op-rebase-continue = Continue Rebase
git-op-rebase-abort = Abort Rebase
git-op-cherry-name = Cherry-Pick
git-op-cherry-continue = Continue Cherry-Pick
git-op-cherry-abort = Abort Cherry-Pick
git-op-revert-name = Revert
git-op-revert-continue = Continue Revert
git-op-revert-abort = Abort Revert
git-op-bisect-name = Bisect
git-op-continue-generic = Continue
git-op-abort-generic = Abort
git-op-am-name = Apply Mailbox (am)
git-op-am-continue = Continue Apply
git-op-am-abort = Abort Apply
git-banner-clear = { $name } in progress; conflicts resolved, ready to continue or abort
git-banner-conflicts = { $name } in progress; { $count } conflict files
git-filter-heading = Filter: { $label }
git-filter-clear-dim = All (clear filter)
git-filter-no-options = No options available
git-commit-gen-header = Commit { $short }
git-reset-confirm-title = Confirm hard reset to { $short }?
git-reset-keep-untracked = Keeping { $count } untracked files: { $list }
git-reset-confirm-btn = Create Backup & Reset Hard
git-log-open-repo = Open a Git repository to view commit history
git-log-loading = Loading commit history...
git-log-loading-more = Loading more commits…
git-log-load-more-failed = Failed to load more commits (click to retry)
git-log-refs-search-placeholder = Search branches or tags
git-log-no-matches = No commits match current filters
git-log-all-refs = All Refs ({ $count })
git-log-conflict-badge = Conflicts { $count }
git-log-prev-page = Previous
git-log-load-more = Load More Commits…
git-log-next-page = Next
git-branch-force-delete = Force Delete (-D)
git-branch-no-remotes = No remotes configured
git-branch-no-stashes = No stashes
git-branch-smart-carry = Carry Changes
git-branch-smart-stash = Smart Checkout (Stash & Switch)
git-discard-restored-deleted = Restored deleted file from HEAD: { $path }
git-discard-restored-backup = Restored { $path } (backup: { $backup })
git-merge-branch-done = Merged branch: { $name }
git-force-push-label = Safe Force Push ({ $remote }/{ $branch })
git-force-push-done = Safely force-pushed to { $remote }/{ $branch } (--force-with-lease)
git-force-push-bg = Safely force-pushing to { $remote }/{ $branch }…
git-commit-staged-done = Committed staged changes { $short }
git-commit-staged-hook = Committed staged changes { $short } (modified by hook)
git-commit-push-pending = Committed { $short }, push pending retry: { $reason }
git-push-done = Pushed { $short } -> { $branch }
git-diff-stage-lines = Stage Lines ({ $count })
git-diff-unstage-lines = Unstage Lines ({ $count })
git-diff-revert-lines = Revert Lines ({ $count })
git-merge-prev = ◀ Prev
git-merge-next = Next ▶
git-merge-all-ours = All Ours
git-merge-all-theirs = All Theirs
git-merge-accept-ours = Accept Ours
git-merge-accept-theirs = Accept Theirs
git-merge-accept-both = Accept Both
git-merge-undo = ↺ Undo
git-discard-confirm-title = Discard changes in '{ $path }'? A backup copy will be kept for recovery.
git-discard-confirm-btn = Discard Changes
git-stash-apply = Apply
git-stash-diff = Diff
git-stash-drop = Drop
git-push-rejected = Push rejected: { $reason }
git-push-blocked-diverged = Repository { $repo } branch { $branch } diverged; resolve or confirm --force-with-lease
git-push-repo-label = Push { $label }
git-push-repo-done = Pushed { $count } commit(s) to { $label }
git-branch-worktree-blocked = Branch '{ $branch }' is checked out in worktree: { $path }
git-branch-force-delete-confirm = Force delete '{ $branch }' (-D)? { $count } unmerged commit(s) may become unreachable.
git-branch-smart-checkout-title = Smart Checkout to '{ $branch }' ({ $count } dirty files)
git-diff-stage-count = Stage ({ $count })
git-merge-inline-accept-current = Accept Current
git-merge-inline-accept-incoming = Accept Incoming
git-merge-inline-accept-both = Accept Both
git-merge-inline-3pane = 3-Pane Merge
git-merge-inline-remaining = { $count } conflict(s) remaining
git-merge-inline-badge = Conflict #{ $index }
git-merge-inline-badge-of = Conflict #{ $index } / { $total }
git-merge-inline-action-a11y = { $action } (Conflict #{ $index })
git-merge-inline-resolved-indexed-toast = Resolved conflict #{ $index } ({ $action })
git-merge-header-no-base = Current (HEAD) | Result | Incoming (No common ancestor)
git-merge-header-readonly = Parent 1 | Merge Result (Read-Only) | Parent 2
git-merge-header-editable = Current (HEAD) | Result (Editable) | Incoming
git-merge-footer-status = Resolved: { $resolved } · Remaining: { $remaining }
git-merge-apply-resolved = Apply & Mark Resolved
git-branch-not-merged-warn = Branch '{ $branch }' is not fully merged; confirm Force Delete (-D)
git-branch-favorite-added = Added favorite: { $ref }
git-branch-favorite-removed = Removed favorite: { $ref }
git-branch-worktrees-summary = Worktrees ({ $count }): { $list }
git-branch-detached = detached
git-worktree-main = main
git-worktree-linked = linked
git-worktree-locked = [locked]
git-details-empty = Select a commit to view details
git-details-vrow-title = { $label } · { $count } file(s)
git-details-vrow-summary = Staged { $staged } · Unstaged { $unstaged } · Untracked { $untracked }
git-details-vrow-conflicts = { $count } conflict file(s); resolve before committing
git-details-vrow-gen = Snapshot generation: gen #{ $gen }
git-details-hash = Hash: { $short }
git-details-full-hash = Full hash: { $short }
git-details-parents-many = Parents ({ $count }):
git-details-parents-one = Parent:
git-details-files-changed = { $count ->
    [one] { $count } file changed
   *[other] { $count } files changed
}
git-commit-group-staged = Staged
git-commit-group-partial = Partially Staged
git-commit-group-conflict = Conflicts
git-commit-group-unstaged = Unstaged
git-uncommitted-stale-short = Uncommitted snapshot expired; refresh and retry

# WP-AST-I18N-2: Git commit, branch, log, diff, and error strings
git-commit-group-by-status = Group by Status
git-commit-group-by-dir = Group by Directory
git-commit-group-by-flat = Flat List
git-commit-expand-all = Expand All
git-commit-collapse-all = Collapse All
git-commit-refresh = Refresh Changes
git-commit-push-rejected-short = Push rejected { $short } (no force push)
git-commit-pending-push = Commit { $short } pending push
git-commit-retry-push = Retry Push
git-commit-close = Close
git-commit-diverged-rebase = Rebase
git-commit-diverged-merge = Merge
git-commit-diverged-force = Force?
git-commit-cancel = Cancel
git-commit-partial-title = Partially staged: { $path }
git-commit-staged-only = Commit Staged Only
git-commit-switch-staging = Switch to Staging & Commit
git-commit-stage-remaining = Stage Remaining
git-commit-unstage-all = Unstage All
git-commit-view-hunk = View Hunk
git-commit-dirty-title = Unsaved changes in file: { $path }
git-commit-save-and-stage = Save & Stage
git-commit-stage-disk-only = Stage Disk Version Only

git-branch-filter-a11y = Filter branches
git-branch-filter-placeholder = Search branches, actions, repositories
git-branch-action-update = Update Project…
git-branch-action-commit = Commit…
git-branch-action-push = Push…
git-branch-action-new = New Branch…
git-branch-action-log = Git Log
git-branch-base-commit = Based on commit { $short }
git-branch-name-placeholder = e.g. feature/foo
git-branch-checkout-after = Checkout after creating
git-branch-create = Create
git-branch-section-favorites = Favorites
git-branch-section-recent = Recent
git-branch-section-local = Local
git-branch-section-remote = Remote
git-branch-favorite-a11y = Favorite { $branch }
git-branch-merge-a11y = Merge { $branch }
git-branch-merge-into = Merge '{ $branch }' into '{ $current }'
git-branch-toast-title = Git Branches
git-branch-delete-a11y = Delete { $branch }
git-branch-detached-at = Detached HEAD @ { $short }
git-branch-smart-checkout-msg = Smart checkout to { $branch }
git-branch-create-fallback = Create branch "{ $branch }"

git-log-rail-toggle-tree = Collapse/Expand Branch Tree
git-log-rail-new-branch = New/Switch Branch
git-log-rail-fetch = Fetch Remote Refs
git-log-rail-clear-filters = Clear All Filters
git-log-rail-locate-head = Locate Current HEAD Commit
git-log-rail-options = Branch View Options
git-log-rail-expand-all = Expand All Change Directories
git-log-rail-collapse-all = Collapse All Change Directories
git-log-console-header = Git Console (Redacted Audit Log)
git-log-console-empty = No Git commands recorded yet
git-console-clear = Clear Console
git-console-count = ({ $count })
git-console-count-capped = ({ $count }/{ $cap })
git-log-refs-heading = Branches / Tags · { $count }
git-log-ref-local = Local
git-log-ref-remote = Remote
git-log-ref-tag = Tags
git-log-ref-head-current = HEAD (Current Branch)
git-log-ref-group-count = { $label } ({ $count })
git-log-options-title = Branch View Options
git-log-options-hint = Click a branch to filter the commit graph
git-log-options-tree-on = Directory grouping: On
git-log-options-tree-flat = Directory grouping: Flat
git-log-options-tags-enabled = Show tags: Enabled

git-diff-readonly = Read-Only
git-diff-mode-worktree = Worktree
git-diff-mode-index = Staged
git-diff-stage-hunk = Stage Hunk
git-diff-stage-hunk-n = Stage Hunk #{ $index }
git-diff-revert-hunk = Revert Hunk
git-diff-revert-hunk-n = Revert Hunk #{ $index }
git-diff-unstage-hunk-n = Unstage Hunk #{ $index }
git-diff-word-wrap = Wrap

git-err-empty-path = File path cannot be empty
git-err-invalid-path = Invalid file path: { $path }
git-err-not-regular-file = File does not exist or is not a regular file: { $path }
git-err-create-backup-dir = Failed to create backup directory: { $err }
git-err-backup-file = Failed to back up file: { $err }
git-err-no-restore-changes = No restorable changes for file: { $path }
git-err-conflict-before-restore = Resolve conflicts before restoring file: { $path }
git-err-unstage-before-restore = File has staged changes only; unstage first: { $path }
git-err-remove-untracked = Failed to remove untracked file (backup kept at { $path }): { $err }
git-notice-restore-label = Restore { $path }
git-notice-restored = Restored { $path } (backup: { $err })
git-err-read-gitignore = Failed to read .gitignore: { $err }
git-err-write-gitignore = Failed to write .gitignore: { $err }
git-err-resolve-push-target = Failed to resolve push target: { $err }
git-notice-amend-draft-kept = Amend enabled; previous draft saved and will restore on cancel
git-err-repo-unavailable = Git repository is unavailable
git-err-status-failed = Git status failed: { $err }
git-err-unborn-push = Cannot push an unborn branch
git-err-push-target = Cannot resolve push target: { $err }
git-err-push-failed = Push failed: { $err }
git-err-diff-oversized-line = Git diff deferred for oversized line ({ $count } bytes exceeds { $limit } byte limit)
git-err-diff-read = Git diff source could not be read: { $err }
git-err-diff-worktree = Git worktree diff failed: { $err }
git-err-diff-side-by-side = Side-by-side Git view failed: { $err }
git-err-diff-unavailable = Git worktree diff is unavailable
git-err-stage-tx = Git stage transaction failed: { $err }
git-err-stage-pub = Git stage publication failed: { $err }
git-err-staged-diff = Git staged diff failed: { $err }
git-err-staged-no-hunk = Git staged diff has no hunk
git-err-unstage-tx = Git unstage transaction failed: { $err }
git-err-unstage-pub = Git unstage publication failed: { $err }
git-err-line-len-check = Git diff line-length check failed: { $err }

git-rebase-plan-validated = Interactive rebase plan validated ({ $count } commits)

# WP-P5-HYGIENE
git-no-repo = No repository
git-repo-unavailable = Git repository is unavailable

# WP-P7-3A-GIT-UI
git-hunk-label = Git Hunk
git-toolbar-blame = Toggle Inline Git Blame
git-drawer-stashes-count = Stashes ({ $count })
git-stash-save = Save Stash
git-stash-default-msg = Kode stash
git-stash-pop = Pop Stash
git-stash-saved = Saved working tree changes to stash
git-stash-popped = Applied and dropped top stash entry
git-stash-empty = No stash entries to pop
git-stash-blocked = Stash pop blocked by overlapping local edits: { $paths }
git-stash-conflict = Stash pop hit conflicts; entry preserved: { $paths }
git-stash-failed = Stash operation failed: { $err }
git-file-history-btn = File History
git-file-history-empty = No commit history for active file
git-file-history-loaded = { $count ->
    [one] Loaded 1 commit for active file
   *[other] Loaded { $count } commits for active file
}
git-tree-stage-toggle = Toggle Stage
git-tree-open-file = Open File
git-tree-gitignore = Add to .gitignore
git-tree-discard = Discard Changes
git-cherry-pick-btn = Cherry-Pick
git-revert-commit-btn = Revert Commit
git-compare-branches-btn = Compare
git-cherry-pick-applied = Cherry-picked { $short }
git-cherry-pick-conflict = Cherry-pick conflict in: { $paths }
git-revert-applied = Reverted { $short }
git-revert-conflict = Revert conflict in: { $paths }
git-compare-result = Compared { $base }...{ $target } ({ $lines } diff line(s))
git-compare-same = No differences between { $base } and { $target }
git-history-no-target = Load File History first to select a commit

# Wave 11 Git Log, Commit Panel, and Branch Popup localization
git-log-ref-other = Other
git-log-ref-repositories = Repositories
git-log-uncommitted-count = { $count ->
    [one] ({ $count } file)
   *[other] ({ $count } files)
}
git-log-uncommitted-count-conflicts = { $count ->
    [one] ({ $count } file, { $conflicts }!)
   *[other] ({ $count } files, { $conflicts }!)
}
git-log-commit-count = { $count ->
    [one] { $count } commit
   *[other] { $count } commits
}
git-log-commit-count-more = { $count }+ commits
git-details-branches = Branches
git-details-parent = Parent
git-details-parents-count = Parents ({ $count })
git-details-child = Child
git-details-children-count = Children ({ $count })
git-details-binary = binary
git-details-copy-hash-a11y = Copy commit hash
git-details-hint-click = Click
git-details-hint-diff = Diff
git-details-hint-rclick = R-Click
git-details-hint-menu = Menu
git-details-hint-tab = Tab
git-details-hint-files = Files
git-details-tab-details = Details
git-details-tab-files = Files ({ $count })
git-log-clear-filter = Clear filter
git-log-clear-short = Clear
git-log-loading-short = Loading…
git-log-time-today = Today
git-log-time-yesterday = Yesterday
git-log-time-yest-short = Yest
git-log-time-days-ago = { $count }d ago
git-log-time-months-ago = { $count }mo ago
git-commit-bucket-changes = Changes
git-commit-bucket-unversioned = Unversioned Files
git-commit-dirty-count = { $count ->
    [one] { $count } change
   *[other] { $count } changes
}
git-commit-dirty-repos-count = { $count ->
    [one] { $count } repo
   *[other] { $count } repos
}
git-commit-dirty-multi = { $changes } across { $repos }
git-commit-no-repos = No Git repositories found
git-commit-scanning-repos = Scanning repositories...
git-commit-init-repo-progress = Initializing repository...
git-commit-init-repo-btn = Initialize Repository
git-commit-multi-clean = No changes across repositories
git-commit-repo-clean = Clean
git-branch-checkout-tag = Checkout Tag or Revision…
git-branch-checkout = Checkout
git-branch-already-exists = Branch already exists
git-branch-tracking-hint = tracking { $upstream }
git-branch-actions-for-a11y = Actions for { $branch }
git-branch-rebase-onto = Rebase onto { $branch }
git-branch-fav-add = Add to Favorites
git-branch-fav-remove = Remove from Favorites

# Wave 21 Diff
git-diff-files-count = { $count ->
    [one] { $count } file
   *[other] { $count } files
}
git-diff-differences-count = { $count ->
    [one] { $count } difference
   *[other] { $count } differences
}
git-diff-current-label = Current:
git-diff-options-a11y = Diff options

# Wave 21 Branch Popup
git-branch-action-new-worktree = New Worktree…
git-branch-local-in-repo = Local Branches in { $repo }

# Wave 21 Commit
git-commit-files-count = { $count ->
    [one] { $count } file
   *[other] { $count } files
}
git-commit-submit-label = Commit
git-commit-submit-and-push-label = Commit and Push...
git-commit-options-a11y = Commit Options
git-commit-history-a11y = Commit Message History
git-commit-checks-a11y = Pre-Commit Checks
git-commit-jump-to-source-a11y = Jump to Source
git-commit-last-commit-link = Last commit

# Wave 21 Git Log
git-w21-select-commit-changes = Select commit to view changes
git-w21-commit-details-empty = Commit details
git-w21-author-prefix = Author
git-w21-files-count = { $count ->
    [one] 1 file
   *[other] { $count } files
}
git-w21-group-by-repo = Group by Repository
git-w21-rail-favorites = Favorites
git-w21-rail-delete = Delete Branch
git-w21-rail-settings = Settings
git-w21-rail-compare = Compare
git-w21-rail-search = Search Branches
git-w21-show-diff = Show Diff
git-w21-group-by-dir = Group by Directory
git-w21-expand-collapse-all = Expand / Collapse All
git-w21-sort-toggle = Toggle Sort
git-w21-cherry-pick = Cherry-Pick
git-w21-minimize = Minimize
git-w21-close-tab = Close Tab
git-w21-new-console = New Console
git-w21-paths = Paths

# Wave 22 Commit Caps
git-commit-copy-path = Copy Path
git-commit-copied-path = Copied path: { $path }
git-commit-show-history = Show History
git-commit-stash-file = Stash
git-commit-stash-file-saved = Stashed { $path }
git-commit-stashes-menu = Stashes ({ $count })
git-commit-stashes-empty = No stash entries
git-commit-stash-drop-confirm = Drop { $selector }? This cannot be undone.
git-commit-stash-drop-btn = Drop Stash
git-commit-stash-diff-title = Stash Diff: { $selector }
git-commit-checks-trim-ws = Trim trailing whitespace
git-commit-checks-final-nl = Ensure final newline
git-commit-checks-run-now = Run pre-commit checks now
git-commit-checks-summary = Pre-commit checks: checked { $checked } file(s), formatted { $modified } file(s)
git-commit-checks-none = No staged text files to check
git-commit-history-title = History: { $path }
git-commit-back = Back
git-commit-ctx-show-diff = Show Diff
git-commit-ctx-stage-file = Stage File
git-commit-ctx-unstage-file = Unstage File
git-commit-ctx-rollback = Rollback…
git-commit-last-history-title = Recent Commit Messages
git-commit-last-history-empty = No previous commit messages

# Wave 22 Diff Gutter
git-diff-opt-side-by-side = Side-by-Side Viewer
git-diff-opt-unified = Unified Viewer
git-diff-opt-top-bottom = Top-Bottom Viewer
git-diff-opt-ignore-ws = Ignore Whitespace
git-diff-opt-soft-wrap = Soft Wrap
git-diff-opt-collapse-unchanged = Collapse Unchanged Lines
git-diff-opt-expand-unchanged = Expand Unchanged Lines

# Wave 22 Branch Caps
git-branch-new-from-here = New Branch from Here…
git-branch-compare-current = Compare with Current
git-branch-rename = Rename…
git-branch-push-action = Push
git-w22-ref-placeholder = Tag, branch, or commit OID
git-w22-ref-empty = Enter a tag, branch, or commit OID
git-w22-worktree-branch-placeholder = Branch name (e.g. feat/worktree)
git-w22-worktree-path-placeholder = Target worktree directory
git-w22-worktree-create-branch = Create new branch (-b)
git-w22-worktree-required = Branch name and target path are required
git-w22-worktree-create-btn = Create Worktree
git-w22-worktree-created = Created worktree for '{ $branch }' at { $path }
git-w22-rename-placeholder = New branch name
git-w22-rename-btn = Rename
git-w22-rename-unchanged = Enter a different branch name
git-w22-branch-renamed = Renamed branch '{ $old }' to '{ $new }'
git-w22-branch-push-bg = Pushing '{ $branch }' in background…
git-w22-worktree-tab-hint = Tab switches Branch / Path

# Wave 22 Git Log Caps
git-w22-menu-new-tag = New Tag…
git-w22-menu-reset-soft = Reset Current Branch to Here (Soft)
git-w22-menu-diff-local = Show Diff with Local
git-w22-reset-soft-label = git reset --soft
git-w22-reset-soft-bg = Soft resetting to { $short }…
git-w22-reset-soft-done = Soft reset to { $short }
git-w22-reset-soft-busy = Cannot soft reset while { $op } is in progress
git-w22-tag-prompt-title = New Tag at { $short }
git-w22-tag-prompt-placeholder = Tag name (e.g. v1.0.0)
git-w22-tag-prompt-create = Create Tag
git-w22-tag-prompt-empty = Tag name cannot be empty
git-w22-tag-prompt-invalid = Invalid tag name (no spaces or ..)
git-w22-tag-bg = Creating tag { $name } at { $short }…
git-w22-tag-done = Created tag { $name } at { $short }
git-w22-diff-local-empty = Selected commit has no changed files
git-w22-diff-local-opened = Opened diff with local: { $path }
git-w22-branch-merge = Merge into Current
git-w22-branch-delete = Delete
git-w22-branch-delete-head-err = Cannot delete currently checked out branch '{ $name }'
git-w22-branch-delete-title = Delete { $kind } '{ $name }'?
git-w22-branch-delete-note = This removes the ref '{ $name }' from repository { $repo }.
git-w22-branch-delete-confirm = Delete
git-w22-branch-delete-none = No branch or tag is selected to delete
git-w22-tag-deleted = Deleted tag: { $name }
git-w22-no-favorites = No favorite branches yet
git-w22-sort-newest = Sort: Newest First
git-w22-sort-oldest = Sort: Oldest First
git-w22-new-log-tab = Reopen Console / Clear Filters
git-w22-branch-checkout-bg = Checking out '{ $name }'…
git-w22-branch-checkout-done = Checked out '{ $name }'
git-w22-branch-merge-bg = Merging '{ $name }' into current branch…
git-w22-branch-merge-done = Merged '{ $name }' into current branch
git-w22-tag-label = git tag
git-w22-tag-delete-label = git tag -d
git-w22-kind-tag = tag
git-w22-kind-branch = branch

# Wave 23 Diff Ribbons
git-diff-overview-ruler-a11y = Diff change overview ruler
git-diff-overview-mark-a11y = Jump to change { $index }
git-diff-moved-badge = Moved
git-diff-moved-mark-label = Relocated code block

# Wave 23 Git Safety
git-w23-stale-head = HEAD changed concurrently; refreshed repository status before mutating
git-w23-stale-index = Git index changed concurrently; refreshed repository status before mutating
git-w23-op-merge = Merge in progress
git-w23-op-rebase = Rebase in progress
git-w23-op-cherry-pick = Cherry-pick in progress
git-w23-op-revert = Revert in progress
git-w23-op-bisect = Bisect in progress
git-w23-op-am = Mailbox apply in progress
git-w23-op-continue = Continue
git-w23-op-skip = Skip
git-w23-op-abort = Abort
git-w23-op-conflicts-count = { $count } unmerged file(s)
git-w23-op-started = Running { $op } in background…
git-w23-op-done = Completed { $op }
git-w23-mark-resolved = Mark as Resolved
git-w23-marked-resolved = Marked { $path } as resolved
git-w23-reflog-tab = Reflog
git-w23-reflog-title = Reflog Recovery
git-w23-reflog-count = ({ $count })
git-w23-reflog-refresh = Refresh Reflog
git-w23-reflog-loading = Loading reflog entries…
git-w23-reflog-empty = No reflog entries found for HEAD
git-w23-reflog-checkout = Checkout
git-w23-reflog-new-branch = New Branch
git-w23-reflog-checkout-bg = Checking out { $target }…
git-w23-reflog-checkout-done = Checked out { $target }

# Wave 23 Ref Grammar
git-w23-ref-overflow-a11y = All refs ({ $count }): { $refs }
git-w23-ref-head-a11y = Current HEAD: { $name }
git-w23-ref-local-a11y = Local branch: { $name }
git-w23-ref-remote-a11y = Remote branch: { $name }
git-w23-ref-tag-a11y = Tag: { $name }
git-w23-ref-stash-a11y = Stash: { $name }

# Wave 25 Git Log Parity
git-w25-menu-copy-revision = Copy Revision Number
git-w25-menu-create-patch = Create Patch…
git-w25-menu-cherry-pick = Cherry-Pick
git-w25-menu-checkout-revision = Checkout Revision
git-w25-menu-checkout-revision-short = Checkout Revision '{ $short }'
git-w25-menu-compare-local = Compare with Local
git-w25-menu-reset-branch = Reset Current Branch to Here…
git-w25-menu-revert = Revert Commit
git-w25-menu-undo-commit = Undo Commit…
git-w25-menu-edit-message = Edit Commit Message…
git-w25-menu-new-branch = New Branch from Here…
git-w25-menu-new-tag = New Tag…
git-w25-menu-go-child = Go to Child Commit
git-w25-menu-go-parent = Go to Parent Commit
git-w25-reset-modal-title = Reset Current Branch to Here
git-w25-reset-modal-branch = Branch: { $branch }
git-w25-reset-mode-soft = Soft
git-w25-reset-mode-soft-desc = Files do not change, all differences are staged for commit.
git-w25-reset-mode-mixed = Mixed
git-w25-reset-mode-mixed-desc = Files do not change, differences are not staged.
git-w25-reset-mode-hard = Hard
git-w25-reset-mode-hard-desc = Files revert to selected commit; local changes will be lost.
git-w25-reset-mode-keep = Keep
git-w25-reset-mode-keep-desc = Resets HEAD while keeping uncommitted local changes.
git-w25-reset-btn = Reset
git-w25-reset-hard-warning = Warning: Hard reset discards uncommitted tracked changes (backup ref created).
git-w25-reset-keep-label = git reset --keep
git-w25-reset-keep-bg = Keep resetting to { $short }…
git-w25-reset-keep-done = Keep reset to { $short }
git-w25-reset-busy = Cannot reset while { $op } is in progress
git-w25-patch-created = Created patch: { $path }
git-w25-patch-failed = Failed to create patch: { $err }
git-w25-undo-label = git reset --soft HEAD~1
git-w25-undo-bg = Undoing HEAD commit { $short }…
git-w25-undo-done = Undid commit { $short } (changes remain staged)
git-w25-undo-not-head = Undo Commit is only available for HEAD
git-w25-undo-root = Cannot undo the initial root commit
git-w25-undo-conflicts = Resolve unmerged conflicts before undoing HEAD
git-w25-undo-busy = Cannot undo commit while { $op } is in progress
git-w25-reword-title = Edit Commit Message ({ $short })
git-w25-reword-placeholder = Enter new commit message
git-w25-reword-save = Save Message
git-w25-reword-empty = Commit message cannot be empty
git-w25-reword-not-head = Edit Commit Message is only available for HEAD
git-w25-reword-label = git commit --amend
git-w25-reword-bg = Updating commit message for { $short }…
git-w25-reword-done = Updated commit message for { $short }
git-w25-nav-no-child = No child commit in loaded graph
git-w25-nav-no-parent = No parent commit in loaded graph
git-log-in-branches = { $count ->
    [one] In { $count } branch: { $branches }
   *[other] In { $count } branches: { $branches }
}
git-w25-files-changed-header = { $count ->
    [one] { $count } file changed
   *[other] { $count } files changed
}

# Wave 26 Git Polish
git-w26-branch-err-empty = Branch name cannot be empty
git-w26-branch-err-leading-dash = Branch name cannot start with '-'
git-w26-branch-err-reserved-head = HEAD is not a valid branch name
git-w26-branch-err-leading-slash = Branch name cannot start with '/'
git-w26-branch-err-trailing-slash = Branch name cannot end with '/'
git-w26-branch-err-consecutive-slash = Branch name cannot contain '//'
git-w26-branch-err-dot-component = A path component cannot start with '.'
git-w26-branch-err-lock-component = A path component cannot end with '.lock'
git-w26-branch-err-trailing-dot = Branch name cannot end with '.'
git-w26-branch-err-control-or-space = Branch name cannot contain spaces or control characters
git-w26-branch-err-reserved-char = Branch name contains a character reserved by Git
git-w26-branch-err-double-dot = Branch name cannot contain '..'
git-w26-branch-err-at-brace = Branch name cannot contain '@\{'
git-w26-reflog-filter-placeholder = Filter reflog (HEAD@\{N\}, SHA, message)
git-w26-reflog-filter-a11y = Filter reflog entries
git-w26-reflog-clear-filter = Clear
git-w26-reflog-copy-oid = Copy OID
git-w26-reflog-copy-oid-a11y = Copy full OID for { $short }
git-w26-reflog-reveal = Reveal
git-w26-reflog-reveal-a11y = Reveal { $short } in Git Log
git-w26-reflog-show-more = Show More
git-w26-reflog-page-count = Showing { $count } of { $total }
git-w26-reflog-page-count-more = Showing { $count } of { $total }+
git-w26-reflog-no-matches = No reflog entries match current filter
git-w26-reflog-repo-a11y = Active reflog repository: { $repo }
git-w26-reflog-count-filtered = ({ $count }/{ $total })
git-w26-reflog-count-more = ({ $count }+)
git-w26-diffstat-a11y = Diffstat: +{ $added } -{ $removed } lines

# Wave 33 Git Log Filters
git-date-24h = Last 24 hours
git-filter-all-branches = All Branches
git-filter-head-current = HEAD (Current)
git-filter-all-users = All Users
git-filter-all-paths = All Paths
git-filter-clear-action = Clear
git-filter-search-users = Quick filter users…
git-filter-path-hint = Filter by path or folder…
git-filter-popover-a11y = Git Log { $label } filter
git-filter-section-repos = Repositories & Folders
git-filter-section-files = Recent Paths
git-filter-section-local = Local Branches
git-filter-section-remote = Remote Branches
git-filter-apply-query = Apply: { $query }

# Wave 36 Stash Dialog & Conflict Detail
git-op-conflict-detail = { $label } has { $count } conflict file(s) ({ $paths }); resolve then continue or abort
git-stash-modal-title = Stash Changes
git-stash-modal-unstash-title = Unstash Changes
git-stash-modal-msg-placeholder = Optional stash message…
git-stash-modal-include-untracked = Include untracked files
git-stash-modal-stash-btn = Stash
git-stash-modal-apply-btn = Apply
git-stash-modal-pop-btn = Pop
git-stash-modal-drop-btn = Drop
git-stash-modal-close-btn = Close
git-stash-modal-view-unstash = View Stashes…
git-stash-modal-new-stash = New Stash…
git-stash-modal-empty = No stash entries saved in this repository.
git-stash-modal-files = { $count ->
    [one] 1 file
   *[other] { $count } files
}
git-stash-modal-none-selected = Select a stash entry first.
git-stash-no-changes = No local changes to stash.
git-stash-saved-msg = Stashed changes: { $message }
git-stash-applied-sel = Applied { $selector } (kept in stash list)
git-stash-popped-sel = Applied and dropped { $selector }
git-stash-dropped-sel = Dropped { $selector }
git-stash-bg-push = Stashing changes…
git-stash-bg-apply = Applying { $selector }…
git-stash-bg-pop = Popping { $selector }…
git-stash-bg-drop = Dropping { $selector }…
git-stash-op-busy = Wait for the current Git operation to finish.
git-stash-apply-failed = Failed to apply { $selector }: { $err }
git-stash-pop-failed = Failed to pop { $selector }: { $err }
git-stash-drop-failed = Failed to drop { $selector }: { $err }
git-stash-modal-preview-header = Preview · { $selector }
git-stash-modal-preview-loading = Loading diff preview for { $selector }…
git-stash-modal-preview-empty = No file changes reported in this stash.
git-stash-modal-preview-more = +{ $count } more files
git-stash-modal-preview-binary = binary
git-stash-modal-drop-confirm-title = Confirm Drop { $selector }?
git-stash-modal-drop-confirm-desc = Permanently removes this stash entry from the repository.
git-stash-modal-drop-confirm-btn = Drop Stash

# Wave 37 File History
git-show-file-history = Show File History
git-file-history-no-repo = File is not inside a Git repository
git-file-history-opened = Showing Git history for { $path }
git-file-history-no-active-file = Open a file first to show its Git history

# Wave 38 Gutter Git Blame Annotations
git-gutter-menu-annotate = Annotate with Git Blame
git-gutter-menu-close-annotations = Close Annotations
git-gutter-menu-show-commit = Show Commit in Git Log
git-gutter-menu-copy-commit-hash = Copy Commit Hash
git-gutter-menu-toggle-line-numbers = Toggle Line Numbers
git-gutter-menu-copy-line-ref = Copy Line Reference
git-blame-uncommitted = Uncommitted
git-blame-uncommitted-summary = Not Committed Yet
git-blame-revealed-commit = Revealed commit { $short } in Git Log
git-blame-copied-hash = Copied commit hash { $short }
git-blame-copied-line-ref = Copied line reference: { $reference }
git-blame-not-in-repo = File is not inside a Git repository
git-blame-commit-unavailable = Selected line has no committed Git revision yet
git-blame-hunk-a11y = Blame { $short } by { $author }: { $summary }
git-blame-popover-a11y = Commit Blame Details
git-blame-action-copy-revision = Copy Revision Number
git-blame-action-show-diff = Show Diff
git-blame-copied-revision = Copied revision { $short }
git-blame-diff-unavailable = Diff is unavailable for this revision
git-blame-popover-uncommitted-author = Working Tree
git-blame-uncommitted-a11y = Blame uncommitted changes on line { $line }

# Wave 40 Diff Hunks & Compare with Branch
git-diff-unstage-hunk = Unstage Hunk
git-diff-hunk-indicator = Hunk { $current } / { $total }
git-diff-hunk-staged = Staged hunk in { $path }
git-diff-hunk-unstaged = Unstaged hunk in { $path }
git-diff-hunk-reverted = Reverted hunk in { $path }
git-compare-with-branch = Compare with Branch…
git-compare-branch-title = Compare with Branch
git-compare-branch-placeholder = Filter branches…
git-compare-branch-empty = No matching branches
git-compare-branch-no-repo = File is not inside a Git repository
git-compare-branch-no-active-file = Open a file first to compare with a branch
git-compare-branch-opened = Comparing { $path } with { $branch }
git-compare-branch-local = Local
git-compare-branch-remote = Remote
