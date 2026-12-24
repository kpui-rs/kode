// @author kongweiguang
#![deny(unsafe_code)]

//! Strict versioned manifest and intent wire encoding with atomic publication.

use std::fs;
use std::io::{self, Read};
use std::path::Path;

use crate::buffer::mmap_paged::{FNV_OFFSET, FileFingerprint, fnv1a_update};
use crate::{DocumentRevision, HistoryStateId};

use super::super::recovery_id::RecoveryId;
use super::{
    ContentDigest, DiscardIntent, RecoveryManifest, SaveIntent, SaveOperationId, WalGeneration,
};

const MAGIC: &[u8; 8] = b"KODEM01\0";
const VERSION: u16 = 1;
const HEADER_BYTES: usize = 24;
const MAX_PAYLOAD_BYTES: usize = 64 * 1024;
/// Reads and validates one manifest, returning `None` only for a missing file.
pub(crate) fn read_manifest(path: &Path) -> io::Result<Option<RecoveryManifest>> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    file.take((HEADER_BYTES + MAX_PAYLOAD_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > HEADER_BYTES + MAX_PAYLOAD_BYTES {
        return Err(invalid("manifest exceeds the fixed size ceiling"));
    }
    decode_manifest(&bytes).map(Some)
}
pub(super) fn encode_manifest(manifest: &RecoveryManifest) -> io::Result<Vec<u8>> {
    validate_manifest(manifest)?;
    let mut payload = Encoder::default();
    payload.bytes(manifest.recovery_id.as_bytes());
    payload.u64(manifest.active_generation.raw());
    payload.fingerprint(manifest.baseline);
    payload.u64(manifest.saved_rev.raw());
    payload.u64(manifest.saved_history_state.raw());
    payload.digest(manifest.saved_digest);
    payload.optional_intent(manifest.pending_save.as_ref(), true)?;
    payload.optional_intent(manifest.discard.as_ref(), false)?;
    payload.optional_intent(manifest.previous_save.as_ref(), true)?;
    payload.quarantined_generations(&manifest.quarantined_generations)?;
    if payload.bytes.len() > MAX_PAYLOAD_BYTES {
        return Err(invalid("manifest payload exceeds the fixed size ceiling"));
    }
    let payload_len =
        u32::try_from(payload.bytes.len()).map_err(|_| invalid("manifest payload exceeds u32"))?;
    let mut output = Vec::with_capacity(HEADER_BYTES + payload.bytes.len());
    output.extend_from_slice(MAGIC);
    output.extend_from_slice(&VERSION.to_le_bytes());
    output.extend_from_slice(&0_u16.to_le_bytes());
    output.extend_from_slice(&payload_len.to_le_bytes());
    let mut checksum = fnv1a_update(FNV_OFFSET, &output);
    checksum = fnv1a_update(checksum, &payload.bytes);
    output.extend_from_slice(&checksum.to_le_bytes());
    output.extend_from_slice(&payload.bytes);
    Ok(output)
}
fn decode_manifest(bytes: &[u8]) -> io::Result<RecoveryManifest> {
    if bytes.len() < HEADER_BYTES || bytes.get(..8) != Some(MAGIC.as_slice()) {
        return Err(invalid("invalid recovery manifest header"));
    }
    if read_u16(bytes, 8)? != VERSION || read_u16(bytes, 10)? != 0 {
        return Err(invalid("unsupported recovery manifest version or flags"));
    }
    let payload_len = usize::try_from(read_u32(bytes, 12)?)
        .map_err(|_| invalid("manifest length exceeds address space"))?;
    if payload_len > MAX_PAYLOAD_BYTES || bytes.len() != HEADER_BYTES + payload_len {
        return Err(invalid("manifest payload length mismatch"));
    }
    let mut checksum = fnv1a_update(FNV_OFFSET, &bytes[..16]);
    checksum = fnv1a_update(checksum, &bytes[HEADER_BYTES..]);
    if checksum != read_u64(bytes, 16)? {
        return Err(invalid("manifest checksum mismatch"));
    }
    let mut input = Decoder::new(&bytes[HEADER_BYTES..]);
    let recovery_id = RecoveryId::from_bytes(input.array()?);
    let active_generation = WalGeneration::new(input.u64()?);
    if active_generation.raw() == 0 {
        return Err(invalid("manifest generation zero is reserved"));
    }
    let baseline = input.fingerprint()?;
    let saved_rev = DocumentRevision::new(input.u64()?);
    let saved_history_state = HistoryStateId::new(input.u64()?);
    let saved_digest = input.digest()?;
    let pending_save = match input.optional_intent(true)? {
        Some(Intent::Save(intent)) => Some(intent),
        Some(Intent::Discard(_)) => return Err(invalid("discard intent in save slot")),
        None => None,
    };
    let discard = match input.optional_intent(false)? {
        Some(Intent::Discard(intent)) => Some(intent),
        Some(Intent::Save(_)) => return Err(invalid("save intent in discard slot")),
        None => None,
    };
    let (previous_save, quarantined_generations) = if input.is_empty() {
        (None, Vec::new())
    } else {
        let previous_save = match input.optional_intent(true)? {
            Some(Intent::Save(intent)) => Some(intent),
            Some(Intent::Discard(_)) => {
                return Err(invalid("discard intent in previous save slot"));
            }
            None => None,
        };
        let quarantined_generations = if input.is_empty() {
            Vec::new()
        } else {
            input.quarantined_generations()?
        };
        (previous_save, quarantined_generations)
    };
    input.finish()?;
    let manifest = RecoveryManifest {
        recovery_id,
        active_generation,
        baseline,
        saved_rev,
        saved_history_state,
        saved_digest,
        pending_save,
        previous_save,
        quarantined_generations,
        discard,
    };
    validate_manifest(&manifest)?;
    Ok(manifest)
}
fn validate_manifest(manifest: &RecoveryManifest) -> io::Result<()> {
    if manifest.active_generation.raw() == 0 || manifest.saved_history_state.raw() == 0 {
        return Err(invalid("manifest contains a reserved zero identity"));
    }
    if let Some(intent) = manifest.pending_save()
        && (intent.recovery_id() != manifest.recovery_id()
            || intent.old_generation() != manifest.active_generation()
            || intent.save_operation_id().raw() == 0
            || intent.saved_history_state().raw() == 0)
    {
        return Err(invalid("save intent does not match its manifest"));
    }
    if let Some(intent) = manifest.discard()
        && (intent.recovery_id() != manifest.recovery_id()
            || intent.generation() != manifest.active_generation()
            || intent.save_operation_id().raw() == 0
            || intent.saved_history_state().raw() == 0)
    {
        return Err(invalid("discard intent does not match its manifest"));
    }
    if let Some(intent) = manifest.previous_save()
        && (intent.recovery_id() != manifest.recovery_id()
            || intent.old_generation() >= manifest.active_generation()
            || intent.save_operation_id().raw() == 0)
    {
        return Err(invalid("previous save lineage does not match its manifest"));
    }
    if manifest.quarantined_generations.len() > super::MAX_QUARANTINED_GENERATIONS {
        return Err(invalid("quarantined generation list exceeds the ceiling"));
    }
    if manifest
        .quarantined_generations
        .contains(&manifest.active_generation().raw())
    {
        return Err(invalid("active generation cannot be quarantined"));
    }
    Ok(())
}
/// Encodes one save intent for either a manifest or a KODEJ03 intent frame.
pub(crate) fn encode_save_intent(intent: &SaveIntent) -> Vec<u8> {
    let mut output = Encoder::default();
    output.bytes(intent.recovery_id.as_bytes());
    output.u64(intent.operation.raw());
    output.fingerprint(intent.old_baseline);
    output.u64(intent.saved_rev.raw());
    output.u64(intent.saved_history_state.raw());
    output.digest(Some(intent.expected_digest));
    output.fingerprint(intent.expected_identity);
    output.u64(intent.old_generation.raw());
    output.bytes
}
/// Decodes one complete save intent and rejects trailing bytes.
pub(crate) fn decode_save_intent(bytes: &[u8]) -> io::Result<SaveIntent> {
    let mut input = Decoder::new(bytes);
    let recovery_id = RecoveryId::from_bytes(input.array()?);
    let operation = SaveOperationId::new(input.u64()?);
    if operation.raw() == 0 {
        return Err(invalid("save operation zero is reserved"));
    }
    let old_baseline = input.fingerprint()?;
    let saved_rev = DocumentRevision::new(input.u64()?);
    let saved_history_state = HistoryStateId::new(input.u64()?);
    if saved_history_state.raw() == 0 {
        return Err(invalid("history state zero is reserved"));
    }
    let expected_digest = input
        .digest()?
        .ok_or_else(|| invalid("save intent has no digest"))?;
    let expected_identity = input.fingerprint()?;
    let old_generation = WalGeneration::new(input.u64()?);
    if old_generation.raw() == 0 {
        return Err(invalid("save intent generation zero is reserved"));
    }
    input.finish()?;
    Ok(SaveIntent {
        recovery_id,
        operation,
        old_baseline,
        saved_rev,
        saved_history_state,
        expected_digest,
        expected_identity,
        old_generation,
    })
}
/// Encodes one explicit-discard barrier for manifest and journal storage.
pub(crate) fn encode_discard_intent(intent: &DiscardIntent) -> Vec<u8> {
    let mut output = Encoder::default();
    output.bytes(intent.recovery_id.as_bytes());
    output.u64(intent.operation.raw());
    output.u64(intent.generation.raw());
    output.u64(intent.saved_rev.raw());
    output.u64(intent.saved_history_state.raw());
    output.bytes
}

/// Decodes one complete explicit-discard barrier.
pub(crate) fn decode_discard_intent(bytes: &[u8]) -> io::Result<DiscardIntent> {
    let mut input = Decoder::new(bytes);
    let recovery_id = RecoveryId::from_bytes(input.array()?);
    let operation = SaveOperationId::new(input.u64()?);
    if operation.raw() == 0 {
        return Err(invalid("discard operation zero is reserved"));
    }
    let generation = WalGeneration::new(input.u64()?);
    if generation.raw() == 0 {
        return Err(invalid("discard intent generation zero is reserved"));
    }
    let saved_rev = DocumentRevision::new(input.u64()?);
    let saved_history_state = HistoryStateId::new(input.u64()?);
    if saved_history_state.raw() == 0 {
        return Err(invalid("history state zero is reserved"));
    }
    input.finish()?;
    Ok(DiscardIntent {
        recovery_id,
        operation,
        generation,
        saved_rev,
        saved_history_state,
    })
}

#[derive(Default)]
struct Encoder {
    bytes: Vec<u8>,
}

impl Encoder {
    fn u64(&mut self, value: u64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn bytes(&mut self, value: &[u8]) {
        self.bytes.extend_from_slice(value);
    }

    fn fingerprint(&mut self, value: Option<FileFingerprint>) {
        self.bytes.push(u8::from(value.is_some()));
        if let Some(value) = value {
            self.u64(value.volume_serial);
            self.u64(value.file_index);
            self.u64(value.file_size);
            self.u64(value.last_write_time);
        }
    }

    fn digest(&mut self, value: Option<ContentDigest>) {
        self.bytes.push(u8::from(value.is_some()));
        if let Some(value) = value {
            self.u64(value.hash());
            self.u64(value.length());
        }
    }

    fn quarantined_generations(&mut self, values: &[u64]) -> io::Result<()> {
        let count = u8::try_from(values.len())
            .map_err(|_| invalid("quarantined generation list exceeds u8"))?;
        self.bytes.push(count);
        for value in values {
            self.u64(*value);
        }
        Ok(())
    }

    fn optional_intent<T>(&mut self, value: Option<&T>, save: bool) -> io::Result<()>
    where
        T: IntentEncoding,
    {
        self.bytes.push(u8::from(value.is_some()));
        if let Some(value) = value {
            let encoded = value.encode_intent(save)?;
            let length =
                u32::try_from(encoded.len()).map_err(|_| invalid("intent payload exceeds u32"))?;
            self.bytes.extend_from_slice(&length.to_le_bytes());
            self.bytes.extend_from_slice(&encoded);
        }
        Ok(())
    }
}

trait IntentEncoding {
    fn encode_intent(&self, save: bool) -> io::Result<Vec<u8>>;
}

impl IntentEncoding for SaveIntent {
    fn encode_intent(&self, save: bool) -> io::Result<Vec<u8>> {
        if save {
            Ok(encode_save_intent(self))
        } else {
            Err(invalid("save intent used in discard slot"))
        }
    }
}

impl IntentEncoding for DiscardIntent {
    fn encode_intent(&self, save: bool) -> io::Result<Vec<u8>> {
        if save {
            Err(invalid("discard intent used in save slot"))
        } else {
            Ok(encode_discard_intent(self))
        }
    }
}

struct Decoder<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Decoder<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    fn take(&mut self, length: usize) -> io::Result<&'a [u8]> {
        let end = self
            .at
            .checked_add(length)
            .ok_or_else(|| invalid("manifest offset overflow"))?;
        let value = self
            .bytes
            .get(self.at..end)
            .ok_or_else(|| invalid("truncated manifest payload"))?;
        self.at = end;
        Ok(value)
    }

    fn array<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let mut output = [0_u8; N];
        output.copy_from_slice(self.take(N)?);
        Ok(output)
    }

    fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    fn fingerprint(&mut self) -> io::Result<Option<FileFingerprint>> {
        match self.take(1)?[0] {
            0 => Ok(None),
            1 => Ok(Some(FileFingerprint {
                volume_serial: self.u64()?,
                file_index: self.u64()?,
                file_size: self.u64()?,
                last_write_time: self.u64()?,
            })),
            _ => Err(invalid("invalid optional fingerprint marker")),
        }
    }

    fn digest(&mut self) -> io::Result<Option<ContentDigest>> {
        match self.take(1)?[0] {
            0 => Ok(None),
            1 => Ok(Some(ContentDigest::new(self.u64()?, self.u64()?))),
            _ => Err(invalid("invalid optional digest marker")),
        }
    }

    fn quarantined_generations(&mut self) -> io::Result<Vec<u64>> {
        let count = usize::from(self.take(1)?[0]);
        if count > super::MAX_QUARANTINED_GENERATIONS {
            return Err(invalid("quarantined generation list exceeds the ceiling"));
        }
        let mut generations = Vec::with_capacity(count);
        for _ in 0..count {
            let raw = self.u64()?;
            if raw == 0 {
                return Err(invalid("quarantined generation zero is reserved"));
            }
            if !generations.contains(&raw) {
                generations.push(raw);
            }
        }
        Ok(generations)
    }

    fn optional_intent(&mut self, save: bool) -> io::Result<Option<Intent>> {
        match self.take(1)?[0] {
            0 => Ok(None),
            1 => {
                let length = usize::try_from(read_u32(self.take(4)?, 0)?)
                    .map_err(|_| invalid("intent length exceeds address space"))?;
                if length > MAX_PAYLOAD_BYTES {
                    return Err(invalid("intent payload exceeds the size ceiling"));
                }
                let bytes = self.take(length)?;
                if save {
                    decode_save_intent(bytes).map(|value| Some(Intent::Save(value)))
                } else {
                    decode_discard_intent(bytes).map(|value| Some(Intent::Discard(value)))
                }
            }
            _ => Err(invalid("invalid optional intent marker")),
        }
    }

    fn is_empty(&self) -> bool {
        self.at == self.bytes.len()
    }

    fn finish(&self) -> io::Result<()> {
        if self.at == self.bytes.len() {
            Ok(())
        } else {
            Err(invalid("trailing manifest payload bytes"))
        }
    }
}

