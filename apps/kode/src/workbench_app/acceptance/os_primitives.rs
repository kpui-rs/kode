// @author kongweiguang
#![deny(unsafe_code)]

use kode_core::services::generate_recovery_entropy;

#[test]
fn kode_core_os_wrapper_returns_distinct_nonzero_entropy() {
    let first = generate_recovery_entropy()
        .unwrap_or_else(|error| panic!("first OS entropy request failed: {error:?}"));
    let second = generate_recovery_entropy()
        .unwrap_or_else(|error| panic!("second OS entropy request failed: {error:?}"));
    assert!(first.iter().any(|byte| *byte != 0));
    assert!(second.iter().any(|byte| *byte != 0));
    assert_ne!(first, second);
}
