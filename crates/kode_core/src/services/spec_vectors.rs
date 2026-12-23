// @author kongweiguang
#![deny(unsafe_code)]

//! Deterministic golden byte vectors for the frozen `SpecChunk v1` wire contract.

use super::spec_chunk::{
    SPEC_ACTION_RECORD_BYTES, SPEC_HEADER_BYTES, SPEC_NODE_RECORD_BYTES, SpecActionRecordV1,
    SpecChunkError, SpecChunkHeader, SpecNodeRecordV1, SpecValidationPolicy, ValidatedSpecChunk,
    validate_spec_chunk,
};

/// One golden invalid frame and the exact validator error it must produce.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvalidGoldenVector {
    /// Stable fixture name for downstream test reports.
    pub name: &'static str,
    /// Complete or intentionally truncated wire bytes.
    pub bytes: Vec<u8>,
    /// Exact expected rejection from the host validator.
    pub expected_error: SpecChunkError,
}

/// Returns the canonical valid chain whose records cover depths one through sixteen.
#[must_use]
pub fn valid_depth_16_vector() -> Vec<u8> {
    build_chain(16, true)
}

/// Returns deterministic negative fixtures for the KH-01 frozen rejection cases.
#[must_use]
pub fn invalid_vectors() -> Vec<InvalidGoldenVector> {
    let valid = valid_depth_16_vector();
    let mut invalid_flags_zero = valid.clone();
    write_u16(&mut invalid_flags_zero, 6, 0x0000);
    let mut invalid_flags_reserved = valid.clone();
    write_u16(&mut invalid_flags_reserved, 6, 0x0002);

    let short_header = SpecChunkHeader::full_snapshot(1, 1, 0, 1, 5, 0);
    let mut truncated = short_header.to_bytes().to_vec();
    truncated.extend_from_slice(b"hello");

    let mut empty_offset = valid.clone();
    let second_node = SPEC_HEADER_BYTES + SPEC_NODE_RECORD_BYTES;
    write_u32(&mut empty_offset, second_node + 16, 1);

    let forward_parent = build_frame(12, 10, &[node(1, u32::MAX), node(2, 2)], &[], b"");
    let duplicate_key = build_frame(
        12,
        10,
        &[node(1, u32::MAX), node(2, 0), node(2, 0)],
        &[],
        b"",
    );
    let deep_chain = build_chain(17, true);
    let mut invalid_primitive = valid;
    write_u16(&mut invalid_primitive, SPEC_HEADER_BYTES + 26, 6);

    vec![
        InvalidGoldenVector {
            name: "flags_zero",
            bytes: invalid_flags_zero,
            expected_error: SpecChunkError::InvalidFrameFlags,
        },
        InvalidGoldenVector {
            name: "flags_reserved_v2_delta",
            bytes: invalid_flags_reserved,
            expected_error: SpecChunkError::InvalidFrameFlags,
        },
        InvalidGoldenVector {
            name: "truncated_45_byte_frame",
            bytes: truncated,
            expected_error: SpecChunkError::ExactLengthMismatch,
        },
        InvalidGoldenVector {
            name: "empty_string_nonzero_offset",
            bytes: empty_offset,
            expected_error: SpecChunkError::EmptyStringOffset,
        },
        InvalidGoldenVector {
            name: "forward_parent_dag_edge",
            bytes: forward_parent,
            expected_error: SpecChunkError::InvalidParent,
        },
        InvalidGoldenVector {
            name: "duplicate_sibling_node_key",
            bytes: duplicate_key,
            expected_error: SpecChunkError::InvalidNodeKey,
        },
        InvalidGoldenVector {
            name: "depth_seventeen",
            bytes: deep_chain,
            expected_error: SpecChunkError::DepthExceeded,
        },
        InvalidGoldenVector {
            name: "primitive_kind_six",
            bytes: invalid_primitive,
            expected_error: SpecChunkError::InvalidPrimitiveKind,
        },
    ]
}

/// Validates the canonical fixture with the supplied host policy.
pub fn validate_golden_valid(
    policy: SpecValidationPolicy,
) -> Result<ValidatedSpecChunk, SpecChunkError> {
    validate_spec_chunk(&valid_depth_16_vector(), policy)
}

