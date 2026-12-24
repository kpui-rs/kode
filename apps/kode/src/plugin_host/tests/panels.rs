// @author kongweiguang

//! Golden `SpecChunk v1` and panel quota tests.

use kpui::ext::CapabilityPolicy;

use super::*;

/// Accepts depth sixteen and rejects all eight frozen negative vectors through KPUI.
#[test]
fn spec_chunk_panel_gate_accepts_depth_16_and_rejects_all_invalid_vectors() {
    use kode_core::services::spec_vectors::{invalid_vectors, valid_depth_16_vector};

    let policy = CapabilityPolicy::new().with_allowed_action_kinds_mask(1 << 2);
    let valid_host = planned_host([GrantCapability::UiPanel], Some(valid_depth_16_vector()), 0);
    valid_host.configure_panel_validation(10, policy);
    let valid_request = PluginRpcRequest::new(RequestId::new(30), GrantCapability::UiPanel, vec![])
        .with_resource_id(300);
    must(valid_host.execute(valid_request));
    let panel = valid_host
        .panel(300)
        .unwrap_or_else(|| panic!("validated panel was not retained"));
    assert_eq!(panel.frame().depths(), (1_u8..=16).collect::<Vec<_>>());

    let vectors = invalid_vectors();
    assert_eq!(vectors.len(), 8);
    for (request_id, (slot_id, vector)) in (31_u128..).zip((301_u64..).zip(vectors)) {
        let host = planned_host([GrantCapability::UiPanel], Some(vector.bytes), 0);
        host.configure_panel_validation(10, policy);
        let request =
            PluginRpcRequest::new(RequestId::new(request_id), GrantCapability::UiPanel, vec![])
                .with_resource_id(slot_id);
        assert!(
            matches!(
                host.execute(request),
                Err(PluginHostError::PanelValidation(_))
            ),
            "invalid vector {} was accepted",
            vector.name
        );
    }
}

/// Rejects a ninth panel while retaining the first eight validated slots.
#[test]
fn default_panel_quota_rejects_ninth_valid_slot() {
    use kode_core::services::spec_vectors::valid_depth_16_vector;

    let host = planned_host([GrantCapability::UiPanel], Some(valid_depth_16_vector()), 0);
    host.configure_panel_validation(
        10,
        CapabilityPolicy::new().with_allowed_action_kinds_mask(1 << 2),
    );
    for slot_id in 0..8_u64 {
        let request = PluginRpcRequest::new(
            RequestId::new(40 + u128::from(slot_id)),
            GrantCapability::UiPanel,
            vec![],
        )
        .with_resource_id(400 + slot_id);
        must(host.execute(request));
    }
    let ninth = PluginRpcRequest::new(RequestId::new(49), GrantCapability::UiPanel, vec![])
        .with_resource_id(408);
    assert_eq!(
        host.execute(ninth),
        Err(PluginHostError::QuotaExceeded(
            PluginQuota::PanelsPerExtension
        ))
    );
    assert_eq!(host.panel_count(), 8);
}
