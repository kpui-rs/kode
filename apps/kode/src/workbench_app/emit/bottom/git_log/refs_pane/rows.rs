// @author kongweiguang

//! Branch/Tag filter tree model builders for grouped (`ref-2`) and per-repo (`ref-3`) modes.

use std::collections::BTreeMap;

use kode_git::{GitRefEntry, GitRefKind};

use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::controller::git_multi_repo::GitRepoUiEntry;
use crate::workbench_app::i18n::tr;

/// One flattened row emitted inside the `230px` Branch / Tag filter tree.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum RefRow<'a> {
    HeadCurrent,
    Header {
        title: String,
        id: u64,
        count: usize,
        kind: GitRefKind,
        collapsed: bool,
    },
    RemoteOriginFolder {
        label: String,
        collapsed: bool,
    },
    GroupedEntry {
        id: u64,
        name: String,
        repos_suffix: String,
        kind: GitRefKind,
        is_current: bool,
        is_remote_origin: bool,
        depth: usize,
        first_ref_index: Option<usize>,
    },
    RepoHeader {
        repo_index: usize,
        name: String,
        expanded: bool,
        section: GitRefKind,
        is_selected: bool,
    },
    Entry {
        index: usize,
        entry: &'a GitRefEntry,
        label: String,
        depth: usize,
    },
    RepoBranchEntry {
        repo_index: usize,
        branch_name: String,
        is_current: bool,
        depth: usize,
        id: u64,
    },
}

/// Arguments controlling how `collect_ref_rows` flattens the branch/tag filter tree.
pub(super) struct CollectRefRowsArgs<'a> {
    pub(super) refs: &'a [GitRefEntry],
    pub(super) repos: &'a [GitRepoUiEntry],
    pub(super) query: &'a str,
    pub(super) collapsed_mask: u8,
    pub(super) group_by_repo: bool,
    pub(super) origin_collapsed: bool,
    pub(super) expanded_repos: &'a std::collections::BTreeSet<usize>,
    pub(super) selected_repo_section: Option<(usize, GitRefKind)>,
}

/// Collects visible branch/tag rows for either grouped (`ref-2`) or per-repo (`ref-3`) mode.
pub(super) fn collect_ref_rows<'a>(args: CollectRefRowsArgs<'a>) -> Vec<RefRow<'a>> {
    let needle = args.query.trim().to_lowercase();
    let mut rows = Vec::new();
    if needle.is_empty() {
        rows.push(RefRow::HeadCurrent);
    }
    let local_collapsed =
        args.collapsed_mask & GitLogController::ref_group_bit(GitRefKind::Local) != 0;
    let remote_collapsed =
        args.collapsed_mask & GitLogController::ref_group_bit(GitRefKind::Remote) != 0;
    let tag_collapsed =
        args.collapsed_mask & GitLogController::ref_group_bit(GitRefKind::Tag) != 0;

    if args.repos.len() > 1 && !args.group_by_repo {
        push_per_repo_sections(
            &mut rows,
            args.refs,
            args.repos,
            &needle,
            (local_collapsed, remote_collapsed, tag_collapsed),
            args.expanded_repos,
            args.selected_repo_section,
        );
    } else if args.repos.len() > 1 && args.group_by_repo {
        push_grouped_multi_repo_sections(
            &mut rows,
            args.refs,
            args.repos,
            &needle,
            (local_collapsed, remote_collapsed, tag_collapsed),
            args.origin_collapsed,
        );
    } else {
        push_single_repo_sections(
            &mut rows,
            args.refs,
            args.repos.first().map(|r| r.name.as_str()),
            &needle,
            (local_collapsed, remote_collapsed, tag_collapsed),
            args.origin_collapsed,
        );
    }
    rows
}

fn push_grouped_multi_repo_sections<'a>(
    rows: &mut Vec<RefRow<'a>>,
    refs: &'a [GitRefEntry],
    repos: &[GitRepoUiEntry],
    needle: &str,
    (local_collapsed, remote_collapsed, tag_collapsed): (bool, bool, bool),
    origin_collapsed: bool,
) {
    let mut locals: BTreeMap<String, (Vec<String>, bool, Option<usize>)> = BTreeMap::new();
    for repo in repos {
        let names: Vec<String> = if repo.branches.is_empty() && !repo.branch.is_empty() {
            vec![repo.branch.clone()]
        } else {
            repo.branches.clone()
        };
        for b in names {
            if !needle.is_empty() && !b.to_lowercase().contains(needle) {
                continue;
            }
            let entry = locals.entry(b.clone()).or_insert_with(|| (Vec::new(), false, None));
            if !entry.0.contains(&repo.name) {
                entry.0.push(repo.name.clone());
            }
            if repo.branch == b {
                entry.1 = true;
            }
            if entry.2.is_none() {
                entry.2 = refs.iter().position(|r| r.kind == GitRefKind::Local && r.name == b);
            }
        }
    }
    if !locals.is_empty() {
        rows.push(RefRow::Header {
            title: tr("git-log-ref-local"),
            id: 10,
            count: locals.len(),
            kind: GitRefKind::Local,
            collapsed: local_collapsed,
        });
        if !local_collapsed {
            for (idx, (name, (repo_names, is_current, first_ref_index))) in locals.into_iter().enumerate() {
                rows.push(RefRow::GroupedEntry {
                    id: 1_000 + idx as u64,
                    name,
                    repos_suffix: format!("({})", repo_names.join(", ")),
                    kind: GitRefKind::Local,
                    is_current,
                    is_remote_origin: false,
                    depth: 0,
                    first_ref_index,
                });
            }
        }
    }

    push_grouped_remote_section(rows, refs, repos, needle, (remote_collapsed, origin_collapsed));
    push_tag_section(rows, refs, repos.first().map(|r| r.name.as_str()), needle, tag_collapsed);
}