/// Builds a deterministic full snapshot with a single root-to-leaf chain.
fn build_chain(depth: usize, with_payloads: bool) -> Vec<u8> {
    let mut nodes = Vec::with_capacity(depth);
    for index in 0..depth {
        let root_payload = index == 0 && with_payloads;
        let mut record = node(
            index as u64 + 1,
            if index == 0 {
                u32::MAX
            } else {
                index as u32 - 1
            },
        );
        if root_payload {
            record.style_token = 7;
            record.str_len = 5;
            record.action_slot = 0;
            record.prim_kind = 2;
            record.width_q2 = 40;
            record.height_q2 = 24;
        }
        nodes.push(record);
    }
    let actions = if with_payloads {
        vec![SpecActionRecordV1 {
            local_action_id: 0x1122_3344,
            action_kind: 2,
            reserved: 0,
            payload: 0x0102_0304_0506_0708,
        }]
    } else {
        Vec::new()
    };
    build_frame(
        11,
        10,
        &nodes,
        &actions,
        if with_payloads { b"hello" } else { b"" },
    )
}

/// Encodes complete tables after writing their exact derived counts into the header.
fn build_frame(
    new_revision: u64,
    base_revision: u64,
    nodes: &[SpecNodeRecordV1],
    actions: &[SpecActionRecordV1],
    string_pool: &[u8],
) -> Vec<u8> {
    let header = SpecChunkHeader::full_snapshot(
        1,
        nodes.len() as u32,
        base_revision,
        new_revision,
        string_pool.len() as u32,
        actions.len() as u16,
    );
    let mut bytes = Vec::with_capacity(
        SPEC_HEADER_BYTES
            + nodes.len() * SPEC_NODE_RECORD_BYTES
            + actions.len() * SPEC_ACTION_RECORD_BYTES
            + string_pool.len(),
    );
    bytes.extend_from_slice(&header.to_bytes());
    for record in nodes {
        bytes.extend_from_slice(&record.to_bytes());
    }
    for record in actions {
        bytes.extend_from_slice(&record.to_bytes());
    }
    bytes.extend_from_slice(string_pool);
    bytes
}

/// Creates one node record with its fields in wire order.
fn node(node_key: u64, parent_index: u32) -> SpecNodeRecordV1 {
    SpecNodeRecordV1 {
        node_key,
        parent_index,
        style_token: 0,
        str_offset: 0,
        str_len: 0,
        action_slot: u16::MAX,
        prim_kind: 0,
        width_q2: 0,
        height_q2: 0,
    }
}

/// Writes one little-endian 16-bit value into a fixture at a fixed wire offset.
fn write_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

