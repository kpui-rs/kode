// @author kongweiguang

//! Single-binary reference plugin loop for real subprocess transport tests.

use std::io::{self, Read, Write};

use super::error::PluginHostError;
use super::rpc::{PluginRpcResponse, read_request_frame, write_response_frame};

/// Serves `kode-extension-rpc/1` on the production helper's stdin and stdout pipes.
pub fn run_reference_plugin_stdio() -> Result<(), PluginHostError> {
    let input = io::stdin();
    let output = io::stdout();
    run_reference_plugin(&mut input.lock(), output)
}

/// Serves a libtest child while reserving stderr exclusively for binary RPC frames.
#[cfg(test)]
pub(super) fn run_reference_plugin_test_child() -> Result<(), PluginHostError> {
    let input = io::stdin();
    let output = io::stderr();
    run_reference_plugin(&mut input.lock(), output)
}

/// Echoes bounded request payloads without interpreting them or retaining caller data.
fn run_reference_plugin<R: Read, W: Write>(
    input: &mut R,
    mut output: W,
) -> Result<(), PluginHostError> {
    while let Some(request) = read_request_frame(input)? {
        let response = PluginRpcResponse::success(request.request_id(), request.payload().to_vec());
        write_response_frame(&mut output, &response)?;
    }
    Ok(())
}