fn push_grouped_remote_section<'a>(
    rows: &mut Vec<RefRow<'a>>,
    refs: &'a [GitRefEntry],
    repos: &[GitRepoUiEntry],
    needle: &str,
    (remote_collapsed, origin_collapsed): (bool, bool),
) {
    let mut remote_origin: BTreeMap<String, (Vec<String>, Option<usize>)> = BTreeMap::new();
    for repo in repos {
        let b = if !repo.branch.is_empty() { repo.branch.as_str() } else { continue };
        let full = format!("origin/{b}");
        if !needle.is_empty() && !full.to_lowercase().contains(needle) {
            continue;
        }
        let slot = remote_origin.entry(b.to_owned()).or_insert_with(|| (Vec::new(), None));
        if !slot.0.contains(&repo.name) {
            slot.0.push(repo.name.clone());
        }
        if slot.1.is_none() {
            slot.1 = refs.iter().position(|r| r.kind == GitRefKind::Remote && r.name == full);
        }
    }
    for (idx, entry) in refs.iter().enumerate() {
        if entry.kind == GitRefKind::Remote
            && !is_symbolic_remote_head(entry)
            && ref_matches(entry, needle)
        {
            let leaf = entry.name.strip_prefix("origin/").unwrap_or(&entry.name);
            if leaf.is_empty() || leaf == "HEAD" || leaf == "origin" {
                continue;
            }
            let slot = remote_origin.entry(leaf.to_owned()).or_insert_with(|| (Vec::new(), Some(idx)));
            if slot.1.is_none() {
                slot.1 = Some(idx);
            }
        }
    }
    if remote_origin.is_empty() {
        return;
    }
    rows.push(RefRow::Header {
        title: tr("git-log-ref-remote"),
        id: 20,
        count: remote_origin.len(),
        kind: GitRefKind::Remote,
        collapsed: remote_collapsed,
    });
    if remote_collapsed {
        return;
    }
    rows.push(RefRow::RemoteOriginFolder {
        label: "origin".to_owned(),
        collapsed: origin_collapsed,
    });
    if origin_collapsed {
        return;
    }
    for (idx, (name, (repo_names, first_ref_index))) in remote_origin.into_iter().enumerate() {
        let suffix = if repo_names.is_empty() {
            String::new()
        } else {
            format!("({})", repo_names.join(", "))
        };
        rows.push(RefRow::GroupedEntry {
            id: 2_000 + idx as u64,
            name,
            repos_suffix: suffix,
            kind: GitRefKind::Remote,
            is_current: false,
            is_remote_origin: true,
            depth: 1,
            first_ref_index,
        });
    }
}