/// Writes one little-endian 32-bit value into a fixture at a fixed wire offset.
fn write_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::spec_chunk::{SPEC_FLAG_FULL_SNAPSHOT, SPEC_MAX_FRAME_BYTES};

    /// Confirms the frozen record lengths and total maximum frame arithmetic.
    #[test]
    fn wire_constants_and_maximum_length_match_docs() {
        assert_eq!(SPEC_HEADER_BYTES, 40);
        assert_eq!(SPEC_NODE_RECORD_BYTES, 32);
        assert_eq!(SPEC_ACTION_RECORD_BYTES, 16);
        assert_eq!(SPEC_FLAG_FULL_SNAPSHOT, 0x0001);
        assert_eq!(SPEC_MAX_FRAME_BYTES, 409_640);
        assert_eq!(
            SPEC_HEADER_BYTES
                + 4_096 * SPEC_NODE_RECORD_BYTES
                + 1_024 * SPEC_ACTION_RECORD_BYTES
                + 262_144,
            SPEC_MAX_FRAME_BYTES
        );
    }

    /// Confirms exact little-endian fields and offsets for each fixed record type.
    #[test]
    fn canonical_record_bytes_match_frozen_offsets() {
        let header = SpecChunkHeader::full_snapshot(9, 16, 10, 11, 5, 1).to_bytes();
        assert_eq!(&header[0..4], b"KPSP");
        assert_eq!(&header[4..8], &[1, 0, 1, 0]);
        assert_eq!(&header[8..16], &[9, 0, 0, 0, 16, 0, 0, 0]);
        assert_eq!(&header[16..24], &[10, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(&header[24..32], &[11, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(&header[32..40], &[5, 0, 0, 0, 1, 0, 0, 0]);

        let mut canonical_node = node(1, u32::MAX);
        canonical_node.style_token = 7;
        canonical_node.str_len = 5;
        canonical_node.action_slot = 0;
        canonical_node.prim_kind = 2;
        canonical_node.width_q2 = 40;
        canonical_node.height_q2 = 24;
        let node_bytes = canonical_node.to_bytes();
        assert_eq!(&node_bytes[0..8], &[1, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(&node_bytes[8..16], &[255, 255, 255, 255, 7, 0, 0, 0]);
        assert_eq!(&node_bytes[16..24], &[0, 0, 0, 0, 5, 0, 0, 0]);
        assert_eq!(&node_bytes[24..32], &[0, 0, 2, 0, 40, 0, 24, 0]);

        let action = SpecActionRecordV1 {
            local_action_id: 0x1122_3344,
            action_kind: 2,
            reserved: 0,
            payload: 0x0102_0304_0506_0708,
        }
        .to_bytes();
        assert_eq!(&action[0..8], &[68, 51, 34, 17, 2, 0, 0, 0]);
        assert_eq!(&action[8..16], &[8, 7, 6, 5, 4, 3, 2, 1]);
    }

    /// Confirms the deterministic valid vector covers every legal depth and carries text and action data.
    #[test]
    fn valid_vector_covers_depth_one_through_sixteen() {
        let bytes = valid_depth_16_vector();
        assert_eq!(bytes, valid_depth_16_vector());
        assert_eq!(bytes.len(), 40 + 16 * 32 + 16 + 5);
        let validation = SpecValidationPolicy::for_session(1, 10, u32::MAX, u32::MAX);
        let validated = validate_golden_valid(validation);
        assert!(matches!(validated, Ok(frame)
            if frame.string_pool() == "hello"
                && frame.actions().len() == 1
                && frame.depths() == (1_u8..=16).collect::<Vec<_>>().as_slice()));
    }

    /// Confirms each invalid golden frame is rejected with its frozen exact error.
    #[test]
    fn invalid_vectors_cover_flags_lengths_topology_strings_depth_and_primitives() {
        let vectors = invalid_vectors();
        assert_eq!(vectors.len(), 8);
        let validation = SpecValidationPolicy::for_session(1, 10, u32::MAX, u32::MAX);
        for vector in vectors {
            assert_eq!(
                validate_spec_chunk(&vector.bytes, validation),
                Err(vector.expected_error),
                "{}",
                vector.name
            );
        }
        assert_eq!(invalid_vectors()[2].bytes.len(), 45);
    }

    /// Confirms frames cannot cross plugin generations or skip a committed base revision.
    #[test]
    fn session_generation_and_revision_are_bound() {
        let bytes = valid_depth_16_vector();
        let stale_generation = SpecValidationPolicy::for_session(2, 10, u32::MAX, u32::MAX);
        let stale_revision = SpecValidationPolicy::for_session(1, 9, u32::MAX, u32::MAX);
        assert_eq!(
            validate_spec_chunk(&bytes, stale_generation).map(|_| ()),
            Err(SpecChunkError::GenerationMismatch)
        );
        assert_eq!(
            validate_spec_chunk(&bytes, stale_revision).map(|_| ()),
            Err(SpecChunkError::RevisionMismatch)
        );
    }

    /// Confirms a style policy rejection occurs before a frame becomes trusted.
    #[test]
    fn host_policy_caps_style_tokens() {
        let policy = SpecValidationPolicy::for_session(1, 10, 6, u32::MAX);
        assert_eq!(
            validate_golden_valid(policy).map(|_| ()),
            Err(SpecChunkError::StyleTokenExceeded)
        );
    }
}
