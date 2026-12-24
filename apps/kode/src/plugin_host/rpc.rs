// @author kongweiguang

//! `kode-extension-rpc/1` request and response types with bounded binary framing.

use std::io::{Read, Write};

use kode_core::services::{ExtensionQuotas, GrantCapability, RequestId};

use super::error::PluginHostError;

/// Stable protocol identifier carried by every subprocess frame.
pub const PLUGIN_RPC_PROTOCOL: &str = "kode-extension-rpc/1";

const FRAME_TAG: &[u8] = b"kode-extension-rpc/1\n";
const FRAME_LENGTH_BYTES: usize = 4;
const REQUEST_KIND: u8 = 1;
const RESPONSE_KIND: u8 = 2;
const HEARTBEAT_KIND: u8 = 3;

/// One capability-scoped request sent to an extension process.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginRpcRequest {
    request_id: RequestId,
    capability: GrantCapability,
    resource_id: Option<u64>,
    payload: Vec<u8>,
}

impl PluginRpcRequest {
    /// Creates an RPC request with a stable idempotency key and opaque payload.
    #[must_use]
    pub fn new(request_id: RequestId, capability: GrantCapability, payload: Vec<u8>) -> Self {
        Self {
            request_id,
            capability,
            resource_id: None,
            payload,
        }
    }

    /// Adds a numeric resource identity for redacted audit correlation.
    #[must_use]
    pub const fn with_resource_id(mut self, resource_id: u64) -> Self {
        self.resource_id = Some(resource_id);
        self
    }

    /// Returns the stable request identity.
    #[must_use]
    pub const fn request_id(&self) -> RequestId {
        self.request_id
    }

    /// Returns the capability that is checked at execution and commit.
    #[must_use]
    pub const fn capability(&self) -> GrantCapability {
        self.capability
    }

    /// Returns the optional numeric resource identity used by redacted audit records.
    #[must_use]
    pub const fn resource_id(&self) -> Option<u64> {
        self.resource_id
    }

    /// Returns the opaque payload without interpreting or logging its contents.
    #[must_use]
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// Returns the encoded body size used by the one-mebibyte RPC quota.
    #[must_use]
    pub fn encoded_size(&self) -> usize {
        request_body_size(self.payload.len())
    }
}

/// Coarse result of one extension RPC.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginRpcStatus {
    /// The extension completed the request and returned its opaque result.
    Success,
    /// The extension rejected the request without publishing a result.
    Rejected,
}

/// One bounded response returned by an extension process.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginRpcResponse {
    request_id: RequestId,
    status: PluginRpcStatus,
    item_count: u32,
    payload: Vec<u8>,
}

impl PluginRpcResponse {
    /// Creates a successful response for one request id.
    #[must_use]
    pub fn success(request_id: RequestId, payload: Vec<u8>) -> Self {
        Self {
            request_id,
            status: PluginRpcStatus::Success,
            item_count: 0,
            payload,
        }
    }

    /// Creates a rejected response without a provider-controlled error message.
    #[must_use]
    pub fn rejected(request_id: RequestId) -> Self {
        Self {
            request_id,
            status: PluginRpcStatus::Rejected,
            item_count: 0,
            payload: Vec::new(),
        }
    }

    /// Sets the bounded item count for decoration and diagnostic contributions.
    #[must_use]
    pub const fn with_item_count(mut self, item_count: u32) -> Self {
        self.item_count = item_count;
        self
    }

    /// Returns the request id that the host must match before commit.
    #[must_use]
    pub const fn request_id(&self) -> RequestId {
        self.request_id
    }

    /// Returns the coarse RPC result status.
    #[must_use]
    pub const fn status(&self) -> PluginRpcStatus {
        self.status
    }

    /// Returns the item count used by document contribution quotas.
    #[must_use]
    pub const fn item_count(&self) -> u32 {
        self.item_count
    }

    /// Returns the opaque response payload without exposing it to audit records.
    #[must_use]
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// Returns the encoded body size used by the one-mebibyte RPC quota.
    #[must_use]
    pub fn encoded_size(&self) -> usize {
        response_body_size(self.payload.len())
    }
}

/// One frame read from the reference subprocess transport.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum IncomingFrame {
    /// One response whose id must match the active request.
    Response(PluginRpcResponse),
    /// A process heartbeat that does not consume an RPC slot.
    Heartbeat,
}

