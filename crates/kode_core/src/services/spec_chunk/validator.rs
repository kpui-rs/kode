// @author kongweiguang
#![deny(unsafe_code)]

//! Strict validation for complete untrusted `SpecChunk v1` byte frames.

use std::collections::BTreeSet;

use super::*;

/// Validates a complete frame before returning a privately constructed trusted token.
pub fn validate_spec_chunk(
    bytes: &[u8],
    policy: SpecValidationPolicy,
) -> Result<ValidatedSpecChunk, SpecChunkError> {
    if bytes.len() < SPEC_HEADER_BYTES {
        return Err(SpecChunkError::ExactLengthMismatch);
    }
    if &bytes[0..4] != b"KPSP" {
        return Err(SpecChunkError::InvalidMagic);
    }
    let header = decode_header(bytes);
    validate_header(header)?;
    if expected_frame_length(header)? != bytes.len() {
        return Err(SpecChunkError::ExactLengthMismatch);
    }
    validate_session_binding(header, policy)?;
    let mut cursor = SPEC_HEADER_BYTES;
    let nodes = decode_nodes(bytes, &mut cursor, header.node_count)?;
    let actions = decode_actions(bytes, &mut cursor, header.action_count, policy)?;
    let string_pool = std::str::from_utf8(&bytes[cursor..])
        .map_err(|_| SpecChunkError::InvalidUtf8)?
        .to_owned();
    let depths = validate_nodes(&nodes, header.action_count, &string_pool, policy)?;
    Ok(ValidatedSpecChunk {
        header,
        nodes,
        actions,
        string_pool,
        depths,
    })
}

/// Requires the frame to belong to the active generation and committed revision.
fn validate_session_binding(
    header: SpecChunkHeader,
    policy: SpecValidationPolicy,
) -> Result<(), SpecChunkError> {
    if header.plugin_generation != policy.expected_plugin_generation {
        return Err(SpecChunkError::GenerationMismatch);
    }
    if header.base_revision != policy.committed_revision {
        return Err(SpecChunkError::RevisionMismatch);
    }
    Ok(())
}

/// Computes the exact frame length after header count limits have been checked.
fn expected_frame_length(header: SpecChunkHeader) -> Result<usize, SpecChunkError> {
    SPEC_HEADER_BYTES
        .checked_add(header.node_count as usize * SPEC_NODE_RECORD_BYTES)
        .and_then(|size| size.checked_add(header.action_count as usize * SPEC_ACTION_RECORD_BYTES))
        .and_then(|size| size.checked_add(header.string_bytes as usize))
        .filter(|size| *size <= SPEC_MAX_FRAME_BYTES)
        .ok_or(SpecChunkError::ExactLengthMismatch)
}

/// Decodes the declared node records and advances the frame cursor.
fn decode_nodes(
    bytes: &[u8],
    cursor: &mut usize,
    count: u32,
) -> Result<Vec<SpecNodeRecordV1>, SpecChunkError> {
    let mut nodes = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let end = cursor
            .checked_add(SPEC_NODE_RECORD_BYTES)
            .ok_or(SpecChunkError::ExactLengthMismatch)?;
        nodes.push(decode_node(&bytes[*cursor..end]));
        *cursor = end;
    }
    Ok(nodes)
}

/// Decodes the declared action records and checks their reserved and policy fields.
fn decode_actions(
    bytes: &[u8],
    cursor: &mut usize,
    count: u16,
    policy: SpecValidationPolicy,
) -> Result<Vec<SpecActionRecordV1>, SpecChunkError> {
    let mut actions = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let end = cursor
            .checked_add(SPEC_ACTION_RECORD_BYTES)
            .ok_or(SpecChunkError::ExactLengthMismatch)?;
        let action = decode_action(&bytes[*cursor..end]);
        if action.reserved != 0 {
            return Err(SpecChunkError::ReservedNonZero);
        }
        if action.action_kind >= 32
            || policy.allowed_action_kinds_mask & (1_u32 << action.action_kind) == 0
        {
            return Err(SpecChunkError::InvalidActionKind);
        }
        actions.push(action);
        *cursor = end;
    }
    Ok(actions)
}

/// Validates node identities, topology, policy bounds, and UTF-8 references.
fn validate_nodes(
    nodes: &[SpecNodeRecordV1],
    action_count: u16,
    string_pool: &str,
    policy: SpecValidationPolicy,
) -> Result<Vec<u8>, SpecChunkError> {
    let mut depths: Vec<u8> = Vec::with_capacity(nodes.len());
    let mut sibling_keys = BTreeSet::new();
    for (index, node) in nodes.iter().enumerate() {
        let depth = validate_node(
            index,
            node,
            &depths,
            &mut sibling_keys,
            action_count,
            string_pool,
            policy,
        )?;
        depths.push(depth);
    }
    Ok(depths)
}

