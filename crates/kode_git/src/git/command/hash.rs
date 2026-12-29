// @author kongweiguang
#![deny(unsafe_code)]

//! Pure-Rust Git blob object hashing (`SHA-1` and `SHA-256`) avoiding subprocess spawns.
//!
//! Computes the exact digest of `"blob <byte-len>\0" || bytes` matching `git hash-object --stdin --no-filters`.

use super::super::identity::{GitObjectId, ObjectFormat};

/// Computes the canonical Git blob object ID for `bytes` using `format` in-process.
///
/// Spawning `git.exe hash-object --stdin` takes ~115 ms per call on Windows; computing the
/// exact blob hash in memory eliminates dozens of subprocess spawns per hunk operation.
pub(super) fn hash_blob_bytes(
    bytes: &[u8],
    format: ObjectFormat,
) -> Result<GitObjectId, super::super::error::GitError> {
    let header = format!("blob {}\0", bytes.len());
    let hex = match format {
        ObjectFormat::Sha1 => sha1_hex(header.as_bytes(), bytes),
        ObjectFormat::Sha256 => sha256_hex(header.as_bytes(), bytes),
    };
    GitObjectId::parse(hex, format)
}

/// Computes lowercase SHA-1 hex over `header || body`.
fn sha1_hex(header: &[u8], body: &[u8]) -> String {
    let mut state: [u32; 5] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476, 0xc3d2_e1f0];
    let mut hasher = BlockHasher::<64>::new(header, body);
    while let Some(block) = hasher.next_block() {
        let mut w = [0_u32; 80];
        for (i, slot) in w.iter_mut().take(16).enumerate() {
            let base = i * 4;
            *slot = u32::from_be_bytes([block[base], block[base + 1], block[base + 2], block[base + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = state;
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5a82_7999_u32),
                20..=39 => (b ^ c ^ d, 0x6ed9_eba1_u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1b_bcdc_u32),
                _ => (b ^ c ^ d, 0xca62_c1d6_u32),
            };
            let temp = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
    }
    words_to_hex(&state)
}

const SHA256_K: [u32; 64] = [
    0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5, 0x3956_c25b, 0x59f1_11f1, 0x923f_82a4, 0xab1c_5ed5,
    0xd807_aa98, 0x1283_5b01, 0x2431_85be, 0x550c_7dc3, 0x72be_5d74, 0x80de_b1fe, 0x9bdc_06a7, 0xc19b_f174,
    0xe49b_69c1, 0xefbe_4786, 0x0fc1_9dc6, 0x240c_a1cc, 0x2de9_2c6f, 0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da,
    0x983e_5152, 0xa831_c66d, 0xb003_27c8, 0xbf59_7fc7, 0xc6e0_0bf3, 0xd5a7_9147, 0x06ca_6351, 0x1429_2967,
    0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc, 0x5338_0d13, 0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85,
    0xa2bf_e8a1, 0xa81a_664b, 0xc24b_8b70, 0xc76c_51a3, 0xd192_e819, 0xd699_0624, 0xf40e_3585, 0x106a_a070,
    0x19a4_c116, 0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5, 0x391c_0cb3, 0x4ed8_aa4a, 0x5b9c_ca4f, 0x682e_6ff3,
    0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208, 0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7, 0xc671_78f2,
];

/// Computes lowercase SHA-256 hex over `header || body`.
fn sha256_hex(header: &[u8], body: &[u8]) -> String {
    let mut state: [u32; 8] = [
        0x6a09_e667, 0xbb67_ae85, 0x3c6e_f372, 0xa54f_f53a,
        0x510e_527f, 0x9b05_688c, 0x1f83_d9ab, 0x5be0_cd19,
    ];
    let mut hasher = BlockHasher::<64>::new(header, body);
    while let Some(block) = hasher.next_block() {
        let mut w = [0_u32; 64];
        for (i, slot) in w.iter_mut().take(16).enumerate() {
            let base = i * 4;
            *slot = u32::from_be_bytes([block[base], block[base + 1], block[base + 2], block[base + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for (i, &wi) in w.iter().enumerate() {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h.wrapping_add(s1).wrapping_add(ch).wrapping_add(SHA256_K[i]).wrapping_add(wi);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }
    words_to_hex(&state)
}

/// Streaming Merkle-Damgard 64-byte block feeder over `header || body` with zero heap copies.
struct BlockHasher<'a, const N: usize> {
    header: &'a [u8],
    body: &'a [u8],
    pos: usize,
    total_bits: u64,
    padded: bool,
    length_written: bool,
}

impl<'a, const N: usize> BlockHasher<'a, N> {
    fn new(header: &'a [u8], body: &'a [u8]) -> Self {
        let total_bytes = (header.len() as u64).saturating_add(body.len() as u64);
        Self {
            header,
            body,
            pos: 0,
            total_bits: total_bytes.wrapping_mul(8),
            padded: false,
            length_written: false,
        }
    }

    fn total_len(&self) -> usize {
        self.header.len().saturating_add(self.body.len())
    }

    fn byte_at(&self, index: usize) -> u8 {
        if index < self.header.len() {
            self.header[index]
        } else {
            self.body[index - self.header.len()]
        }
    }

    fn next_block(&mut self) -> Option<[u8; N]> {
        if self.length_written {
            return None;
        }
        let mut block = [0_u8; N];
        let total = self.total_len();
        let mut written = 0_usize;
        while written < N && self.pos < total {
            block[written] = self.byte_at(self.pos);
            self.pos += 1;
            written += 1;
        }
        if !self.padded && written < N {
            block[written] = 0x80;
            written += 1;
            self.padded = true;
        }
        if self.padded && written <= N - 8 {
            block[N - 8..N].copy_from_slice(&self.total_bits.to_be_bytes());
            self.length_written = true;
        }
        Some(block)
    }
}

fn words_to_hex(words: &[u32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(words.len() * 8);
    for &word in words {
        for byte in word.to_be_bytes() {
            out.push(HEX[usize::from(byte >> 4)] as char);
            out.push(HEX[usize::from(byte & 0x0f)] as char);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::process::{Command, Stdio};

    fn git_hash_object(bytes: &[u8]) -> String {
        let mut child = Command::new("git")
            .args(["hash-object", "--stdin", "--no-filters"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|e| panic!("spawn git hash-object failed: {e}"));
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(bytes)
                .unwrap_or_else(|e| panic!("write git stdin failed: {e}"));
        }
        let output = child
            .wait_with_output()
            .unwrap_or_else(|e| panic!("wait git hash-object failed: {e}"));
        assert!(
            output.status.success(),
            "git hash-object stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    #[test]
    fn sha1_blob_hash_matches_git_hash_object_across_block_boundaries() {
        let boundary_55 = vec![b'a'; 55];
        let boundary_56 = vec![b'b'; 56];
        let boundary_64 = vec![b'c'; 64];
        let large: Vec<u8> = (0..10_000_usize).map(|i| (i % 251) as u8).collect();
        for sample in [
            b"".as_slice(),
            b"hello world\n".as_slice(),
            boundary_55.as_slice(),
            boundary_56.as_slice(),
            boundary_64.as_slice(),
            large.as_slice(),
        ] {
            let expected = git_hash_object(sample);
            let actual = hash_blob_bytes(sample, ObjectFormat::Sha1)
                .unwrap_or_else(|e| panic!("sha1 hash failed: {e}"));
            assert_eq!(actual.as_str(), expected, "mismatch for {} bytes", sample.len());
        }
    }

    #[test]
    fn sha256_matches_standard_git_blob_digest() {
        // Verified against `git init --object-format=sha256` empty blob OID.
        let empty = hash_blob_bytes(b"", ObjectFormat::Sha256)
            .unwrap_or_else(|e| panic!("sha256 hash failed: {e}"));
        assert_eq!(
            empty.as_str(),
            "473a0f4c3be8a93681a267e3b1e9a7dcda1185436fe141f7749120a303721813"
        );
    }
}
