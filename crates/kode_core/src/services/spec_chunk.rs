// @author kongweiguang
#![deny(unsafe_code)]

//! Portable `SpecChunk v1` little-endian wire records and strict host validation.

/// Encoded header size in bytes.
pub const SPEC_HEADER_BYTES: usize = 40;
/// Encoded node record size in bytes.
pub const SPEC_NODE_RECORD_BYTES: usize = 32;
/// Encoded action record size in bytes.
pub const SPEC_ACTION_RECORD_BYTES: usize = 16;
/// The only legal `SpecChunk v1` frame flag.
pub const SPEC_FLAG_FULL_SNAPSHOT: u16 = 0x0001;
/// Reserved for a future protocol version and forbidden in v1.
pub const SPEC_FLAG_RESERVED_V2_DELTA: u16 = 0x0002;
/// Maximum string pool size in bytes.
pub const SPEC_MAX_STRING_BYTES: usize = 262_144;
/// Maximum node count in one frame.
pub const SPEC_MAX_NODES: usize = 4_096;
/// Maximum action count in one frame.
pub const SPEC_MAX_ACTIONS: usize = 1_024;
/// Maximum computed root-based node depth.
pub const SPEC_MAX_DEPTH: usize = 16;
/// Maximum legal encoded frame size in bytes.
pub const SPEC_MAX_FRAME_BYTES: usize = 409_640;

/// Decoded v1 frame header; `to_bytes` always uses the frozen 40-byte layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpecChunkHeader {
    /// Protocol version, currently one.
    pub version: u16,
    /// Frame flags; v1 accepts only `SPEC_FLAG_FULL_SNAPSHOT`.
    pub flags: u16,
    /// Nonzero plugin runtime generation.
    pub plugin_generation: u32,
    /// Number of node records following the header.
    pub node_count: u32,
    /// Previously committed revision.
    pub base_revision: u64,
    /// Strictly newer target revision.
    pub new_revision: u64,
    /// Number of UTF-8 string bytes after fixed records.
    pub string_bytes: u32,
    /// Number of action records.
    pub action_count: u16,
    /// Reserved field, required to be zero.
    pub reserved: u16,
}

impl SpecChunkHeader {
    /// Creates a canonical full-snapshot header for the supplied table lengths.
    #[must_use]
    pub const fn full_snapshot(
        plugin_generation: u32,
        node_count: u32,
        base_revision: u64,
        new_revision: u64,
        string_bytes: u32,
        action_count: u16,
    ) -> Self {
        Self {
            version: 1,
            flags: SPEC_FLAG_FULL_SNAPSHOT,
            plugin_generation,
            node_count,
            base_revision,
            new_revision,
            string_bytes,
            action_count,
            reserved: 0,
        }
    }

    /// Encodes the exact canonical header layout in little-endian byte order.
    #[must_use]
    pub fn to_bytes(self) -> [u8; SPEC_HEADER_BYTES] {
        let mut bytes = [0_u8; SPEC_HEADER_BYTES];
        bytes[0..4].copy_from_slice(b"KPSP");
        bytes[4..6].copy_from_slice(&self.version.to_le_bytes());
        bytes[6..8].copy_from_slice(&self.flags.to_le_bytes());
        bytes[8..12].copy_from_slice(&self.plugin_generation.to_le_bytes());
        bytes[12..16].copy_from_slice(&self.node_count.to_le_bytes());
        bytes[16..24].copy_from_slice(&self.base_revision.to_le_bytes());
        bytes[24..32].copy_from_slice(&self.new_revision.to_le_bytes());
        bytes[32..36].copy_from_slice(&self.string_bytes.to_le_bytes());
        bytes[36..38].copy_from_slice(&self.action_count.to_le_bytes());
        bytes[38..40].copy_from_slice(&self.reserved.to_le_bytes());
        bytes
    }
}

/// Fixed 32-byte v1 node record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpecNodeRecordV1 {
    /// Nonzero stable key unique among siblings.
    pub node_key: u64,
    /// Root sentinel or an earlier node record index.
    pub parent_index: u32,
    /// Host-controlled style token slot.
    pub style_token: u32,
    /// String pool byte offset, zero when `str_len` is zero.
    pub str_offset: u32,
    /// String pool byte length.
    pub str_len: u32,
    /// Action index or `u16::MAX` when unbound.
    pub action_slot: u16,
    /// Safe primitive kind in `0..=5`.
    pub prim_kind: u16,
    /// Width in quarter logical pixels.
    pub width_q2: u16,
    /// Height in quarter logical pixels.
    pub height_q2: u16,
}

impl SpecNodeRecordV1 {
    /// Encodes a node in the frozen field order and little-endian representation.
    #[must_use]
    pub fn to_bytes(self) -> [u8; SPEC_NODE_RECORD_BYTES] {
        let mut bytes = [0_u8; SPEC_NODE_RECORD_BYTES];
        bytes[0..8].copy_from_slice(&self.node_key.to_le_bytes());
        bytes[8..12].copy_from_slice(&self.parent_index.to_le_bytes());
        bytes[12..16].copy_from_slice(&self.style_token.to_le_bytes());
        bytes[16..20].copy_from_slice(&self.str_offset.to_le_bytes());
        bytes[20..24].copy_from_slice(&self.str_len.to_le_bytes());
        bytes[24..26].copy_from_slice(&self.action_slot.to_le_bytes());
        bytes[26..28].copy_from_slice(&self.prim_kind.to_le_bytes());
        bytes[28..30].copy_from_slice(&self.width_q2.to_le_bytes());
        bytes[30..32].copy_from_slice(&self.height_q2.to_le_bytes());
        bytes
    }
}

