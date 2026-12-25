// @author kongweiguang
#![deny(unsafe_code)]

//! Built-in action descriptors for `Search` (~28), `LSP/Refactor` (~42), and `Git` (~48).

use super::{ActionCategory, ActionSpec};

const fn spec(
    id: &'static str,
    category: ActionCategory,
    title: &'static str,
    keywords: &'static [&'static str],
    default_when: Option<&'static str>,
    icon: &'static str,
) -> ActionSpec {
    ActionSpec {
        id,
        category,
        title,
        keywords,
        default_when,
        icon,
    }
}

/// Appends Search, LSP/Refactor, and Git domain actions.
pub(super) fn push_search_lsp_git(out: &mut Vec<ActionSpec>) {
    out.extend_from_slice(SEARCH_ACTIONS);
    out.extend_from_slice(LSP_ACTIONS);
    out.extend_from_slice(GIT_ACTIONS);
}

const S: ActionCategory = ActionCategory::Search;
const L: ActionCategory = ActionCategory::Lsp;
const G: ActionCategory = ActionCategory::Git;

const SEARCH_ACTIONS: &[ActionSpec] = &[
    spec("find.open", S, "Find in File", &["search"], Some("editorTextFocus"), "search"),
    spec("find.replace", S, "Replace in File", &["substitute"], Some("editorTextFocus"), "search"),
    spec("find.next", S, "Find Next Match", &["f3"], Some("editorTextFocus || findWidgetVisible"), "arrow_down"),
    spec("find.prev", S, "Find Previous Match", &["shift-f3"], Some("editorTextFocus || findWidgetVisible"), "arrow_up"),
    spec("find.replaceOne", S, "Replace Current Match", &["substitute"], Some("findWidgetVisible"), "edit"),
    spec("find.replaceAll", S, "Replace All in File", &["substitute"], Some("findWidgetVisible"), "edit"),
    spec("find.toggleCase", S, "Toggle Match Case", &["Aa"], Some("findWidgetVisible || searchViewVisible"), "search"),
    spec("find.toggleWholeWord", S, "Toggle Whole Word", &["ab"], Some("findWidgetVisible || searchViewVisible"), "search"),
    spec("find.toggleRegex", S, "Toggle Regular Expression", &["regex"], Some("findWidgetVisible || searchViewVisible"), "search"),
    spec("find.toggleSelectionScope", S, "Toggle Search in Selection", &["scope"], Some("findWidgetVisible"), "search"),
    spec("find.togglePreserveCase", S, "Toggle Preserve Case", &["case"], Some("findWidgetVisible"), "search"),
    spec("find.toggleFilterLines", S, "Toggle Filter Matching Lines", &["grep"], Some("findWidgetVisible"), "sliders"),
    spec("find.selectAllMatches", S, "Select All Matches", &["multicursor"], Some("findWidgetVisible"), "edit"),
    spec("find.close", S, "Close Find Bar", &["escape"], Some("findWidgetVisible"), "close"),
    spec("search.findInFiles", S, "Find in Files", &["global", "grep"], Some("workspaceOpen"), "search"),
    spec("search.replaceInFiles", S, "Replace in Files", &["global", "substitute"], Some("workspaceOpen"), "search"),
    spec("search.focusSidebar", S, "Focus Search Tool Window", &["panel"], None, "search"),
    spec("search.openEditorTab", S, "Open Results in Editor Tab", &["snapshot"], Some("searchViewVisible"), "file"),
    spec("search.toggleViewMode", S, "Toggle Flat / Tree Results", &["group"], Some("searchViewVisible"), "list"),
    spec("search.toggleFilters", S, "Toggle Include / Exclude Filters", &["glob"], Some("searchViewVisible"), "sliders"),
    spec("search.toggleReplaceRow", S, "Toggle Replace Row", &["substitute"], Some("searchViewVisible"), "edit"),
    spec("search.collapseAll", S, "Collapse All Search Results", &["tree"], Some("searchViewVisible"), "collapse_all"),
    spec("search.expandAll", S, "Expand All Search Results", &["tree"], Some("searchViewVisible"), "expand_all"),
    spec("search.replaceAllGlobal", S, "Replace All Matches Globally", &["cas"], Some("searchViewVisible"), "edit"),
    spec("search.replaceCurrentHit", S, "Replace Selected Hit", &["single"], Some("searchViewVisible"), "edit"),
    spec("search.dismissHit", S, "Dismiss Selected Match", &["exclude"], Some("searchViewVisible"), "close"),
    spec("search.dismissFile", S, "Dismiss File Group", &["exclude"], Some("searchViewVisible"), "close"),
    spec("search.cancelScan", S, "Cancel Running Search", &["stop"], Some("searchViewVisible"), "close"),
];