/// Encodes and writes one request with the frozen protocol tag and exact body length.
pub(crate) fn write_request_frame<W: Write>(
    writer: &mut W,
    request: &PluginRpcRequest,
) -> Result<(), PluginHostError> {
    let mut body = Vec::with_capacity(request.encoded_size());
    body.push(REQUEST_KIND);
    body.extend_from_slice(&request.request_id.raw().to_le_bytes());
    body.push(capability_code(request.capability));
    body.push(u8::from(request.resource_id.is_some()));
    body.extend_from_slice(&request.resource_id.unwrap_or(0).to_le_bytes());
    write_payload_length(&mut body, request.payload.len())?;
    body.extend_from_slice(&request.payload);
    write_frame(writer, &body)
}

/// Encodes and writes one response with its explicit result status and item count.
pub(crate) fn write_response_frame<W: Write>(
    writer: &mut W,
    response: &PluginRpcResponse,
) -> Result<(), PluginHostError> {
    let mut body = Vec::with_capacity(response.encoded_size());
    body.push(RESPONSE_KIND);
    body.extend_from_slice(&response.request_id.raw().to_le_bytes());
    body.push(match response.status {
        PluginRpcStatus::Success => 0,
        PluginRpcStatus::Rejected => 1,
    });
    body.extend_from_slice(&response.item_count.to_le_bytes());
    write_payload_length(&mut body, response.payload.len())?;
    body.extend_from_slice(&response.payload);
    write_frame(writer, &body)
}

/// Reads a bounded request from the reference plugin's stdin stream.
pub(crate) fn read_request_frame<R: Read>(
    reader: &mut R,
) -> Result<Option<PluginRpcRequest>, PluginHostError> {
    let Some(body) = read_frame(reader)? else {
        return Ok(None);
    };
    let mut cursor = BodyCursor::new(&body);
    if cursor.byte()? != REQUEST_KIND {
        return Err(PluginHostError::ProtocolViolation);
    }
    let request_id = RequestId::new(cursor.u128()?);
    let capability = decode_capability(cursor.byte()?)?;
    let has_resource = cursor.byte()?;
    if has_resource > 1 {
        return Err(PluginHostError::ProtocolViolation);
    }
    let resource_id = cursor.u64()?;
    let payload_length = cursor.u32()? as usize;
    let payload = cursor.bytes(payload_length)?.to_vec();
    cursor.finish()?;
    Ok(Some(PluginRpcRequest {
        request_id,
        capability,
        resource_id: (has_resource == 1).then_some(resource_id),
        payload,
    }))
}

/// Reads a bounded response or heartbeat from the host's subprocess stream.
pub(crate) fn read_response_frame<R: Read>(
    reader: &mut R,
) -> Result<Option<IncomingFrame>, PluginHostError> {
    let Some(body) = read_frame(reader)? else {
        return Ok(None);
    };
    let mut cursor = BodyCursor::new(&body);
    match cursor.byte()? {
        HEARTBEAT_KIND => {
            cursor.finish()?;
            Ok(Some(IncomingFrame::Heartbeat))
        }
        RESPONSE_KIND => {
            let request_id = RequestId::new(cursor.u128()?);
            let status = match cursor.byte()? {
                0 => PluginRpcStatus::Success,
                1 => PluginRpcStatus::Rejected,
                _ => return Err(PluginHostError::ProtocolViolation),
            };
            let item_count = cursor.u32()?;
            let payload_length = cursor.u32()? as usize;
            let payload = cursor.bytes(payload_length)?.to_vec();
            cursor.finish()?;
            Ok(Some(IncomingFrame::Response(PluginRpcResponse {
                request_id,
                status,
                item_count,
                payload,
            })))
        }
        _ => Err(PluginHostError::ProtocolViolation),
    }
}

/// Computes the fixed request body plus opaque payload length.
fn request_body_size(payload_length: usize) -> usize {
    1 + 16 + 1 + 1 + 8 + 4 + payload_length
}

/// Computes the fixed response body plus opaque payload length.
fn response_body_size(payload_length: usize) -> usize {
    1 + 16 + 1 + 4 + 4 + payload_length
}

/// Writes a checked little-endian payload length into an RPC body.
fn write_payload_length(body: &mut Vec<u8>, length: usize) -> Result<(), PluginHostError> {
    let length = u32::try_from(length).map_err(|_| PluginHostError::ProtocolViolation)?;
    body.extend_from_slice(&length.to_le_bytes());
    Ok(())
}

/// Writes one protocol-tagged frame after enforcing the frozen single-RPC byte limit.
fn write_frame<W: Write>(writer: &mut W, body: &[u8]) -> Result<(), PluginHostError> {
    if body.len() > ExtensionQuotas::default().rpc_bytes {
        return Err(PluginHostError::ProtocolViolation);
    }
    let length = u32::try_from(body.len()).map_err(|_| PluginHostError::ProtocolViolation)?;
    writer
        .write_all(FRAME_TAG)
        .and_then(|()| writer.write_all(&length.to_le_bytes()))
        .and_then(|()| writer.write_all(body))
        .and_then(|()| writer.flush())
        .map_err(|_| PluginHostError::TransportClosed)
}

