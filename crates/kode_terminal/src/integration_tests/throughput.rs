// @author kongweiguang

//! Randomly fragmented terminal stream equivalence and throughput coverage.

use super::{
    RandomChunkPlan, assert_grid_result, feed_grid_coalesced, feed_grid_fragments,
    final_grid_delta, mixed_stream, throughput_bytes,
};
#[cfg(not(debug_assertions))]
use std::time::Duration;

#[test]
#[allow(
    clippy::print_stdout,
    reason = "The release throughput gate prints independent stream measurements."
)]
fn fifty_mib_random_fragments_match_coalesced_grid_state() {
    let stream = mixed_stream(throughput_bytes());
    let plan = RandomChunkPlan::new(stream.len());
    assert_eq!(plan.min_fragment, 1);
    assert_eq!(plan.max_fragment, 7);
    assert!(plan.fragment_sizes.len() >= stream.len() / 7);

    let (mut expected, expected_replacements, coalesced_elapsed) = feed_grid_coalesced(&stream);
    let (mut actual, actual_replacements, fragmented_elapsed) =
        feed_grid_fragments(plan.fragments(&stream));
    println!(
        "50 MiB coalesced stream: {:.3} ms",
        coalesced_elapsed.as_secs_f64() * 1000.0
    );
    println!(
        "50 MiB random 1..=7 B fragmented stream: {:.3} ms",
        fragmented_elapsed.as_secs_f64() * 1000.0
    );
    assert_grid_result(&mut expected, expected_replacements, cfg!(debug_assertions));
    assert_grid_result(&mut actual, actual_replacements, cfg!(debug_assertions));
    assert_eq!(
        final_grid_delta(&mut actual),
        final_grid_delta(&mut expected)
    );
    #[cfg(not(debug_assertions))]
    assert!(
        coalesced_elapsed < Duration::from_millis(150),
        "coalesced stream took {coalesced_elapsed:?}"
    );
}
