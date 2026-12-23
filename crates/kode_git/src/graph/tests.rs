// @author kongweiguang

use super::*;

fn graph(commits: &[CommitNode]) -> CommitGraph {
    match build_commit_graph(commits, 24.0, 28.0) {
        Ok(value) => value,
        Err(error) => panic!("graph failed: {error:?}"),
    }
}

#[test]
fn retained_bezier_graph_handles_linear_branch_merge_and_octopus_history() {
    let linear = graph(&[
        CommitNode {
            id: 3,
            parents: vec![2],
        },
        CommitNode {
            id: 2,
            parents: vec![1],
        },
        CommitNode {
            id: 1,
            parents: Vec::new(),
        },
    ]);
    assert_eq!(linear.edges().len(), 2);
    assert_eq!(linear.lane_count(), 1);
    assert!(
        linear
            .edges()
            .iter()
            .all(|edge| edge.path.segments().len() == 2)
    );

    let branch = graph(&[
        CommitNode {
            id: 5,
            parents: vec![4],
        },
        CommitNode {
            id: 6,
            parents: vec![4],
        },
        CommitNode {
            id: 4,
            parents: vec![3],
        },
        CommitNode {
            id: 3,
            parents: Vec::new(),
        },
    ]);
    assert_eq!(branch.nodes().len(), 4);
    assert_eq!(branch.edges().len(), 3);

    let merge = graph(&[
        CommitNode {
            id: 9,
            parents: vec![8, 7],
        },
        CommitNode {
            id: 8,
            parents: vec![6],
        },
        CommitNode {
            id: 7,
            parents: vec![6],
        },
        CommitNode {
            id: 6,
            parents: Vec::new(),
        },
    ]);
    assert_eq!(
        merge.edges().iter().filter(|edge| edge.child == 9).count(),
        2
    );
    assert!(merge.lane_count() >= 2);

    let octopus = graph(&[CommitNode {
        id: 20,
        parents: vec![19, 18, 17, 16, 15],
    }]);
    assert_eq!(octopus.edges().len(), 5);
    assert!(octopus.lane_count() >= 5);
    assert!(
        octopus
            .edges()
            .iter()
            .all(|edge| edge.path.segments().len() == 2)
    );
}
