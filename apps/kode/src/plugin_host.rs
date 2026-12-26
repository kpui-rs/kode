// @author kongweiguang

#![deny(unsafe_code)]

//! Full-capability extension host, framed RPC transport, and KPUI panel gate.

mod audit;
mod error;
#[cfg_attr(not(test), allow(dead_code, reason = "Declarative plugin manifest sandbox API for extension loading"))]
pub mod manifest_sandbox;
mod panel;
mod reference_plugin;
mod rpc;
mod state;
mod transport;

#[cfg(test)]
mod process_tests;
#[cfg(test)]
mod tests;

pub use audit::{PluginAuditRecord, RedactedAuditMetadata};
pub use error::{PluginHostError, PluginQuota};
pub use panel::PluginPanelSlot;
pub use reference_plugin::run_reference_plugin_stdio;
pub use rpc::{PLUGIN_RPC_PROTOCOL, PluginRpcRequest, PluginRpcResponse, PluginRpcStatus};
pub use state::PluginHost;
pub use transport::{
    CancellationToken, InProcessDuplexTransport, PluginPeerReceiveError, PluginRpcCall,
    PluginRpcPeer, PluginRpcTransport, StdioSubprocessTransport,
};
