// @author kongweiguang

//! Pure `git check-ref-format --branch` equivalent for live new-branch validation.

/// Reason a candidate branch name violates Git ref-format rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchNameIssue {
    /// Empty or whitespace-only name.
    Empty,
    /// A branch name may not start with `-` (option injection guard).
    LeadingDash,
    /// Git reserves `HEAD` in `--branch` mode.
    ReservedHead,
    /// Leading `/` is forbidden.
    LeadingSlash,
    /// Trailing `/` is forbidden.
    TrailingSlash,
    /// Consecutive slashes create an empty path component.
    ConsecutiveSlash,
    /// A path component may not start with a dot.
    DotComponent,
    /// A path component may not end with `.lock`.
    LockComponent,
    /// A ref name may not end with a dot.
    TrailingDot,
    /// ASCII controls and spaces are rejected by Git.
    ControlOrSpace,
    /// Characters reserved by Git ref syntax.
    ReservedChar,
    /// Two dots are forbidden anywhere in a ref name.
    DoubleDot,
    /// Sequence `@{` is forbidden.
    AtBrace,
}

impl BranchNameIssue {
    /// Returns a concise English cause suitable for inline error display.
    #[must_use]
    pub const fn detail(self) -> &'static str {
        match self {
            Self::Empty => "branch name cannot be empty",
            Self::LeadingDash => "branch name cannot start with '-'",
            Self::ReservedHead => "HEAD is not a valid branch name",
            Self::LeadingSlash => "branch name cannot start with '/'",
            Self::TrailingSlash => "branch name cannot end with '/'",
            Self::ConsecutiveSlash => "branch name cannot contain '//'",
            Self::DotComponent => "a path component cannot start with '.'",
            Self::LockComponent => "a path component cannot end with '.lock'",
            Self::TrailingDot => "branch name cannot end with '.'",
            Self::ControlOrSpace => "branch name cannot contain spaces or control characters",
            Self::ReservedChar => "branch name contains a character reserved by Git",
            Self::DoubleDot => "branch name cannot contain '..'",
            Self::AtBrace => "branch name cannot contain '@{'",
        }
    }
}

impl std::fmt::Display for BranchNameIssue {
    /// Formats the issue detail for error messages.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.detail())
    }
}

/// Validates one branch name without spawning `git check-ref-format`.
///
/// Mirrors the Git rules used by `git check-ref-format --branch`: no leading dash, no
/// `HEAD`, no control/space/reserved characters, no `..` or `@{`, no empty/dot/lock
/// path components, and no leading/trailing slash or trailing dot.
pub fn validate_branch_name(name: &str) -> Result<(), BranchNameIssue> {
    if name.is_empty() {
        return Err(BranchNameIssue::Empty);
    }
    if name.starts_with('-') {
        return Err(BranchNameIssue::LeadingDash);
    }
    if name == "HEAD" {
        return Err(BranchNameIssue::ReservedHead);
    }
    if name.starts_with('/') {
        return Err(BranchNameIssue::LeadingSlash);
    }
    if name.ends_with('/') {
        return Err(BranchNameIssue::TrailingSlash);
    }
    if name.contains("//") {
        return Err(BranchNameIssue::ConsecutiveSlash);
    }
    if name.ends_with('.') {
        return Err(BranchNameIssue::TrailingDot);
    }
    if name.contains("..") {
        return Err(BranchNameIssue::DoubleDot);
    }
    if name.contains("@{") {
        return Err(BranchNameIssue::AtBrace);
    }
    for ch in name.chars() {
        if ch == ' ' || ch.is_control() || ch == '\u{7f}' {
            return Err(BranchNameIssue::ControlOrSpace);
        }
        if matches!(ch, '~' | '^' | ':' | '?' | '*' | '[' | '\\') {
            return Err(BranchNameIssue::ReservedChar);
        }
    }
    for component in name.split('/') {
        if component.is_empty() {
            return Err(BranchNameIssue::ConsecutiveSlash);
        }
        if component.starts_with('.') {
            return Err(BranchNameIssue::DotComponent);
        }
        if component.ends_with(".lock") {
            return Err(BranchNameIssue::LockComponent);
        }
    }
    Ok(())
}
