// @author kongweiguang
#![deny(unsafe_code)]

//! Caller-visible 128-bit recovery identities with an injectable randomness seam.

use std::fmt;
use std::io;
use std::str::FromStr;

/// A stable identity for one exclusive recovery stream.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RecoveryId([u8; 16]);

impl RecoveryId {
    /// Wraps exactly sixteen caller-supplied bytes without inventing entropy.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// Returns the fixed-width identity bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    /// Consumes the identity and returns its fixed-width bytes.
    #[must_use]
    pub const fn into_bytes(self) -> [u8; 16] {
        self.0
    }

    /// Generates an identity through a caller-provided random byte source.
    ///
    /// The callback receives exactly sixteen bytes. No process ID, timestamp, or
    /// predictable counter is mixed into the result.
    pub fn generate_with<F>(mut fill: F) -> io::Result<Self>
    where
        F: FillRandom,
    {
        let mut bytes = [0_u8; 16];
        fill.fill_random(&mut bytes)?;
        Ok(Self::from_bytes(bytes))
    }

    /// Generates an identity directly from the operating system CSPRNG.
    pub fn generate_os() -> io::Result<Self> {
        Self::generate_with(fill_os_random_bytes)
    }

    /// Generates an identity using the operating system CSPRNG.
    pub fn generate() -> io::Result<Self> {
        Self::generate_os()
    }

    /// Returns the canonical 32-character lowercase hexadecimal representation.
    #[must_use]
    pub fn to_hex(self) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut output = String::with_capacity(32);
        for byte in self.0 {
            output.push(HEX[usize::from(byte >> 4)] as char);
            output.push(HEX[usize::from(byte & 0x0f)] as char);
        }
        output
    }
}

/// Injectable random-byte source used by `RecoveryId::generate_with`.
pub trait FillRandom {
    /// Fills the complete output slice or returns an error without partial identity use.
    fn fill_random(&mut self, output: &mut [u8]) -> io::Result<()>;
}

impl<F> FillRandom for F
where
    F: FnMut(&mut [u8]) -> io::Result<()>,
{
    fn fill_random(&mut self, output: &mut [u8]) -> io::Result<()> {
        self(output)
    }
}

impl fmt::Display for RecoveryId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.to_hex())
    }
}

impl fmt::Debug for RecoveryId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "RecoveryId({self})")
    }
}

impl From<[u8; 16]> for RecoveryId {
    fn from(bytes: [u8; 16]) -> Self {
        Self::from_bytes(bytes)
    }
}

impl From<RecoveryId> for [u8; 16] {
    fn from(id: RecoveryId) -> Self {
        id.into_bytes()
    }
}

/// Error returned when a recovery ID is not exactly 32 hexadecimal digits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParseRecoveryIdError {
    /// Byte position at which parsing failed, when one is available.
    pub position: Option<usize>,
}

impl fmt::Display for ParseRecoveryIdError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.position {
            Some(position) => write!(formatter, "invalid recovery ID hex at byte {position}"),
            None => formatter.write_str("recovery ID must contain exactly 32 hex digits"),
        }
    }
}

impl std::error::Error for ParseRecoveryIdError {}

impl FromStr for RecoveryId {
    type Err = ParseRecoveryIdError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let bytes = text.as_bytes();
        if bytes.len() != 32 {
            return Err(ParseRecoveryIdError { position: None });
        }
        let mut output = [0_u8; 16];
        for (index, pair) in bytes.chunks_exact(2).enumerate() {
            let high = hex_value(pair[0]).ok_or(ParseRecoveryIdError {
                position: Some(index * 2),
            })?;
            let low = hex_value(pair[1]).ok_or(ParseRecoveryIdError {
                position: Some(index * 2 + 1),
            })?;
            output[index] = (high << 4) | low;
        }
        Ok(Self::from_bytes(output))
    }
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Fills identity bytes from the OS without emulating cryptographic randomness.
#[cfg(windows)]
fn fill_os_random_bytes(output: &mut [u8]) -> io::Result<()> {
    for chunk in output.chunks_mut(u32::MAX as usize) {
        if crate::buffer::mmap_win32::bcrypt_gen_random(chunk) != 0 {
            return Err(io::Error::other("BCryptGenRandom failed"));
        }
    }
    Ok(())
}

/// Reads the kernel random device directly on Unix targets.
#[cfg(unix)]
fn fill_os_random_bytes(output: &mut [u8]) -> io::Result<()> {
    use std::io::Read;

    std::fs::File::open("/dev/urandom")?.read_exact(output)
}

/// Platforms without an OS random-byte adapter must inject one explicitly.
#[cfg(not(any(windows, unix)))]
fn fill_os_random_bytes(_output: &mut [u8]) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "OS random bytes require an injectable FillRandom provider",
    ))
}

#[cfg(test)]
mod tests {
    use super::{FillRandom, RecoveryId};

    #[test]
    fn caller_bytes_and_hex_round_trip() {
        let bytes = [0xab_u8; 16];
        let id = RecoveryId::from_bytes(bytes);
        assert_eq!(id.to_hex(), "ab".repeat(16));
        assert_eq!(id.to_hex().parse::<RecoveryId>(), Ok(id));
        assert_eq!(id.into_bytes(), bytes);
    }

    #[test]
    fn injected_randomness_is_used_verbatim() {
        let id = RecoveryId::generate_with(|output: &mut [u8]| {
            output.copy_from_slice(&[7_u8; 16]);
            Ok(())
        });
        let id = id.unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(id.into_bytes(), [7_u8; 16]);
    }

    #[test]
    fn os_random_source_is_available() {
        assert!(RecoveryId::generate_os().is_ok());
    }

    #[test]
    fn random_source_errors_are_returned() {
        struct Broken;
        impl FillRandom for Broken {
            fn fill_random(&mut self, _output: &mut [u8]) -> std::io::Result<()> {
                Err(std::io::Error::other("injected random failure"))
            }
        }
        assert!(RecoveryId::generate_with(Broken).is_err());
    }
}
