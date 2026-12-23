// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded Content-Length framing for the LSP byte stream.

use std::io::{self, Read, Write};

use crate::error::{FrameError, LspError};

/// Maximum accepted Content-Length header size, including its terminator.
pub const MAX_HEADER_BYTES: usize = 8_192;
/// Maximum accepted JSON-RPC body size.
pub const MAX_BODY_BYTES: usize = 16_777_216;

/// Reads one complete frame and distinguishes a clean stream end from truncation.
pub fn read_frame<R: Read>(reader: &mut R) -> Result<Option<Vec<u8>>, FrameError> {
    let mut header = Vec::with_capacity(128);
    let mut byte = [0_u8; 1];
    loop {
        match reader.read(&mut byte) {
            Ok(0) if header.is_empty() => return Ok(None),
            Ok(0) => return Err(FrameError::TruncatedFrame),
            Ok(_) => {
                header.push(byte[0]);
                if header_terminated(&header) {
                    break;
                }
                if header.len() == MAX_HEADER_BYTES {
                    return Err(FrameError::HeaderTooLarge);
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(FrameError::TruncatedFrame),
        }
    }

    let content_length = parse_content_length(&header)?;
    if content_length > MAX_BODY_BYTES {
        return Err(FrameError::BodyTooLarge);
    }

    let mut body = vec![0; content_length];
    reader
        .read_exact(&mut body)
        .map_err(|_| FrameError::TruncatedFrame)?;
    Ok(Some(body))
}

/// Writes a prevalidated body with an ASCII Content-Length header.
pub fn write_frame<W: Write>(writer: &mut W, body: &[u8]) -> Result<(), LspError> {
    if body.len() > MAX_BODY_BYTES {
        return Err(FrameError::BodyTooLarge.into());
    }
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    writer
        .write_all(header.as_bytes())
        .and_then(|()| writer.write_all(body))
        .map_err(LspError::from_io)
}

/// Parses headers only after their bounded terminator has been found.
fn parse_content_length(header: &[u8]) -> Result<usize, FrameError> {
    let text = std::str::from_utf8(header).map_err(|_| FrameError::MalformedHeader)?;
    let lines = text
        .trim_end_matches('\n')
        .split('\n')
        .map(|line| line.trim_end_matches('\r'));
    let mut content_length = None;
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let (name, value) = line.split_once(':').ok_or(FrameError::MalformedHeader)?;
        if name.trim().is_empty() {
            return Err(FrameError::MalformedHeader);
        }
        if name.trim().eq_ignore_ascii_case("Content-Length") {
            if content_length.is_some() {
                return Err(FrameError::DuplicateContentLength);
            }
            let digits = value.trim();
            if digits.is_empty() || !digits.bytes().all(|digit| digit.is_ascii_digit()) {
                return Err(FrameError::InvalidContentLength);
            }
            let parsed = digits
                .parse::<usize>()
                .map_err(|_| FrameError::InvalidContentLength)?;
            content_length = Some(parsed);
        }
    }
    content_length.ok_or(FrameError::MissingContentLength)
}

/// Accepts both the standard CRLF terminator and LF-only streams used by test peers.
fn header_terminated(header: &[u8]) -> bool {
    header.ends_with(b"\r\n\r\n") || header.ends_with(b"\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads through a one-byte adapter to exercise all split positions in headers and bodies.
    #[test]
    fn reads_one_byte_fragmented_frame() {
        let mut input = OneByteReader::new(b"Content-Length: 7\r\n\r\n{\"a\":1}".to_vec());
        assert_eq!(read_frame(&mut input), Ok(Some(b"{\"a\":1}".to_vec())));
    }

    /// Reads multiple adjacent frames without consuming bytes from the next header.
    #[test]
    fn reads_back_to_back_frames() {
        let mut input = b"Content-Length: 2\r\n\r\n{}Content-Length: 2\r\n\r\n[]".as_slice();
        assert_eq!(read_frame(&mut input), Ok(Some(b"{}".to_vec())));
        assert_eq!(read_frame(&mut input), Ok(Some(b"[]".to_vec())));
        assert_eq!(read_frame(&mut input), Ok(None));
    }

    /// Accepts canonical CRLF headers and rejects duplicate, malformed, and missing lengths.
    #[test]
    fn validates_content_length_headers() {
        assert_eq!(parse_content_length(b"Content-Length: 0\r\n\r\n"), Ok(0));
        assert_eq!(
            parse_content_length(b"Content-Length: 0\ncontent-length: 0\n\n"),
            Err(FrameError::DuplicateContentLength)
        );
        assert_eq!(
            parse_content_length(b"Content-Length: +1\r\n\r\n"),
            Err(FrameError::InvalidContentLength)
        );
        assert_eq!(
            parse_content_length(b"X-Test value\r\n\r\n"),
            Err(FrameError::MalformedHeader)
        );
        assert_eq!(
            parse_content_length(b"X-Test: yes\r\n\r\n"),
            Err(FrameError::MissingContentLength)
        );
    }

    /// Rejects an oversized header as soon as the fixed cap is reached.
    #[test]
    fn rejects_oversized_header_before_body() {
        let mut bytes = vec![b'X'; MAX_HEADER_BYTES + 1];
        bytes.extend_from_slice(b"Content-Length: 0\r\n\r\n");
        let mut reader = OneByteReader::new(bytes);
        assert_eq!(read_frame(&mut reader), Err(FrameError::HeaderTooLarge));
        assert_eq!(reader.position(), MAX_HEADER_BYTES);
    }

    /// Rejects oversized declared bodies before attempting to read their payload.
    #[test]
    fn rejects_oversized_body_before_reading_payload() {
        let header = format!("Content-Length: {}\r\n\r\n", MAX_BODY_BYTES + 1);
        let mut reader = OneByteReader::new(header.into_bytes());
        assert_eq!(read_frame(&mut reader), Err(FrameError::BodyTooLarge));
        assert_eq!(reader.position(), reader.length());
    }

    /// Limits each underlying read to one byte and tracks consumed input for cap assertions.
    struct OneByteReader {
        bytes: Vec<u8>,
        position: usize,
    }

    impl OneByteReader {
        /// Creates a bounded test input with a zero initial cursor.
        fn new(bytes: Vec<u8>) -> Self {
            Self { bytes, position: 0 }
        }

        /// Returns the number of consumed source bytes.
        fn position(&self) -> usize {
            self.position
        }

        /// Returns the complete fixture size.
        fn length(&self) -> usize {
            self.bytes.len()
        }
    }

    impl Read for OneByteReader {
        /// Copies at most one byte to force fragmented reads.
        fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
            if self.position == self.bytes.len() || output.is_empty() {
                return Ok(0);
            }
            output[0] = self.bytes[self.position];
            self.position += 1;
            Ok(1)
        }
    }
}
