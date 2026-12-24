// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded streaming decode from one owned file handle into UTF-8 readers.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};

use encoding_rs::{Decoder, DecoderResult};

use crate::buffer::TextEncoding;
use crate::buffer::source::BackingSource;

const CHUNK_BYTES: usize = 64 * 1024;

/// Returns the byte-order-mark width represented by persistent source metadata.
pub(super) const fn bom_len(encoding: TextEncoding, has_bom: bool) -> u64 {
    if !has_bom {
        return 0;
    }
    match encoding {
        TextEncoding::Utf8 => 3,
        TextEncoding::Utf16Le | TextEncoding::Utf16Be => 2,
        TextEncoding::Gbk | TextEncoding::Gb18030 | TextEncoding::ShiftJis => 0,
    }
}

/// Reads and validates a positional source prefix before any BOM bytes are skipped.
pub(crate) fn source_bom_len(
    source: &dyn BackingSource,
    encoding: TextEncoding,
    has_bom: bool,
) -> io::Result<u64> {
    let width = bom_len(encoding, has_bom);
    let width_usize =
        usize::try_from(width).map_err(|_| io::Error::other("BOM length exceeds address space"))?;
    let mut prefix = [0_u8; 3];
    let mut copied = 0_usize;
    while copied < width_usize {
        let count = source.read_at(copied as u64, &mut prefix[copied..width_usize])?;
        if count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "source ended inside its declared BOM",
            ));
        }
        copied += count;
    }
    validate_bom(&prefix[..width_usize], encoding, width_usize)?;
    Ok(width)
}

/// Rejects a declared BOM unless the actual leading bytes match its encoding exactly.
fn validate_bom(prefix: &[u8], encoding: TextEncoding, bom_len: usize) -> io::Result<()> {
    let expected: &[u8] = match (encoding, bom_len) {
        (_, 0) => &[],
        (TextEncoding::Utf8, 3) => &[0xef, 0xbb, 0xbf],
        (TextEncoding::Utf16Le, 2) => &[0xff, 0xfe],
        (TextEncoding::Utf16Be, 2) => &[0xfe, 0xff],
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "BOM width does not match its encoding",
            ));
        }
    };
    if prefix != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "source bytes do not match the declared BOM",
        ));
    }
    Ok(())
}

/// Incrementally decodes a saved file without materializing its encoded bytes.
pub(super) struct StreamingDecoder {
    file: File,
    decoder: Decoder,
    input: Box<[u8]>,
    input_at: usize,
    input_len: usize,
    output: String,
    output_at: usize,
    last_input: bool,
    finished: bool,
}

impl StreamingDecoder {
    /// Starts at byte zero and consumes only an exact validated BOM prefix.
    pub(super) fn new(mut file: File, encoding: TextEncoding, bom_len: u64) -> io::Result<Self> {
        file.seek(SeekFrom::Start(0))?;
        let bom_len = usize::try_from(bom_len)
            .map_err(|_| io::Error::other("BOM length exceeds address space"))?;
        if bom_len > 3 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unsupported BOM width",
            ));
        }
        let mut bom = [0_u8; 3];
        file.read_exact(&mut bom[..bom_len])?;
        validate_bom(&bom[..bom_len], encoding, bom_len)?;
        Ok(Self {
            file,
            decoder: legacy_decoder(encoding).new_decoder_without_bom_handling(),
            input: vec![0_u8; CHUNK_BYTES].into_boxed_slice(),
            input_at: 0,
            input_len: 0,
            output: String::with_capacity(CHUNK_BYTES),
            output_at: 0,
            last_input: false,
            finished: false,
        })
    }

    /// Returns the exact handle used for decoding and fingerprint verification.
    pub(super) fn file(&self) -> &File {
        &self.file
    }

    /// Reads more encoded input only after the previous input was consumed.
    fn fill_input(&mut self) -> io::Result<()> {
        if self.input_at < self.input_len || self.last_input {
            return Ok(());
        }
        self.input_len = self.file.read(&mut self.input)?;
        self.input_at = 0;
        if self.input_len == 0 {
            self.last_input = true;
        }
        Ok(())
    }

    /// Copies the next decoded UTF-8 bytes into the caller's buffer.
    fn copy_output(&mut self, destination: &mut [u8]) -> usize {
        let bytes = self.output.as_bytes();
        let amount = (bytes.len() - self.output_at).min(destination.len());
        destination[..amount].copy_from_slice(&bytes[self.output_at..self.output_at + amount]);
        self.output_at += amount;
        amount
    }
}

impl Read for StreamingDecoder {
    fn read(&mut self, destination: &mut [u8]) -> io::Result<usize> {
        if destination.is_empty() {
            return Ok(0);
        }
        loop {
            if self.output_at < self.output.len() {
                return Ok(self.copy_output(destination));
            }
            if self.finished {
                return Ok(0);
            }
            self.output.clear();
            self.output_at = 0;
            self.fill_input()?;
            let (result, read) = self.decoder.decode_to_string_without_replacement(
                &self.input[self.input_at..self.input_len],
                &mut self.output,
                self.last_input,
            );
            self.input_at += read;
            match result {
                DecoderResult::Malformed(_, _) => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "saved file could not be decoded without loss",
                    ));
                }
                DecoderResult::OutputFull => {}
                DecoderResult::InputEmpty if self.last_input && self.input_at == self.input_len => {
                    self.finished = true;
                }
                DecoderResult::InputEmpty => {}
            }
            if !self.output.is_empty() {
                return Ok(self.copy_output(destination));
            }
            if self.finished {
                return Ok(0);
            }
            if result == DecoderResult::OutputFull {
                return Err(io::Error::other("streaming decoder made no progress"));
            }
        }
    }
}

/// Selects the decoder paired with a supported persistent encoding.
fn legacy_decoder(encoding: TextEncoding) -> &'static encoding_rs::Encoding {
    match encoding {
        TextEncoding::Utf8 => encoding_rs::UTF_8,
        TextEncoding::Utf16Le => encoding_rs::UTF_16LE,
        TextEncoding::Utf16Be => encoding_rs::UTF_16BE,
        TextEncoding::Gbk => encoding_rs::GBK,
        TextEncoding::Gb18030 => encoding_rs::GB18030,
        TextEncoding::ShiftJis => encoding_rs::SHIFT_JIS,
    }
}

#[cfg(test)]
mod tests {
    use super::validate_bom;
    use crate::buffer::TextEncoding;

    /// Ensures content bytes are never mistaken for an encoding-specific BOM.
    #[test]
    fn bom_validation_checks_actual_prefix_bytes() {
        assert!(validate_bom(&[0xef, 0xbb, 0xbf], TextEncoding::Utf8, 3).is_ok());
        assert!(validate_bom(b"hel", TextEncoding::Utf8, 3).is_err());
        assert!(validate_bom(&[0xff, 0xfe], TextEncoding::Utf16Le, 2).is_ok());
        assert!(validate_bom(&[0x41, 0x00], TextEncoding::Utf16Le, 2).is_err());
        assert!(validate_bom(&[0xfe, 0xff], TextEncoding::Utf16Be, 2).is_ok());
        assert!(validate_bom(&[0x00, 0x41], TextEncoding::Utf16Be, 2).is_err());
    }
}
