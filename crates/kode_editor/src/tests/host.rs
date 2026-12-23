// @author kongweiguang

//! Headless component lifecycle, state reconstruction, diagnostics, and first-viewport timing.

use crate::{EditorDocument, EditorDriver, EditorProps};
use kpui::kernel::{ComponentDriver, ComponentId, MountCtx, ReadCtx, SlotWriter, StoreState};
use kpui::types::{NodeKey, Px, Revision, ScopeId, Size};
use kpui_test::{
    RuntimeView, TestApplication, TestConfig, TestContext, TestError, TestEvent, TestHost,
};
use std::time::Instant;

/// Root test app that registers and emits one real editor component through `TestHost`.
#[derive(Debug)]
struct EditorApp {
    driver: Option<ComponentId<EditorDriver>>,
    props: EditorProps,
}

impl TestApplication for EditorApp {
    type Snapshot = EditorProps;

    /// Registers the component through the headless runtime's live registry.
    fn initialize(&mut self, context: &mut TestContext<'_>) -> Result<(), TestError> {
        self.driver = Some(
            context
                .registry_mut()
                .component::<EditorDriver>()
                .map_err(|_| TestError::ApplicationSetup)?,
        );
        Ok(())
    }

    /// Accepts synthetic events without changing the immutable test document.
    fn dispatch(
        &mut self,
        _event: &TestEvent,
        _context: &mut TestContext<'_>,
    ) -> Result<(), TestError> {
        Ok(())
    }

    /// Captures the props needed to reconstruct the root app for deterministic replay.
    fn checkpoint(&self, _runtime: &RuntimeView<'_>) -> Self::Snapshot {
        self.props.clone()
    }

    /// Rebuilds a root app; the new runtime registers its own component identity.
    fn reconstruct(snapshot: &Self::Snapshot) -> Result<Self, TestError> {
        Ok(Self {
            driver: None,
            props: snapshot.clone(),
        })
    }

    /// Emits one stateful editor component under a stable semantic root key.
    fn emit(&self, _read: &ReadCtx, writer: &mut SlotWriter) {
        if let Some(driver) = self.driver {
            writer.component(NodeKey::from_str("test/editor"), driver, self.props.clone());
        }
    }
}

/// Mounts a two-hundred-thousand-line editor and records actual visible-row emit time.
#[test]
fn test_host_mounts_editor_reconstructs_state_and_emits_fast_viewport() {
    let line_count = 200_000_usize;
    let mut text = String::with_capacity(line_count * 16);
    for line in 0..line_count {
        if line > 0 {
            text.push('\n');
        }
        text.push_str("let value = 1;");
    }
    let document = EditorDocument::from_text("main.rs", &text).unwrap();
    let props = EditorProps::new(document).with_viewport(800.0, 400.0);
    let app = EditorApp {
        driver: None,
        props: props.clone(),
    };
    let host = TestHost::new(TestConfig::new(Size::new(Px(800.0), Px(400.0))), app).unwrap();
    host.assert_lints().unwrap();

    let mut mount = MountCtx::new(ScopeId::INVALID);
    let mut state = EditorDriver::mount(&props, &mut mount).unwrap();
    let checkpoint = state.checkpoint();
    let expected_rows = state.virtual_index().unwrap().row_count();
    state.rollback(checkpoint.clone());
    let rebuilt = crate::EditorState::reconstruct(&checkpoint);
    assert_eq!(state.virtual_index().unwrap().row_count(), expected_rows);
    assert_eq!(rebuilt.virtual_index().unwrap().row_count(), expected_rows);

    let read = ReadCtx::new(ScopeId::INVALID, Revision::INITIAL);
    let mut writer = SlotWriter::new();
    let started = Instant::now();
    EditorDriver::emit(&state, &props, &read, &mut writer);
    let elapsed = started.elapsed();
    assert!(!writer.has_error());
    if !cfg!(debug_assertions) {
        assert!(
            elapsed.as_millis() < 20,
            "first viewport emit took {elapsed:?}"
        );
    }
    report_first_viewport_ms(elapsed);
}

/// Prints the release benchmark measurement for the required `--nocapture` gate.
#[allow(
    clippy::print_stdout,
    reason = "The release acceptance gate reports the measured viewport emit time."
)]
fn report_first_viewport_ms(elapsed: std::time::Duration) {
    println!(
        "WP23_FIRST_VIEWPORT_EMIT_MS={:.3}",
        elapsed.as_secs_f64() * 1000.0
    );
}