fn push_per_repo_sections<'a>(
    rows: &mut Vec<RefRow<'a>>,
    refs: &'a [GitRefEntry],
    repos: &[GitRepoUiEntry],
    needle: &str,
    (local_collapsed, remote_collapsed, tag_collapsed): (bool, bool, bool),
    expanded_repos: &std::collections::BTreeSet<usize>,
    selected_repo_section: Option<(usize, GitRefKind)>,
) {
    let matched_repos: Vec<&GitRepoUiEntry> = repos
        .iter()
        .filter(|r| needle.is_empty() || r.name.to_lowercase().contains(needle) || r.branches.iter().any(|b| b.to_lowercase().contains(needle)))
        .collect();
    if !matched_repos.is_empty() {
        rows.push(RefRow::Header {
            title: tr("git-log-ref-local"),
            id: 10,
            count: matched_repos.len(),
            kind: GitRefKind::Local,
            collapsed: local_collapsed,
        });
        if !local_collapsed {
            for repo in &matched_repos {
                let expanded = expanded_repos.contains(&repo.index);
                rows.push(RefRow::RepoHeader {
                    repo_index: repo.index,
                    name: repo.name.clone(),
                    expanded,
                    section: GitRefKind::Local,
                    is_selected: selected_repo_section == Some((repo.index, GitRefKind::Local)),
                });
                if expanded {
                    let list: Vec<String> = if repo.branches.is_empty() && !repo.branch.is_empty() {
                        vec![repo.branch.clone()]
                    } else {
                        repo.branches.clone()
                    };
                    for (b_idx, branch) in list.into_iter().enumerate() {
                        rows.push(RefRow::RepoBranchEntry {
                            repo_index: repo.index,
                            is_current: repo.branch == branch,
                            branch_name: branch,
                            depth: 1,
                            id: 3_000 + (repo.index as u64) * 100 + b_idx as u64,
                        });
                    }
                }
            }
        }
        rows.push(RefRow::Header {
            title: tr("git-log-ref-remote"),
            id: 20,
            count: matched_repos.len(),
            kind: GitRefKind::Remote,
            collapsed: remote_collapsed,
        });
        if !remote_collapsed {
            for repo in &matched_repos {
                let expanded = expanded_repos.contains(&repo.index);
                rows.push(RefRow::RepoHeader {
                    repo_index: repo.index,
                    name: repo.name.clone(),
                    expanded,
                    section: GitRefKind::Remote,
                    is_selected: selected_repo_section == Some((repo.index, GitRefKind::Remote)),
                });
            }
        }
    }
    push_tag_section(rows, refs, repos.first().map(|r| r.name.as_str()), needle, tag_collapsed);
}

fn push_single_repo_sections<'a>(
    rows: &mut Vec<RefRow<'a>>,
    refs: &'a [GitRefEntry],
    repo_name: Option<&str>,
    needle: &str,
    (local_collapsed, remote_collapsed, tag_collapsed): (bool, bool, bool),
    origin_collapsed: bool,
) {
    let locals: Vec<(usize, &'a GitRefEntry)> = refs
        .iter()
        .enumerate()
        .filter(|(_, e)| e.kind == GitRefKind::Local && ref_matches(e, needle))
        .collect();
    if !locals.is_empty() {
        rows.push(RefRow::Header {
            title: tr("git-log-ref-local"),
            id: 10,
            count: locals.len(),
            kind: GitRefKind::Local,
            collapsed: local_collapsed,
        });
        if !local_collapsed {
            for (index, entry) in locals {
                rows.push(RefRow::Entry {
                    index,
                    entry,
                    label: entry.name.clone(),
                    depth: 0,
                });
            }
        }
    }
    let remotes: Vec<(usize, &'a GitRefEntry)> = refs
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            e.kind == GitRefKind::Remote
                && !is_symbolic_remote_head(e)
                && ref_matches(e, needle)
        })
        .collect();
    if !remotes.is_empty() {
        rows.push(RefRow::Header {
            title: tr("git-log-ref-remote"),
            id: 20,
            count: remotes.len(),
            kind: GitRefKind::Remote,
            collapsed: remote_collapsed,
        });
        if !remote_collapsed {
            rows.push(RefRow::RemoteOriginFolder {
                label: "origin".to_owned(),
                collapsed: origin_collapsed,
            });
            if !origin_collapsed {
                for (index, entry) in remotes {
                    let leaf = entry.name.strip_prefix("origin/").unwrap_or(&entry.name);
                    rows.push(RefRow::Entry {
                        index,
                        entry,
                        label: leaf.to_owned(),
                        depth: 1,
                    });
                }
            }
        }
    }
    push_tag_section(rows, refs, repo_name, needle, tag_collapsed);
}

fn push_tag_section<'a>(
    rows: &mut Vec<RefRow<'a>>,
    refs: &'a [GitRefEntry],
    repo_name: Option<&str>,
    needle: &str,
    tag_collapsed: bool,
) {
    let tags: Vec<(usize, &'a GitRefEntry)> = refs
        .iter()
        .enumerate()
        .filter(|(_, e)| e.kind == GitRefKind::Tag && ref_matches(e, needle))
        .collect();
    if tags.is_empty() {
        return;
    }
    rows.push(RefRow::Header {
        title: tr("git-log-ref-tag"),
        id: 30,
        count: tags.len(),
        kind: GitRefKind::Tag,
        collapsed: tag_collapsed,
    });
    if !tag_collapsed {
        let suffix = repo_name.map(|n| format!(" ({n})")).unwrap_or_default();
        for (index, entry) in tags {
            rows.push(RefRow::Entry {
                index,
                entry,
                label: format!("{}{suffix}", entry.name),
                depth: 0,
            });
        }
    }
}

fn is_symbolic_remote_head(entry: &GitRefEntry) -> bool {
    entry.full_ref.ends_with("/HEAD") || entry.name.ends_with("/HEAD") || entry.name == "origin"
}

/// Case-insensitive substring match across display name and full ref path.
pub(super) fn ref_matches(entry: &GitRefEntry, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    entry.name.to_lowercase().contains(needle) || entry.full_ref.to_lowercase().contains(needle)
}
