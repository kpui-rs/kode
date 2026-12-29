// @author kongweiguang
//! Unit tests for split-pane size clamping, 160px minimums, and unified semantic node keys.

use super::*;

#[test]
fn compute_split_pane_widths_clamps_ratio_and_reserves_divider() {
    assert_eq!(compute_split_pane_widths(1001.0, 0.5), (500.0, 500.0));
    assert_eq!(compute_split_pane_widths(1001.0, 0.05), (200.0, 800.0));
    assert_eq!(compute_split_pane_widths(1001.0, 0.99), (800.0, 200.0));
    assert_eq!(compute_split_pane_widths(801.0, f32::NAN), (400.0, 400.0));
    assert_eq!(compute_split_pane_widths(0.5, 0.5), (0.0, 0.0));
}

#[test]
fn compute_split_pane_sizes_enforces_160px_minimum_on_both_sides() {
    let (a, b) = compute_split_pane_sizes(501.0, 0.2);
    assert_eq!(a, 160.0);
    assert_eq!(b, 340.0);
    let (c, d) = compute_split_pane_sizes(501.0, 0.8);
    assert_eq!(c, 340.0);
    assert_eq!(d, 160.0);
    assert_eq!(compute_split_pane_sizes(1001.0, f32::NAN), (500.0, 500.0));
}

#[test]
fn split_semantic_node_keys_are_distinct_across_arbitrary_panes() {
    assert_eq!(pane_divider_key(0), SPLIT_DIVIDER_KEY);
    let keys = [
        split_pane_node_key(EditorGroupId::Primary),
        split_pane_node_key(EditorGroupId::Secondary),
        pane_node_key(2),
        split_tabbar_node_key(EditorGroupId::Primary),
        split_tabbar_node_key(EditorGroupId::Secondary),
        pane_tabbar_key(2),
        split_surface_node_key(EditorGroupId::Primary),
        split_surface_node_key(EditorGroupId::Secondary),
        pane_surface_key(2),
        pane_lines_key(0),
        pane_lines_key(1),
        pane_lines_key(2),
        pane_scrollbar_key(0),
        pane_scrollbar_key(1),
        pane_scrollbar_key(2),
        SPLIT_DIVIDER_KEY,
        pane_divider_key(1),
    ];
    for i in 0..keys.len() {
        for j in (i + 1)..keys.len() {
            assert_ne!(keys[i], keys[j], "key collision at ({i}, {j})");
        }
    }
}

#[derive(Debug)]
struct RecordingA11yHost {
    viewport: kpui::prelude::Size<kpui::prelude::Px>,
    latest_controls: std::rc::Rc<std::cell::RefCell<Vec<kpui::host::SemanticControl>>>,
}

impl kpui::prelude::RuntimeHost for RecordingA11yHost {
    fn viewport(&self) -> kpui::prelude::Size<kpui::prelude::Px> {
        self.viewport
    }
    fn scale_factor(&self) -> kpui::prelude::ScaleFactor {
        kpui::prelude::ScaleFactor::STANDARD_1X
    }
    fn present(&mut self, _plan: &kpui::prelude::FramePlan) -> Result<(), kpui::prelude::HostError> {
        Ok(())
    }
    fn publish_accessibility_snapshot(
        &mut self,
        controls: &[kpui::host::SemanticControl],
    ) -> Result<(), kpui::prelude::HostError> {
        let mut slot = self.latest_controls.borrow_mut();
        slot.clear();
        slot.extend_from_slice(controls);
        Ok(())
    }
    fn capabilities(&self) -> kpui::prelude::HostCapabilities {
        kpui::prelude::HostCapabilities::default()
    }
    fn next_event(&mut self) -> Result<Option<kpui::platform::PlatformEvent>, kpui::prelude::HostError> {
        Ok(None)
    }
}

impl crate::fixture::host::HitTestHostExt for RecordingA11yHost {}

fn temp_test_dir(label: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-w18-a11y-{label}-{}-{nanos}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    dir
}