const LSP_ACTIONS: &[ActionSpec] = &[
    spec("lsp.triggerCompletion", L, "Basic Completion", &["autocomplete"], Some("editorTextFocus"), "code"),
    spec("lsp.acceptCompletion", L, "Accept Completion Item", &["confirm"], Some("suggestWidgetVisible"), "code"),
    spec("lsp.dismissCompletion", L, "Dismiss Completion Popup", &["escape"], Some("suggestWidgetVisible"), "close"),
    spec("lsp.signatureHelp", L, "Parameter Info", &["args", "params"], Some("editorTextFocus"), "info"),
    spec("lsp.hover", L, "Quick Documentation", &["doc", "tooltip"], Some("editorTextFocus"), "info"),
    spec("lsp.gotoDefinition", L, "Go to Definition", &["jump", "decl"], Some("editorTextFocus"), "code"),
    spec("lsp.gotoDeclaration", L, "Go to Declaration", &["jump"], Some("editorTextFocus"), "code"),
    spec("lsp.gotoTypeDefinition", L, "Go to Type Definition", &["type"], Some("editorTextFocus"), "code"),
    spec("lsp.gotoImplementation", L, "Go to Implementation", &["trait", "impl"], Some("editorTextFocus"), "code"),
    spec("lsp.findReferences", L, "Find Usages", &["references", "refs"], Some("editorTextFocus"), "search"),
    spec("lsp.peekDefinition", L, "Peek Definition", &["inline"], Some("editorTextFocus"), "code"),
    spec("lsp.peekReferences", L, "Peek References", &["inline"], Some("editorTextFocus"), "search"),
    spec("lsp.closePeek", L, "Close Peek View", &["escape"], Some("inPeekView"), "close"),
    spec("lsp.codeAction", L, "Show Intention Actions / Quick Fix", &["fix"], Some("editorTextFocus"), "info"),
    spec("lsp.quickFix", L, "Apply Quick Fix", &["repair"], Some("hasCodeAction"), "info"),
    spec("lsp.organizeImports", L, "Optimize Imports", &["sort", "clean"], Some("lspReady"), "code"),
    spec("lsp.rename", L, "Rename Symbol", &["refactor"], Some("editorTextFocus"), "edit"),
    spec("lsp.nextDiagnostic", L, "Next Highlighted Error", &["problem"], Some("editorTextFocus"), "warning"),
    spec("lsp.prevDiagnostic", L, "Previous Highlighted Error", &["problem"], Some("editorTextFocus"), "warning"),
    spec("lsp.nextErrorOnly", L, "Next Error", &["severity"], Some("editorTextFocus"), "error"),
    spec("lsp.prevErrorOnly", L, "Previous Error", &["severity"], Some("editorTextFocus"), "error"),
    spec("lsp.toggleInlayHints", L, "Toggle Inlay Hints", &["types"], Some("editorTextFocus"), "sliders"),
    spec("lsp.toggleSemanticTokens", L, "Toggle Semantic Highlighting", &["colors"], Some("editorTextFocus"), "palette"),
    spec("lsp.restartServer", L, "Restart Language Server", &["reload"], Some("workspaceOpen"), "refresh"),
    spec("lsp.stopServer", L, "Stop Language Server", &["shutdown"], Some("lspReady"), "close"),
    spec("lsp.showServerStatus", L, "Show Language Server Status", &["health"], None, "info"),
    spec("lsp.trustWorkspace", L, "Grant Workspace Trust for LSP", &["security"], Some("workspaceOpen"), "sliders"),
    spec("lsp.workspaceSymbol", L, "Go to Workspace Symbol", &["search"], Some("workspaceOpen"), "outline"),
    spec("lsp.documentSymbol", L, "Go to Document Symbol", &["outline"], Some("editorTextFocus"), "outline"),
    spec("lsp.callHierarchy", L, "Show Call Hierarchy", &["callers"], Some("lspReady"), "outline"),
    spec("lsp.typeHierarchy", L, "Show Type Hierarchy", &["subtypes"], Some("lspReady"), "outline"),
    spec("lsp.expandMacro", L, "Expand Macro", &["rust"], Some("lspReady"), "code"),
    spec("lsp.copyDiagnostic", L, "Copy Diagnostic Message", &["clipboard"], None, "warning"),
    spec("lsp.filterProblemsCurrent", L, "Problems: Current File", &["filter"], None, "warning"),
    spec("lsp.filterProblemsAll", L, "Problems: Entire Workspace", &["filter"], None, "warning"),
    spec("refactor.extractVariable", L, "Extract Variable", &["let"], Some("editorHasSelection"), "code"),
    spec("refactor.extractFunction", L, "Extract Function", &["method"], Some("editorHasSelection"), "code"),
    spec("refactor.inlineVariable", L, "Inline Variable", &["simplify"], Some("editorTextFocus"), "code"),
    spec("refactor.changeSignature", L, "Change Function Signature", &["params"], Some("lspReady"), "code"),
    spec("refactor.moveItem", L, "Move Declaration", &["relocate"], Some("lspReady"), "code"),
    spec("refactor.safeDelete", L, "Safe Delete Symbol", &["remove"], Some("lspReady"), "trash"),
    spec("refactor.formatOnSaveToggle", L, "Toggle Format on Save", &["fmt"], None, "settings"),
];

