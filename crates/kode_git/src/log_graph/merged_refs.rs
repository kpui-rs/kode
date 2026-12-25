// @author kongweiguang

//! Combines co-located Git decorations into compact badges (`origin & main`, `HEAD · main`, `+N`).

/// Visual category driving badge color and precedence sorting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefBadgeKind {
    /// Current `HEAD` combined with its attached branch (e.g. `HEAD · main`).
    HeadBranch,
    /// Local branch paired with a matching remote tracking branch (e.g. `origin & main`).
    LocalRemotePair,
    /// Standalone local branch ref.
    Local,
    /// Standalone remote tracking ref.
    Remote,
    /// Tag ref (`tag: v1.0.0`).
    Tag,
    /// Overflow pill counting remaining hidden badges (`+N`).
    Overflow,
}

/// One rendered badge pill attached to a commit row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergedRefBadge {
    /// Compact display label rendered inside the pill.
    pub label: String,
    /// Semantic badge category.
    pub kind: RefBadgeKind,
    /// `true` when this badge represents the checked-out `HEAD` commit.
    pub is_head: bool,
    /// Original raw ref names collapsed into this badge.
    pub raw_refs: Vec<String>,
}

/// Result of folding all raw decorations on one commit row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergedRefSummary {
    /// Up to 2 primary badges shown directly on the commit row (plus optional `+N` overflow).
    pub visible: Vec<MergedRefBadge>,
    /// Number of merged badges hidden behind the `+N` pill.
    pub overflow_count: usize,
    /// Raw ref labels shown inside the scrollable `+N` popover (`260..440px`).
    pub overflow_refs: Vec<String>,
}

/// Maximum non-overflow badges displayed inline beside a commit subject.
pub const MAX_INLINE_REF_BADGES: usize = 2;

struct ClassifiedRefs {
    head_target: Option<String>,
    detached_head: bool,
    locals: Vec<String>,
    remotes: Vec<(String, String, String)>,
    tags: Vec<String>,
}

fn classify_raw_refs(raw_refs: &[String], head_branch: Option<&str>) -> ClassifiedRefs {
    let mut out = ClassifiedRefs {
        head_target: None,
        detached_head: false,
        locals: Vec::new(),
        remotes: Vec::new(),
        tags: Vec::new(),
    };
    for raw in raw_refs {
        let trimmed = raw.trim();
        if trimmed.is_empty()
            || trimmed.contains("refs/kode-backup/")
            || trimmed.contains("refs/kode-backups/")
        {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("HEAD -> ") {
            let name = rest.trim();
            out.head_target = Some(name.to_owned());
            out.locals.push(name.to_owned());
        } else if trimmed == "HEAD" {
            out.detached_head = true;
        } else if let Some(tag) = trimmed.strip_prefix("tag: ") {
            out.tags.push(tag.trim().to_owned());
        } else if let Some((remote, branch)) = split_remote_ref(trimmed) {
            out.remotes
                .push((trimmed.to_owned(), remote.to_owned(), branch.to_owned()));
        } else {
            out.locals.push(trimmed.to_owned());
        }
    }
    if out.head_target.is_none()
        && let Some(active) = head_branch.filter(|b| !b.is_empty())
        && out.locals.iter().any(|l| l == active)
    {
        out.head_target = Some(active.to_owned());
    }
    out
}

/// Combines local/remote/HEAD/tag decorations into compact badges with `+N` overflow.
///
/// Internal backup refs (`refs/kode-backup/*`, `refs/kode-backups/*`) are filtered out.
#[must_use]
pub fn merge_commit_refs(raw_refs: &[String], head_branch: Option<&str>) -> MergedRefSummary {
    let classified = classify_raw_refs(raw_refs, head_branch);
    let mut consumed = vec![false; classified.remotes.len()];
    let mut badges: Vec<MergedRefBadge> = Vec::new();
    push_head_badge(&classified, &mut consumed, &mut badges);
    push_branch_badges(&classified, &mut consumed, &mut badges);
    for (idx, (full_remote, _, _)) in classified.remotes.into_iter().enumerate() {
        if !consumed[idx] && !full_remote.ends_with("/HEAD") {
            badges.push(MergedRefBadge {
                label: full_remote.clone(),
                kind: RefBadgeKind::Remote,
                is_head: false,
                raw_refs: vec![full_remote],
            });
        }
    }
    for tag in classified.tags {
        badges.push(MergedRefBadge {
            label: format!("tag:{tag}"),
            kind: RefBadgeKind::Tag,
            is_head: false,
            raw_refs: vec![format!("tag: {tag}")],
        });
    }
    finalize_overflow(badges)
}

fn push_head_badge(
    c: &ClassifiedRefs,
    consumed: &mut [bool],
    badges: &mut Vec<MergedRefBadge>,
) {
    if let Some(head_name) = c.head_target.as_deref() {
        let mut raw_list = vec![format!("HEAD -> {head_name}")];
        if let Some(idx) = c.remotes.iter().position(|(_, _, b)| b == head_name) {
            consumed[idx] = true;
            raw_list.push(c.remotes[idx].0.clone());
        }
        badges.push(MergedRefBadge {
            label: format!("HEAD · {head_name}"),
            kind: RefBadgeKind::HeadBranch,
            is_head: true,
            raw_refs: raw_list,
        });
    } else if c.detached_head {
        badges.push(MergedRefBadge {
            label: "HEAD".to_owned(),
            kind: RefBadgeKind::HeadBranch,
            is_head: true,
            raw_refs: vec!["HEAD".to_owned()],
        });
    }
}

fn push_branch_badges(
    c: &ClassifiedRefs,
    consumed: &mut [bool],
    badges: &mut Vec<MergedRefBadge>,
) {
    for local in &c.locals {
        if c.head_target.as_deref() == Some(local.as_str()) {
            continue;
        }
        let pair = c
            .remotes
            .iter()
            .enumerate()
            .find_map(|(i, (_, _, b))| (!consumed[i] && b == local).then_some(i));
        if let Some(idx) = pair {
            consumed[idx] = true;
            let (full_remote, remote_name, _) = &c.remotes[idx];
            badges.push(MergedRefBadge {
                label: format!("{remote_name} & {local}"),
                kind: RefBadgeKind::LocalRemotePair,
                is_head: false,
                raw_refs: vec![local.clone(), full_remote.clone()],
            });
        } else {
            badges.push(MergedRefBadge {
                label: local.clone(),
                kind: RefBadgeKind::Local,
                is_head: false,
                raw_refs: vec![local.clone()],
            });
        }
    }
}

fn finalize_overflow(mut badges: Vec<MergedRefBadge>) -> MergedRefSummary {
    let overflow_count = badges.len().saturating_sub(MAX_INLINE_REF_BADGES);
    let mut visible: Vec<MergedRefBadge> = badges
        .drain(..badges.len().min(MAX_INLINE_REF_BADGES))
        .collect();
    let mut overflow_refs = Vec::new();
    for hidden in badges {
        overflow_refs.extend(hidden.raw_refs);
    }
    if overflow_count > 0 {
        visible.push(MergedRefBadge {
            label: format!("+{overflow_count}"),
            kind: RefBadgeKind::Overflow,
            is_head: false,
            raw_refs: overflow_refs.clone(),
        });
    }
    MergedRefSummary {
        visible,
        overflow_count,
        overflow_refs,
    }
}

fn split_remote_ref(raw: &str) -> Option<(&str, &str)> {
    let (prefix, rest) = raw.split_once('/')?;
    if matches!(prefix, "origin" | "upstream" | "fork") && !rest.is_empty() {
        return Some((prefix, rest));
    }
    None
}