/// Validates one node and computes its depth from an already validated parent.
fn validate_node(
    index: usize,
    node: &SpecNodeRecordV1,
    depths: &[u8],
    sibling_keys: &mut BTreeSet<(u32, u64)>,
    action_count: u16,
    string_pool: &str,
    policy: SpecValidationPolicy,
) -> Result<u8, SpecChunkError> {
    if node.node_key == 0 || !sibling_keys.insert((node.parent_index, node.node_key)) {
        return Err(SpecChunkError::InvalidNodeKey);
    }
    let depth = node_depth(index, node.parent_index, depths)?;
    if usize::from(depth) > SPEC_MAX_DEPTH {
        return Err(SpecChunkError::DepthExceeded);
    }
    if node.style_token > policy.max_style_token {
        return Err(SpecChunkError::StyleTokenExceeded);
    }
    if node.prim_kind > 5 {
        return Err(SpecChunkError::InvalidPrimitiveKind);
    }
    if node.action_slot != u16::MAX && node.action_slot >= action_count {
        return Err(SpecChunkError::InvalidActionSlot);
    }
    validate_string_reference(node, string_pool)?;
    Ok(depth)
}

/// Requires the root sentinel or an earlier parent and computes depth from that parent.
fn node_depth(index: usize, parent_index: u32, depths: &[u8]) -> Result<u8, SpecChunkError> {
    if index == 0 {
        return if parent_index == u32::MAX {
            Ok(1)
        } else {
            Err(SpecChunkError::InvalidParent)
        };
    }
    let parent = parent_index as usize;
    if parent >= index {
        return Err(SpecChunkError::InvalidParent);
    }
    Ok(depths[parent].saturating_add(1))
}

/// Checks empty-string offsets and nonempty UTF-8 slice boundaries.
fn validate_string_reference(
    node: &SpecNodeRecordV1,
    string_pool: &str,
) -> Result<(), SpecChunkError> {
    if node.str_len == 0 {
        return if node.str_offset == 0 {
            Ok(())
        } else {
            Err(SpecChunkError::EmptyStringOffset)
        };
    }
    let start = node.str_offset as usize;
    let end = start
        .checked_add(node.str_len as usize)
        .ok_or(SpecChunkError::InvalidStringRange)?;
    if end > string_pool.len()
        || !string_pool.is_char_boundary(start)
        || !string_pool.is_char_boundary(end)
    {
        return Err(SpecChunkError::InvalidStringRange);
    }
    Ok(())
}

/// Reads fixed header fields from an already length-checked byte slice.
fn decode_header(bytes: &[u8]) -> SpecChunkHeader {
    SpecChunkHeader {
        version: read_u16(bytes, 4),
        flags: read_u16(bytes, 6),
        plugin_generation: read_u32(bytes, 8),
        node_count: read_u32(bytes, 12),
        base_revision: read_u64(bytes, 16),
        new_revision: read_u64(bytes, 24),
        string_bytes: read_u32(bytes, 32),
        action_count: read_u16(bytes, 36),
        reserved: read_u16(bytes, 38),
    }
}

/// Checks all fixed header invariants before allocating record tables.
fn validate_header(header: SpecChunkHeader) -> Result<(), SpecChunkError> {
    if header.version != 1 {
        return Err(SpecChunkError::UnsupportedVersion);
    }
    if header.flags != SPEC_FLAG_FULL_SNAPSHOT {
        return Err(SpecChunkError::InvalidFrameFlags);
    }
    if header.plugin_generation == 0 {
        return Err(SpecChunkError::InvalidGeneration);
    }
    if header.node_count == 0 {
        return Err(SpecChunkError::EmptyNodeTable);
    }
    if header.node_count as usize > SPEC_MAX_NODES {
        return Err(SpecChunkError::NodeLimitExceeded);
    }
    if header.action_count as usize > SPEC_MAX_ACTIONS {
        return Err(SpecChunkError::ActionLimitExceeded);
    }
    if header.string_bytes as usize > SPEC_MAX_STRING_BYTES {
        return Err(SpecChunkError::StringPoolLimitExceeded);
    }
    if header.reserved != 0 {
        return Err(SpecChunkError::ReservedNonZero);
    }
    if header.new_revision <= header.base_revision {
        return Err(SpecChunkError::InvalidRevision);
    }
    Ok(())
}

/// Decodes one fixed node record from its exact-size byte slice.
fn decode_node(bytes: &[u8]) -> SpecNodeRecordV1 {
    SpecNodeRecordV1 {
        node_key: read_u64(bytes, 0),
        parent_index: read_u32(bytes, 8),
        style_token: read_u32(bytes, 12),
        str_offset: read_u32(bytes, 16),
        str_len: read_u32(bytes, 20),
        action_slot: read_u16(bytes, 24),
        prim_kind: read_u16(bytes, 26),
        width_q2: read_u16(bytes, 28),
        height_q2: read_u16(bytes, 30),
    }
}

/// Decodes one fixed action record from its exact-size byte slice.
fn decode_action(bytes: &[u8]) -> SpecActionRecordV1 {
    SpecActionRecordV1 {
        local_action_id: read_u32(bytes, 0),
        action_kind: read_u16(bytes, 4),
        reserved: read_u16(bytes, 6),
        payload: read_u64(bytes, 8),
    }
}

/// Reads a little-endian 16-bit integer from a fixed validated offset.
fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

/// Reads a little-endian 32-bit integer from a fixed validated offset.
fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

/// Reads a little-endian 64-bit integer from a fixed validated offset.
fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
        bytes[offset + 4],
        bytes[offset + 5],
        bytes[offset + 6],
        bytes[offset + 7],
    ])
}