const GIT_ACTIONS: &[ActionSpec] = &[
    spec("git.openCommit", G, "Open Commit Panel", &["stage", "alt-0"], None, "git_commit"),
    spec("git.openLog", G, "Open Git Log", &["history", "alt-9"], None, "git_branch"),
    spec("git.commit", G, "Commit Selected", &["save"], Some("commitPanelFocus"), "git_commit"),
    spec("git.commitAndPush", G, "Commit and Push", &["publish"], Some("isGitRepo"), "git_push"),
    spec("git.toggleAmend", G, "Toggle Amend Commit", &["modify"], Some("commitPanelFocus"), "git_commit"),
    spec("git.push", G, "Push", &["upload"], Some("isGitRepo"), "git_push"),
    spec("git.forcePushLease", G, "Force Push with Lease", &["overwrite"], Some("isGitRepo"), "git_push"),
    spec("git.pull", G, "Update Project / Pull", &["sync"], Some("isGitRepo"), "git_pull"),
    spec("git.pullRebase", G, "Pull with Rebase", &["rebase"], Some("isGitRepo"), "git_pull"),
    spec("git.fetch", G, "Fetch All Remotes", &["sync"], Some("isGitRepo"), "refresh"),
    spec("git.showDiff", G, "Show Diff", &["compare"], Some("gitLogFocus || commitPanelFocus"), "diff"),
    spec("git.rollback", G, "Rollback Changes", &["discard", "revert"], Some("isGitRepo"), "refresh"),
    spec("git.stageFile", G, "Stage File", &["add"], Some("commitPanelFocus"), "plus"),
    spec("git.unstageFile", G, "Unstage File", &["reset"], Some("commitPanelFocus"), "minus"),
    spec("git.stageAll", G, "Stage All Changes", &["add"], Some("isGitRepo"), "plus"),
    spec("git.unstageAll", G, "Unstage All Changes", &["reset"], Some("isGitRepo"), "minus"),
    spec("git.stageHunk", G, "Stage Hunk", &["partial"], Some("inDiffView"), "plus"),
    spec("git.revertHunk", G, "Revert Hunk", &["undo"], Some("inDiffView"), "refresh"),
    spec("git.nextHunk", G, "Next Diff Hunk", &["f7"], Some("inDiffView || editorTextFocus"), "arrow_down"),
    spec("git.prevHunk", G, "Previous Diff Hunk", &["shift-f7"], Some("inDiffView || editorTextFocus"), "arrow_up"),
    spec("git.prevChangedFile", G, "Previous Changed File", &["diff"], Some("inDiffView"), "arrow_left"),
    spec("git.nextChangedFile", G, "Next Changed File", &["diff"], Some("inDiffView"), "arrow_right"),
    spec("git.toggleDiffLayout", G, "Toggle Side-by-Side / Inline Diff", &["view"], Some("inDiffView"), "diff"),
    spec("git.toggleIgnoreWhitespace", G, "Toggle Ignore Whitespace", &["diff"], Some("inDiffView"), "sliders"),
    spec("git.toggleCombinedDiff", G, "Open Combined Uncommitted Diff", &["all"], Some("isGitRepo"), "diff"),
    spec("git.openBranchesPopup", G, "Open Branches Popup", &["checkout", "switch"], Some("isGitRepo"), "git_branch"),
    spec("git.newBranch", G, "New Branch", &["create"], Some("isGitRepo"), "plus"),
    spec("git.deleteBranch", G, "Delete Branch", &["remove"], Some("isGitRepo"), "trash"),
    spec("git.mergeBranch", G, "Merge Branch into Current", &["combine"], Some("isGitRepo"), "git_branch"),
    spec("git.rebaseBranch", G, "Rebase Current onto Branch", &["replay"], Some("isGitRepo"), "git_branch"),
    spec("git.interactiveRebase", G, "Interactive Rebase", &["squash", "fixup"], Some("gitLogFocus"), "git_branch"),
    spec("git.abortRepoOp", G, "Abort Active Merge / Rebase", &["cancel"], Some("isGitRepo"), "close"),
    spec("git.continueRepoOp", G, "Continue Active Merge / Rebase", &["resume"], Some("isGitRepo"), "refresh"),
    spec("git.openStashManager", G, "Show Stashes", &["wip"], Some("isGitRepo"), "folder"),
    spec("git.stashSave", G, "Save Stash", &["wip"], Some("isGitRepo"), "folder"),
    spec("git.stashPop", G, "Pop Latest Stash", &["restore"], Some("isGitRepo"), "folder"),
    spec("git.manageRemotes", G, "Manage Remotes", &["origin", "url"], Some("isGitRepo"), "sliders"),
    spec("git.createTag", G, "Create Tag", &["release"], Some("isGitRepo"), "tag"),
    spec("git.manageWorktrees", G, "Manage Worktrees", &["linked"], Some("isGitRepo"), "folder"),
    spec("git.newWorktree", G, "Create Linked Worktree", &["branch"], Some("isGitRepo"), "plus"),
    spec("git.toggleBlame", G, "Toggle Gutter Blame Annotations", &["annotate"], Some("editorTextFocus && isGitRepo"), "info"),
    spec("git.fileHistory", G, "Show File History", &["follow"], Some("editorTextFocus && isGitRepo"), "git_branch"),
    spec("git.selectionHistory", G, "Show History for Selection", &["blame"], Some("editorHasSelection && isGitRepo"), "git_branch"),
    spec("git.undoLastCommit", G, "Undo Last Commit", &["soft-reset"], Some("isGitRepo"), "refresh"),
    spec("git.openMerge3Pane", G, "Open 3-Pane Merge Editor", &["conflict"], Some("inMergeEditor"), "diff"),
    spec("git.acceptCurrentMerge", G, "Merge: Accept Current", &["ours"], Some("inMergeEditor"), "diff"),
    spec("git.acceptIncomingMerge", G, "Merge: Accept Incoming", &["theirs"], Some("inMergeEditor"), "diff"),
    spec("git.toggleCommitMode", G, "Toggle Changelist / Staging Mode", &["mode"], Some("commitPanelFocus"), "sliders"),
];
