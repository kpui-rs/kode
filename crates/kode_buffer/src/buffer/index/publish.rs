// @author kongweiguang

//! Two-bit block publication state encoding.

/// Sets one block's two-bit publication state without disturbing adjacent entries.
pub(super) fn set_publish_state(bits: &mut [u8], index: usize, value: u8) {
    let byte = index / 4;
    let shift = (index % 4) * 2;
    bits[byte] = (bits[byte] & !(0b11 << shift)) | ((value & 0b11) << shift);
}