/// Reads one exact protocol tag and a body capped before allocation.
fn read_frame<R: Read>(reader: &mut R) -> Result<Option<Vec<u8>>, PluginHostError> {
    let mut first = [0_u8; 1];
    match reader.read(&mut first) {
        Ok(0) => return Ok(None),
        Ok(1) => {}
        Ok(_) => return Err(PluginHostError::ProtocolViolation),
        Err(_) => return Err(PluginHostError::TransportClosed),
    }
    if first[0] != FRAME_TAG[0] {
        return Err(PluginHostError::ProtocolViolation);
    }
    let mut tag_tail = vec![0_u8; FRAME_TAG.len() - 1];
    reader
        .read_exact(&mut tag_tail)
        .map_err(|_| PluginHostError::TransportClosed)?;
    if tag_tail.as_slice() != &FRAME_TAG[1..] {
        return Err(PluginHostError::ProtocolViolation);
    }
    let mut encoded_length = [0_u8; FRAME_LENGTH_BYTES];
    reader
        .read_exact(&mut encoded_length)
        .map_err(|_| PluginHostError::TransportClosed)?;
    let length = u32::from_le_bytes(encoded_length) as usize;
    if length > ExtensionQuotas::default().rpc_bytes {
        return Err(PluginHostError::ProtocolViolation);
    }
    let mut body = vec![0_u8; length];
    reader
        .read_exact(&mut body)
        .map_err(|_| PluginHostError::TransportClosed)?;
    Ok(Some(body))
}

/// Maps frozen capabilities to their stable protocol ordinal without a second enum.
fn capability_code(capability: GrantCapability) -> u8 {
    GrantCapability::ALL
        .iter()
        .position(|candidate| *candidate == capability)
        .map_or(u8::MAX, |index| index as u8)
}

/// Decodes a stable capability ordinal using the frozen service contract.
fn decode_capability(code: u8) -> Result<GrantCapability, PluginHostError> {
    GrantCapability::ALL
        .get(usize::from(code))
        .copied()
        .ok_or(PluginHostError::ProtocolViolation)
}

/// Reads little-endian fields from a complete bounded body without unchecked indexing.
struct BodyCursor<'a> {
    body: &'a [u8],
    offset: usize,
}

impl<'a> BodyCursor<'a> {
    /// Creates a cursor over one already quota-checked frame body.
    fn new(body: &'a [u8]) -> Self {
        Self { body, offset: 0 }
    }

    /// Reads one byte and advances the cursor.
    fn byte(&mut self) -> Result<u8, PluginHostError> {
        let bytes = self.bytes(1)?;
        bytes
            .first()
            .copied()
            .ok_or(PluginHostError::ProtocolViolation)
    }

    /// Reads a little-endian 32-bit field and advances the cursor.
    fn u32(&mut self) -> Result<u32, PluginHostError> {
        let bytes = self.bytes(4)?;
        let encoded: [u8; 4] = bytes
            .try_into()
            .map_err(|_| PluginHostError::ProtocolViolation)?;
        Ok(u32::from_le_bytes(encoded))
    }

    /// Reads a little-endian 64-bit field and advances the cursor.
    fn u64(&mut self) -> Result<u64, PluginHostError> {
        let bytes = self.bytes(8)?;
        let encoded: [u8; 8] = bytes
            .try_into()
            .map_err(|_| PluginHostError::ProtocolViolation)?;
        Ok(u64::from_le_bytes(encoded))
    }

    /// Reads a little-endian 128-bit field and advances the cursor.
    fn u128(&mut self) -> Result<u128, PluginHostError> {
        let bytes = self.bytes(16)?;
        let encoded: [u8; 16] = bytes
            .try_into()
            .map_err(|_| PluginHostError::ProtocolViolation)?;
        Ok(u128::from_le_bytes(encoded))
    }

    /// Takes an exact body slice and rejects length overflow or truncation.
    fn bytes(&mut self, length: usize) -> Result<&'a [u8], PluginHostError> {
        let end = self
            .offset
            .checked_add(length)
            .ok_or(PluginHostError::ProtocolViolation)?;
        let result = self
            .body
            .get(self.offset..end)
            .ok_or(PluginHostError::ProtocolViolation)?;
        self.offset = end;
        Ok(result)
    }

    /// Rejects trailing bytes so the decoded record has one canonical length.
    fn finish(self) -> Result<(), PluginHostError> {
        if self.offset == self.body.len() {
            Ok(())
        } else {
            Err(PluginHostError::ProtocolViolation)
        }
    }
}