/// Type-erased decoded intent used only inside the manifest decoder.
#[derive(Clone, Debug)]
enum Intent {
    Save(SaveIntent),
    Discard(DiscardIntent),
}

fn read_u16(bytes: &[u8], offset: usize) -> io::Result<u16> {
    let raw = bytes
        .get(offset..offset + 2)
        .ok_or_else(|| invalid("truncated u16"))?;
    Ok(u16::from_le_bytes([raw[0], raw[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> io::Result<u32> {
    let raw = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| invalid("truncated u32"))?;
    Ok(u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]))
}

fn read_u64(bytes: &[u8], offset: usize) -> io::Result<u64> {
    let raw = bytes
        .get(offset..offset + 8)
        .ok_or_else(|| invalid("truncated u64"))?;
    Ok(u64::from_le_bytes([
        raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7],
    ]))
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_v1_payload_defaults_new_lineage_fields() {
        let manifest = RecoveryManifest::new(RecoveryId::from_bytes([3; 16]), None);
        let mut bytes = encode_manifest(&manifest).unwrap_or_else(|error| panic!("{error}"));
        let payload_len = read_u32(&bytes, 12).unwrap_or_else(|error| panic!("{error}")) as usize;
        assert_eq!(&bytes[bytes.len() - 2..], [0, 0]);
        bytes.truncate(bytes.len() - 2);
        bytes[12..16].copy_from_slice(&((payload_len - 2) as u32).to_le_bytes());
        let mut checksum = fnv1a_update(FNV_OFFSET, &bytes[..16]);
        checksum = fnv1a_update(checksum, &bytes[24..]);
        bytes[16..24].copy_from_slice(&checksum.to_le_bytes());

        let decoded = decode_manifest(&bytes).unwrap_or_else(|error| panic!("{error}"));
        assert!(decoded.previous_save().is_none());
        assert_eq!(decoded.quarantined_generation(), None);
    }
}
