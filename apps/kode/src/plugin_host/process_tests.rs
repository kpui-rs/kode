// @author kongweiguang

//! Real OS child-process crash, panel retention, and restart-budget tests.

use std::sync::Arc;

use kode_core::WorkspaceId;
use kode_core::services::{ExtensionGrantIdentity, ExtensionId, GrantCapability, RequestId};
use kpui::ext::CapabilityPolicy;

use super::PluginHost;
use super::error::{PluginHostError, PluginQuota};
use super::rpc::PluginRpcRequest;
use super::transport::{PluginRpcTransport, spawn_test_harness};

/// Runs only when the parent test launches this test binary as the reference plugin process.
#[test]
#[ignore = "invoked as an OS subprocess by the parent lifecycle test"]
fn reference_plugin_child_mode() {
    let result = super::reference_plugin::run_reference_plugin_test_child();
    assert!(result.is_ok(), "reference child failed: {result:?}");
}

/// Builds the same exact install identity across child restarts.
fn identity() -> ExtensionGrantIdentity {
    ExtensionGrantIdentity {
        extension_id: ExtensionId::new(88),
        install_id: 91,
        artifact_id: "sha256:process-reference".to_owned(),
        workspace_id: Some(WorkspaceId::new(93)),
    }
}

/// Crashes and restarts the real test-binary child while keeping its committed panel mounted.
#[test]
fn real_os_child_crash_isolated_and_restart_budget_is_enforced() {
    use kode_core::services::spec_vectors::valid_depth_16_vector;

    let transport = Arc::new(must(spawn_test_harness()));
    let host = PluginHost::new(
        identity(),
        [GrantCapability::EditorRead, GrantCapability::UiPanel],
        Arc::clone(&transport) as Arc<dyn PluginRpcTransport>,
    );
    host.configure_panel_validation(
        10,
        CapabilityPolicy::new().with_allowed_action_kinds_mask(1 << 2),
    );
    let panel_bytes = valid_depth_16_vector();
    let panel_request =
        PluginRpcRequest::new(RequestId::new(500), GrantCapability::UiPanel, panel_bytes)
            .with_resource_id(950);
    must(host.execute(panel_request));
    assert_eq!(host.panel_count(), 1);
    assert!(host.last_valid_panel_snapshot().is_some());

    for restart_number in 1..=3_u128 {
        must(transport.crash_child());
        let failure = host.execute(PluginRpcRequest::new(
            RequestId::new(500 + restart_number),
            GrantCapability::EditorRead,
            b"child-crash-probe".to_vec(),
        ));
        assert!(matches!(failure, Err(PluginHostError::TransportClosed)));
        assert_eq!(host.panel_count(), 1);
        assert!(host.panel(950).is_some());
        assert!(host.last_valid_panel_snapshot().is_some());
        must(host.restart());
        assert!(host.is_active());
    }

    must(transport.crash_child());
    assert!(matches!(
        host.execute(PluginRpcRequest::new(
            RequestId::new(504),
            GrantCapability::EditorRead,
            vec![],
        )),
        Err(PluginHostError::TransportClosed)
    ));
    assert_eq!(
        host.restart(),
        Err(PluginHostError::QuotaExceeded(PluginQuota::RestartBudget))
    );
    assert_eq!(host.panel_count(), 1);
    assert!(host.panel(950).is_some());
}

/// Converts an expected successful setup operation into its value.
fn must<T, E: std::fmt::Debug>(result: Result<T, E>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("unexpected error: {error:?}"),
    }
}
