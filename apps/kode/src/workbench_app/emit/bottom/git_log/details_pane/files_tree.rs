// @author kongweiguang
#![deny(unsafe_code)]

//! Directory-chain compaction and direct-files-first ordering for the Git Log Changed Files tree.

use kode_git::CommitFileTreeNode;

struct TreeBucket {
    node: CommitFileTreeNode,
    dirs: Vec<Self>,
    files: Vec<CommitFileTreeNode>,
}

/// Compacts single-child directory chains and lists direct files before nested subdirectories
/// so actual changed files stay visible at default dock height.
pub(super) fn compact_and_order_file_rows(
    nodes: &[CommitFileTreeNode],
    tree_mode: bool,
) -> Vec<CommitFileTreeNode> {
    if !tree_mode || nodes.is_empty() {
        return nodes.to_vec();
    }
    let mut roots: Vec<TreeBucket> = Vec::new();
    let mut root_files: Vec<CommitFileTreeNode> = Vec::new();
    let mut stack: Vec<TreeBucket> = Vec::new();

    let flush_to = |depth: usize, stack: &mut Vec<TreeBucket>, roots: &mut Vec<TreeBucket>| {
        while stack.len() > depth {
            if let Some(done) = stack.pop() {
                if let Some(parent) = stack.last_mut() {
                    parent.dirs.push(done);
                } else {
                    roots.push(done);
                }
            }
        }
    };

    for item in nodes {
        flush_to(item.depth, &mut stack, &mut roots);
        if item.is_dir {
            stack.push(TreeBucket {
                node: item.clone(),
                dirs: Vec::new(),
                files: Vec::new(),
            });
        } else if let Some(parent) = stack.last_mut() {
            parent.files.push(item.clone());
        } else {
            root_files.push(item.clone());
        }
    }
    flush_to(0, &mut stack, &mut roots);

    let mut out = Vec::with_capacity(nodes.len());
    for mut file in root_files {
        file.depth = 0;
        out.push(file);
    }
    for dir in roots {
        flatten_compacted_bucket(dir, 0, &mut out);
    }
    out
}

fn flatten_compacted_bucket(
    mut bucket: TreeBucket,
    depth: usize,
    out: &mut Vec<CommitFileTreeNode>,
) {
    let mut label = bucket.node.label.clone();
    while !bucket.node.collapsed && bucket.files.is_empty() && bucket.dirs.len() == 1 {
        let Some(child) = bucket.dirs.pop() else {
            break;
        };
        label.push('/');
        label.push_str(&child.node.label);
        bucket = child;
    }
    let mut dir_row = bucket.node;
    dir_row.label = label;
    dir_row.depth = depth;
    let collapsed = dir_row.collapsed;
    out.push(dir_row);
    if collapsed {
        return;
    }
    for mut file in bucket.files {
        file.depth = depth + 1;
        out.push(file);
    }
    for child in bucket.dirs {
        flatten_compacted_bucket(child, depth + 1, out);
    }
}