/// Fixed 16-byte v1 action record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpecActionRecordV1 {
    /// Plugin-local action identifier.
    pub local_action_id: u32,
    /// Host capability action kind.
    pub action_kind: u16,
    /// Reserved field, required to be zero.
    pub reserved: u16,
    /// Inline scalar payload.
    pub payload: u64,
}

impl SpecActionRecordV1 {
    /// Encodes an action in the frozen field order and little-endian representation.
    #[must_use]
    pub fn to_bytes(self) -> [u8; SPEC_ACTION_RECORD_BYTES] {
        let mut bytes = [0_u8; SPEC_ACTION_RECORD_BYTES];
        bytes[0..4].copy_from_slice(&self.local_action_id.to_le_bytes());
        bytes[4..6].copy_from_slice(&self.action_kind.to_le_bytes());
        bytes[6..8].copy_from_slice(&self.reserved.to_le_bytes());
        bytes[8..16].copy_from_slice(&self.payload.to_le_bytes());
        bytes
    }
}

/// Structural or policy failure detected in an untrusted frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpecChunkError {
    /// The `KPSP` magic bytes do not match.
    InvalidMagic,
    /// The frame version is not one.
    UnsupportedVersion,
    /// Frame flags differ from the sole v1 full-snapshot value.
    InvalidFrameFlags,
    /// Plugin generation is zero.
    InvalidGeneration,
    /// Plugin generation differs from the active session generation.
    GenerationMismatch,
    /// Base revision differs from the active session's committed revision.
    RevisionMismatch,
    /// Node count is zero.
    EmptyNodeTable,
    /// Node count exceeds the v1 limit.
    NodeLimitExceeded,
    /// Action count exceeds the v1 limit.
    ActionLimitExceeded,
    /// String pool exceeds the v1 limit.
    StringPoolLimitExceeded,
    /// A reserved header or record field is nonzero.
    ReservedNonZero,
    /// Encoded bytes do not match the exact declared table lengths.
    ExactLengthMismatch,
    /// Revision does not advance strictly beyond its base.
    InvalidRevision,
    /// String pool bytes are not valid UTF-8.
    InvalidUtf8,
    /// A node string range is outside the pool or splits a UTF-8 scalar.
    InvalidStringRange,
    /// An empty string reference has a nonzero offset.
    EmptyStringOffset,
    /// A node parent does not satisfy the single-root forward-order rule.
    InvalidParent,
    /// A node key is zero or repeats among siblings.
    InvalidNodeKey,
    /// Computed node depth exceeds sixteen.
    DepthExceeded,
    /// A style token exceeds the host policy limit.
    StyleTokenExceeded,
    /// A node action slot is outside the declared action table.
    InvalidActionSlot,
    /// A primitive kind is outside the safe `0..=5` set.
    InvalidPrimitiveKind,
    /// An action kind is outside the mask or is not granted by host policy.
    InvalidActionKind,
}

/// Host-controlled style, action, and active-session limits for frame validation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpecValidationPolicy {
    expected_plugin_generation: u32,
    committed_revision: u64,
    max_style_token: u32,
    allowed_action_kinds_mask: u32,
}

impl SpecValidationPolicy {
    /// Binds validation to one session generation and its current committed revision.
    #[must_use]
    pub const fn for_session(
        expected_plugin_generation: u32,
        committed_revision: u64,
        max_style_token: u32,
        allowed_action_kinds_mask: u32,
    ) -> Self {
        Self {
            expected_plugin_generation,
            committed_revision,
            max_style_token,
            allowed_action_kinds_mask,
        }
    }

    /// Returns the generation that every accepted frame must carry.
    #[must_use]
    pub const fn expected_plugin_generation(self) -> u32 {
        self.expected_plugin_generation
    }

    /// Returns the exact committed revision required as the frame base.
    #[must_use]
    pub const fn committed_revision(self) -> u64 {
        self.committed_revision
    }

    /// Returns the highest style token accepted by the host.
    #[must_use]
    pub const fn max_style_token(self) -> u32 {
        self.max_style_token
    }

    /// Returns the action-kind capability mask applied at validation time.
    #[must_use]
    pub const fn allowed_action_kinds_mask(self) -> u32 {
        self.allowed_action_kinds_mask
    }
}

/// Fully validated frame parts; construction is private to the validator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedSpecChunk {
    header: SpecChunkHeader,
    nodes: Vec<SpecNodeRecordV1>,
    actions: Vec<SpecActionRecordV1>,
    string_pool: String,
    depths: Vec<u8>,
}

impl ValidatedSpecChunk {
    /// Returns the validated frame header.
    #[must_use]
    pub const fn header(&self) -> &SpecChunkHeader {
        &self.header
    }

    /// Returns validated nodes in wire order.
    #[must_use]
    pub fn nodes(&self) -> &[SpecNodeRecordV1] {
        &self.nodes
    }

    /// Returns validated action records in wire order.
    #[must_use]
    pub fn actions(&self) -> &[SpecActionRecordV1] {
        &self.actions
    }

    /// Returns the validated UTF-8 string pool.
    #[must_use]
    pub fn string_pool(&self) -> &str {
        &self.string_pool
    }

    /// Returns computed root-based node depths, where the root has depth one.
    #[must_use]
    pub fn depths(&self) -> &[u8] {
        &self.depths
    }
}

// Validation lives separately so the wire record definitions stay under the file-size cap.
mod validator;
pub use validator::validate_spec_chunk;
