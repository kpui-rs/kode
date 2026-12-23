// @author kongweiguang

//! Lazy per-session and shared scrollback budget regression coverage.

use super::{ScrollbackBudget, TermGrid};
use crate::vt_parser::VtSink;
use std::sync::Arc;

#[test]
fn scrollback_is_lazy_and_respects_session_and_shared_byte_caps() {
    const ROW_BYTES: usize = 80 * size_of::<crate::TermCell>();
    const SESSION_LIMIT: usize = 16 * 1024 * 1024;
    const SESSION_ROWS: usize = SESSION_LIMIT / ROW_BYTES;
    let shared = Arc::new(ScrollbackBudget::new(64 * 1024 * 1024));
    let mut grids = (0..5)
        .map(|_| TermGrid::with_scrollback_budget(80, 1, SESSION_LIMIT, Arc::clone(&shared)))
        .collect::<Vec<_>>();
    assert_eq!(shared.used_bytes(), 0);
    assert!(
        grids
            .iter()
            .all(|grid| grid.scrollback_resident_bytes() == 0)
    );

    for grid in &mut grids {
        for _ in 0..SESSION_ROWS + 2 {
            grid.print_ascii(b"x");
            grid.carriage_return();
            grid.line_feed();
        }
        assert!(grid.scrollback_resident_bytes() <= SESSION_LIMIT);
        assert!(grid.scrollback_len() <= SESSION_ROWS);
    }
    assert!(
        grids[..4]
            .iter()
            .all(|grid| grid.scrollback_resident_bytes() == SESSION_ROWS * ROW_BYTES)
    );
    assert!(grids[4].scrollback_resident_bytes() == 0);
    assert!(shared.used_bytes() <= shared.limit_bytes());
    assert_eq!(shared.used_bytes(), 4 * SESSION_ROWS * ROW_BYTES);

    drop(grids);
    assert_eq!(shared.used_bytes(), 0);
}
