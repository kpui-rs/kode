// @author kongweiguang
#![deny(unsafe_code)]

//! Deterministic KH-12 acceptance matrix with bounded CI fixtures and JSON measurements.

#[path = "kh12_acceptance/cache_buffer.rs"]
mod cache_buffer;
#[path = "kh12_acceptance/editor_geometry.rs"]
mod editor_geometry;
#[path = "kh12_acceptance/git_acceptance.rs"]
mod git_acceptance;
#[path = "kh12_acceptance/safety_contracts.rs"]
mod safety_contracts;
#[path = "kh12_acceptance/search_terminal.rs"]
mod search_terminal;

use std::fmt::Debug;
use std::io::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// One named measurement with an explicit byte metric so reports do not imply unmeasured totals.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Metric {
    name: &'static str,
    measure: &'static str,
    elapsed_ns: u128,
    source_bytes: u64,
    measured_bytes: u64,
    units: u64,
}

impl Metric {
    /// Captures a stable field layout while keeping wall-clock values as exact nanoseconds.
    pub(crate) fn new(
        name: &'static str,
        measure: &'static str,
        started: Instant,
        source_bytes: u64,
        measured_bytes: u64,
        units: u64,
    ) -> Self {
        Self {
            name,
            measure,
            elapsed_ns: started.elapsed().as_nanos(),
            source_bytes,
            measured_bytes,
            units,
        }
    }
}

/// Creates isolated fixture paths because this package intentionally adds no tempfile dependency.
pub(crate) struct TempDir {
    path: std::path::PathBuf,
}

impl TempDir {
    /// Uses process, clock, and atomic sequence identity to keep parallel runs independent.
    pub(crate) fn new(label: &str) -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        let sequence = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let path = std::env::temp_dir().join(format!(
            "kode-kh12-{}-{label}-{nanos}-{sequence}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).unwrap_or_else(|error| {
            panic!(
                "could not create KH-12 fixture directory {}: {error}",
                path.display()
            )
        });
        Self { path }
    }

    /// Returns the root used by the real filesystem fixture.
    pub(crate) fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl Drop for TempDir {
    /// Removes test-owned files even when one acceptance assertion fails.
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Converts expected setup failures into messages that retain the failing operation.
pub(crate) fn must<T, E: Debug>(result: Result<T, E>, operation: &str) -> T {
    result.unwrap_or_else(|error| panic!("{operation} failed: {error:?}"))
}

/// Runs the matrix serially so one `--nocapture` invocation emits a deterministic JSON record.
#[test]
fn kh12_acceptance_matrix_emits_json_metrics() {
    let suite_started = Instant::now();
    let mut metrics = Vec::new();
    metrics.extend(cache_buffer::run());
    metrics.extend(editor_geometry::run());
    metrics.extend(search_terminal::run());
    metrics.extend(git_acceptance::run());
    metrics.extend(safety_contracts::run());

    let cases = metrics
        .iter()
        .map(|metric| {
            format!(
                "{{\"case\":\"{}\",\"elapsed_ns\":{},\"source_bytes\":{},\"measure\":\"{}\",\"measured_bytes\":{},\"units\":{}}}",
                metric.name,
                metric.elapsed_ns,
                metric.source_bytes,
                metric.measure,
                metric.measured_bytes,
                metric.units
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let report = format!(
        "{{\"suite\":\"KH-12\",\"total_elapsed_ns\":{},\"case_count\":{},\"cases\":[{}]}}\n",
        suite_started.elapsed().as_nanos(),
        metrics.len(),
        cases
    );
    let _ = std::io::stdout().lock().write_all(report.as_bytes());
}
