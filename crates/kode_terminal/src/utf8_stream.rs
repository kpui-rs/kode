// @author kongweiguang

//! Incremental UTF-8 decoding with bounded carry state and SWAR ASCII scanning.

const STAGING_CAPACITY: usize = 16 * 1024;
const ASCII_HIGH_BITS: u64 = 0x8080_8080_8080_8080;

/// Receives decoded text as contiguous ASCII runs or Unicode scalar values.
pub trait Utf8Output {
    /// Accepts a contiguous ASCII run without forcing one callback per byte.
    fn ascii_run(&mut self, bytes: &[u8]);

    /// Accepts one decoded Unicode scalar value.
    fn scalar(&mut self, value: char);
}

/// Streaming decoder retaining only an incomplete trailing UTF-8 sequence.
#[derive(Clone, Debug)]
pub struct Utf8StreamDecoder {
    pending: [u8; 4],
    pending_len: usize,
    staging: Box<[u8]>,
    staging_len: usize,
}

impl Default for Utf8StreamDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Utf8StreamDecoder {
    /// Creates an empty decoder with a reusable fixed-size fragment staging slab.
    #[must_use]
    pub fn new() -> Self {
        Self {
            pending: [0; 4],
            pending_len: 0,
            staging: vec![0; STAGING_CAPACITY].into_boxed_slice(),
            staging_len: 0,
        }
    }

    /// Decodes an arbitrary byte chunk, preserving incomplete trailing sequences for the next call.
    #[inline]
    pub fn feed<O: Utf8Output>(&mut self, bytes: &[u8], output: &mut O) {
        Self::decode(&mut self.pending, &mut self.pending_len, bytes, output);
    }

    /// Reassembles short arbitrary read fragments in a fixed slab before decoding them.
    ///
    /// Large fragments bypass staging after the current slab is drained.
    pub fn feed_fragments<'a, O, I>(&mut self, fragments: I, output: &mut O)
    where
        O: Utf8Output,
        I: IntoIterator<Item = &'a [u8]>,
    {
        let Self {
            pending,
            pending_len,
            staging,
            staging_len,
        } = self;
        let mut len = *staging_len;
        for fragment in fragments {
            if fragment.len() >= 1024 {
                if len > 0 {
                    Self::decode(pending, pending_len, &staging[..len], output);
                    len = 0;
                }
                Self::decode(pending, pending_len, fragment, output);
                continue;
            }
            if fragment.len() <= STAGING_CAPACITY - len {
                for &byte in fragment {
                    staging[len] = byte;
                    len += 1;
                }
                if len == STAGING_CAPACITY {
                    Self::decode(pending, pending_len, &staging[..len], output);
                    len = 0;
                }
                continue;
            }
            let mut source = fragment;
            while !source.is_empty() {
                let count = (STAGING_CAPACITY - len).min(source.len());
                for &byte in &source[..count] {
                    staging[len] = byte;
                    len += 1;
                }
                source = &source[count..];
                if len == STAGING_CAPACITY {
                    Self::decode(pending, pending_len, &staging[..len], output);
                    len = 0;
                }
            }
        }
        if len > 0 {
            Self::decode(pending, pending_len, &staging[..len], output);
            len = 0;
        }
        *staging_len = len;
    }

    /// Emits one replacement scalar for an unfinished sequence at end of stream.
    pub fn finish<O: Utf8Output>(&mut self, output: &mut O) {
        self.flush_staging(output);
        if self.pending_len > 0 {
            self.pending_len = 0;
            output.scalar('\u{fffd}');
        }
    }

    /// Returns the number of bytes retained for a split code point.
    #[must_use]
    pub const fn pending_len(&self) -> usize {
        self.pending_len
    }

    fn flush_staging<O: Utf8Output>(&mut self, output: &mut O) {
        if self.staging_len == 0 {
            return;
        }
        let len = self.staging_len;
        Self::decode(
            &mut self.pending,
            &mut self.pending_len,
            &self.staging[..len],
            output,
        );
        self.staging_len = 0;
    }

