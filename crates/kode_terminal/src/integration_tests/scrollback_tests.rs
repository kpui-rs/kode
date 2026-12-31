// @author kongweiguang
#![deny(unsafe_code)]

//! Live Windows ConPTY scrollback retention and VT sequence regression tests.

use crate::grid::TermGrid;
use crate::utf8_stream::{Utf8Output, Utf8StreamDecoder};
use crate::vt_parser::VtParser;
use crate::{ConPty, TERM_ATTR_WIDE_SPACER, TermCell};
use std::time::{Duration, Instant};

struct GridFeed<'a> {
    parser: &'a mut VtParser,
    grid: &'a mut TermGrid,
}

impl Utf8Output for GridFeed<'_> {
    fn ascii_run(&mut self, bytes: &[u8]) {
        self.parser.feed_ascii(bytes, self.grid);
    }

    fn scalar(&mut self, value: char) {
        self.parser.feed_char(value, self.grid);
    }
}

fn row_text(cells: &[TermCell]) -> String {
    let mut out = String::new();
    for cell in cells {
        if cell.attr_flags & TERM_ATTR_WIDE_SPACER != 0
            || cell.scalar_or_cluster_id & 0x8000_0000 != 0
        {
            continue;
        }
        out.push(char::from_u32(cell.scalar_or_cluster_id).unwrap_or(' '));
    }
    out.trim_end().to_owned()
}

fn read_until_marker(pty: &mut ConPty, raw: &mut Vec<u8>, marker: &[u8], timeout: Duration) {
    let mut buf = [0_u8; 16 * 1024];
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        match pty.try_read(&mut buf) {
            Ok(0) => std::thread::sleep(Duration::from_millis(15)),
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                if raw.windows(marker.len()).any(|w| w == marker) {
                    return;
                }
            }
            Err(_) => break,
        }
    }
}

#[test]
#[allow(
    clippy::print_stdout,
    reason = "Diagnostic test prints ConPTY scrollback summary on failure or --nocapture."
)]
fn real_conpty_pwsh_retains_scrollback_for_30_lines_in_9_row_viewport() {
    let mut pty = match ConPty::spawn("pwsh.exe -NoLogo -NoProfile", 100, 9) {
        Ok(pty) => pty,
        Err(err) if super::conpty_explicitly_unsupported(&err) => return,
        Err(err) => panic!("pwsh ConPTY spawn failed: {err}"),
    };
    let mut raw = Vec::new();
    // Wait briefly for initial prompt.
    read_until_marker(&mut pty, &mut raw, b"PS ", Duration::from_secs(6));
    let cmd = "$t='NEEDLE'+'_TOKEN'; 1..30 | ForEach-Object { if ($_ -eq 3 -or $_ -eq 18 -or $_ -eq 29) { \"LINE $_ $t\" } else { \"LINE $_\" } }; 'END_'+'DONE'\r\n";
    let _ = pty.write_bytes(cmd.as_bytes());
    read_until_marker(&mut pty, &mut raw, b"END_DONE", Duration::from_secs(8));
    // Drain any trailing prompt output.
    std::thread::sleep(Duration::from_millis(150));
    let mut buf = [0_u8; 16 * 1024];
    while let Ok(n) = pty.try_read(&mut buf) {
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..n]);
    }
    let _ = pty.shutdown();

    let mut decoder = Utf8StreamDecoder::new();
    let mut parser = VtParser::new();
    let mut grid = TermGrid::new(100, 9);
    decoder.feed(
        &raw,
        &mut GridFeed {
            parser: &mut parser,
            grid: &mut grid,
        },
    );
    decoder.finish(&mut GridFeed {
        parser: &mut parser,
        grid: &mut grid,
    });

    let csi_2j = raw.windows(4).filter(|w| *w == b"\x1b[2J").count();
    let csi_3j = raw.windows(4).filter(|w| *w == b"\x1b[3J").count();
    let csi_h = raw.windows(3).filter(|w| *w == b"\x1b[H").count();
    let raw_needle = raw
        .windows(b"NEEDLE_TOKEN".len())
        .filter(|w| *w == b"NEEDLE_TOKEN")
        .count();
    println!(
        "raw_len={} csi_2J={} csi_3J={} csi_H={} raw_NEEDLE={} scrollback_len={}",
        raw.len(),
        csi_2j,
        csi_3j,
        csi_h,
        raw_needle,
        grid.scrollback_len()
    );
    println!("--- grid scrollback_len={} ---", grid.scrollback_len());
    for r in 0..grid.rows() {
        if let Some(cells) = grid.row(r) {
            println!("  screen[{r}]: {:?}", row_text(cells));
        }
    }
    assert!(raw_needle >= 3, "expected 3 NEEDLE_TOKEN in raw ConPTY stream, got {raw_needle}");
    assert!(
        grid.scrollback_len() >= 20,
        "expected >= 20 scrollback rows in TermGrid, got {}",
        grid.scrollback_len()
    );
}
