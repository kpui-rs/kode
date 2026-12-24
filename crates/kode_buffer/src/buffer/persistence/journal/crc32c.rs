// @author kongweiguang
#![deny(unsafe_code)]

//! Dependency-free reflected Castagnoli CRC32C used by every KODEJ03 checksum.

const POLYNOMIAL: u32 = 0x82F6_3B78;
const TABLE: [u32; 256] = build_table();

/// Builds the reflected byte table at compile time so the runtime has no lazy init.
const fn build_table() -> [u32; 256] {
    let mut table = [0_u32; 256];
    let mut index = 0_usize;
    while index < 256 {
        let mut crc = index as u32;
        let mut bit = 0_u8;
        while bit < 8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ POLYNOMIAL
            } else {
                crc >> 1
            };
            bit += 1;
        }
        table[index] = crc;
        index += 1;
    }
    table
}

/// Streaming CRC32C hasher with the iSCSI init and final-xor conventions.
#[derive(Clone, Debug)]
pub(crate) struct Crc32c {
    state: u32,
}

impl Crc32c {
    /// Starts a hash with the all-ones internal state.
    pub(crate) const fn new() -> Self {
        Self { state: 0xFFFF_FFFF }
    }

    /// Folds one byte slice into the running hash.
    pub(crate) fn update(&mut self, bytes: &[u8]) {
        let mut crc = self.state;
        for &byte in bytes {
            let index = ((crc ^ u32::from(byte)) & 0xFF) as usize;
            crc = (crc >> 8) ^ TABLE[index];
        }
        self.state = crc;
    }

    /// Returns the finalized CRC after applying the all-ones final xor.
    pub(crate) const fn finalize(self) -> u32 {
        !self.state
    }
}

impl Default for Crc32c {
    fn default() -> Self {
        Self::new()
    }
}

/// Computes CRC32C over one contiguous slice.
pub(crate) fn crc32c(bytes: &[u8]) -> u32 {
    let mut hasher = Crc32c::new();
    hasher.update(bytes);
    hasher.finalize()
}