    fn decode<O: Utf8Output>(
        pending: &mut [u8; 4],
        pending_len: &mut usize,
        mut bytes: &[u8],
        output: &mut O,
    ) {
        if *pending_len > 0 {
            complete_pending(pending, pending_len, &mut bytes, output);
            if *pending_len > 0 {
                return;
            }
        }
        while !bytes.is_empty() {
            let ascii_len = ascii_prefix(bytes);
            if ascii_len > 0 {
                output.ascii_run(&bytes[..ascii_len]);
                bytes = &bytes[ascii_len..];
                continue;
            }
            let expected = sequence_len(bytes[0]);
            if expected == 0 {
                output.scalar('\u{fffd}');
                bytes = &bytes[1..];
                continue;
            }
            if bytes.len() < expected {
                match core::str::from_utf8(bytes) {
                    Ok(_) => {
                        *pending_len = bytes.len();
                        pending[..*pending_len].copy_from_slice(bytes);
                        return;
                    }
                    Err(error) if error.error_len().is_none() => {
                        let valid = error.valid_up_to();
                        if valid > 0 {
                            emit_valid(&bytes[..valid], output);
                        }
                        let tail = &bytes[valid..];
                        *pending_len = tail.len();
                        pending[..*pending_len].copy_from_slice(tail);
                        return;
                    }
                    Err(error) => {
                        let valid = error.valid_up_to();
                        if valid > 0 {
                            emit_valid(&bytes[..valid], output);
                        }
                        output.scalar('\u{fffd}');
                        let consumed = error.error_len().unwrap_or(1);
                        bytes = &bytes[valid.saturating_add(consumed)..];
                    }
                }
                continue;
            }
            match core::str::from_utf8(&bytes[..expected]) {
                Ok(text) => {
                    if let Some(value) = text.chars().next() {
                        output.scalar(value);
                    }
                    bytes = &bytes[expected..];
                }
                Err(error) => {
                    output.scalar('\u{fffd}');
                    let consumed = error.error_len().unwrap_or(1).min(expected);
                    bytes = &bytes[consumed..];
                }
            }
        }
    }
}

fn complete_pending<O: Utf8Output>(
    pending: &mut [u8; 4],
    pending_len: &mut usize,
    bytes: &mut &[u8],
    output: &mut O,
) {
    while *pending_len > 0 {
        let expected = sequence_len(pending[0]);
        while *pending_len < expected && !bytes.is_empty() {
            pending[*pending_len] = bytes[0];
            *pending_len += 1;
            *bytes = &bytes[1..];
            match core::str::from_utf8(&pending[..*pending_len]) {
                Ok(text) if *pending_len == expected => {
                    if let Some(value) = text.chars().next() {
                        output.scalar(value);
                    }
                    *pending_len = 0;
                    break;
                }
                Err(error) if error.error_len().is_some() => {
                    output.scalar('\u{fffd}');
                    shift_pending(pending, pending_len, 1);
                    emit_pending_ascii(pending, pending_len, output);
                    break;
                }
                _ => {}
            }
        }
        if *pending_len == 0 {
            continue;
        }
        if *pending_len < expected {
            return;
        }
        match core::str::from_utf8(&pending[..*pending_len]) {
            Ok(text) => {
                if let Some(value) = text.chars().next() {
                    output.scalar(value);
                }
                *pending_len = 0;
            }
            Err(error) => {
                output.scalar('\u{fffd}');
                shift_pending(pending, pending_len, error.error_len().unwrap_or(1));
                emit_pending_ascii(pending, pending_len, output);
            }
        }
    }
}

fn shift_pending(pending: &mut [u8; 4], pending_len: &mut usize, count: usize) {
    let consumed = count.min(*pending_len);
    pending.copy_within(consumed..*pending_len, 0);
    *pending_len -= consumed;
}

fn emit_pending_ascii<O: Utf8Output>(
    pending: &mut [u8; 4],
    pending_len: &mut usize,
    output: &mut O,
) {
    let mut count = 0;
    while count < *pending_len && pending[count] < 0x80 {
        count += 1;
    }
    if count > 0 {
        output.ascii_run(&pending[..count]);
        shift_pending(pending, pending_len, count);
    }
}

fn ascii_prefix(bytes: &[u8]) -> usize {
    let mut offset = 0;
    while offset + 8 <= bytes.len() {
        let word = u64::from_ne_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]);
        if word & ASCII_HIGH_BITS != 0 {
            while offset < bytes.len() && bytes[offset] < 0x80 {
                offset += 1;
            }
            return offset;
        }
        offset += 8;
    }
    while offset < bytes.len() && bytes[offset] < 0x80 {
        offset += 1;
    }
    offset
}

fn sequence_len(lead: u8) -> usize {
    match lead {
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => 0,
    }
}

fn emit_valid<O: Utf8Output>(bytes: &[u8], output: &mut O) {
    if let Ok(text) = core::str::from_utf8(bytes) {
        for value in text.chars() {
            if value.is_ascii() {
                output.ascii_run(value.encode_utf8(&mut [0; 4]).as_bytes());
            } else {
                output.scalar(value);
            }
        }
    }
}