fn collect_document_controls(
    controls: &[kpui::host::SemanticControl],
) -> Vec<kpui::host::SemanticControl> {
    controls
        .iter()
        .filter(|c| c.role == kpui::prelude::SemanticRole::Document)
        .cloned()
        .collect()
}

#[test]
fn split_down_and_split_right_emit_two_distinct_document_a11y_nodes() {
    use kpui::prelude::{Px, Size, WindowId};

    let dir = temp_test_dir("axes");
    let _ = std::fs::write(dir.join("alpha.rs"), "pub fn alpha_marker() {}\n");
    let _ = std::fs::write(dir.join("beta.rs"), "pub fn beta_marker() {}\n");
    let captured = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let host = RecordingA11yHost {
        viewport: Size::new(Px(1280.0), Px(820.0)),
        latest_controls: std::rc::Rc::clone(&captured),
    };
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        host,
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init: {e}"));
    {
        let mut wb = session.controller.borrow_mut();
        let va = wb.open_file("alpha.rs").unwrap_or_else(|e| panic!("open a: {e}")).view_id();
        let vb = wb.open_file("beta.rs").unwrap_or_else(|e| panic!("open b: {e}")).view_id();
        wb.split_layout_mut().open_view_in_group(EditorGroupId::Primary, va);
        wb.split_layout_mut().open_view_in_group(EditorGroupId::Secondary, vb);
        wb.split_layout_mut().set_axis(SplitAxisKind::Vertical);
    }
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild split down: {e}"));
    let down_docs = collect_document_controls(&captured.borrow());
    assert_eq!(down_docs.len(), 2, "Split Down must expose 2 Document nodes: {down_docs:?}");
    let (d1, d2) = (&down_docs[0], &down_docs[1]);
    assert_eq!(d1.name, "alpha.rs");
    assert_eq!(d2.name, "beta.rs");
    assert!(d1.value.as_deref().is_some_and(|v| v.contains("alpha_marker")));
    assert!(d2.value.as_deref().is_some_and(|v| v.contains("beta_marker")));
    assert!(
        d2.bounds.origin.y.0 > d1.bounds.origin.y.0 + 100,
        "Split Down must stack panes vertically: p1={:?}, p2={:?}",
        d1.bounds,
        d2.bounds
    );

    session.controller.borrow_mut().split_layout_mut().set_axis(SplitAxisKind::Horizontal);
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild split right: {e}"));
    let right_docs = collect_document_controls(&captured.borrow());
    assert_eq!(right_docs.len(), 2, "Split Right must expose 2 Document nodes: {right_docs:?}");
    let (r1, r2) = (&right_docs[0], &right_docs[1]);
    assert_eq!(r1.name, "alpha.rs");
    assert_eq!(r2.name, "beta.rs");
    assert!(
        r2.bounds.origin.x.0 > r1.bounds.origin.x.0 + 100,
        "Split Right must lay panes side-by-side: p1={:?}, p2={:?}",
        r1.bounds,
        r2.bounds
    );
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn same_file_split_disambiguates_document_a11y_names_by_pane() {
    use kpui::prelude::{Px, Size, WindowId};

    let dir = temp_test_dir("same-file");
    let _ = std::fs::write(dir.join("shared.rs"), "pub fn shared_fn() {}\n");
    let captured = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let host = RecordingA11yHost {
        viewport: Size::new(Px(1280.0), Px(820.0)),
        latest_controls: std::rc::Rc::clone(&captured),
    };
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        host,
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init: {e}"));
    {
        let mut wb = session.controller.borrow_mut();
        let _ = wb.open_file("shared.rs").unwrap_or_else(|e| panic!("open: {e}"));
        wb.split_right().unwrap_or_else(|e| panic!("split_right: {e}"));
    }
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));
    let docs = collect_document_controls(&captured.borrow());
    assert_eq!(docs.len(), 2, "same-file split must expose 2 Document nodes: {docs:?}");
    assert_ne!(docs[0].name, docs[1].name);
    assert!(docs[0].name.contains("shared.rs") && docs[0].name.contains("1"));
    assert!(docs[1].name.contains("shared.rs") && docs[1].name.contains("2"));
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}
