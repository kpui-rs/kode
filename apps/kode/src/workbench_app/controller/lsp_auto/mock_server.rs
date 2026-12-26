// @author kongweiguang
#![deny(unsafe_code)]

//! Minimal stdio language server compiled by the headless automatic-start regression test.

use std::io::{self, BufRead, Read, Write};

/// Responds to lifecycle messages and records the literal launch argument and document open.
fn main() -> io::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let marker = args
        .next()
        .ok_or_else(|| io::Error::other("missing marker"))?;
    let literal = args
        .next()
        .ok_or_else(|| io::Error::other("missing argument"))?;
    let literal = literal.to_string_lossy().into_owned();
    std::fs::write(&marker, &literal)?;
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let stdout = io::stdout();
    let mut output = stdout.lock();
    loop {
        let mut length = None;
        loop {
            let mut line = String::new();
            if input.read_line(&mut line)? == 0 {
                return Ok(());
            }
            if line == "\r\n" || line == "\n" {
                break;
            }
            if let Some(raw) = line.strip_prefix("Content-Length:") {
                length = raw.trim().parse::<usize>().ok();
            }
        }
        let size = length.ok_or_else(|| io::Error::other("missing content length"))?;
        if size > 1024 * 1024 {
            return Err(io::Error::other("message too large"));
        }
        let mut body = vec![0; size];
        input.read_exact(&mut body)?;
        let message = String::from_utf8_lossy(&body);
        if message.contains("\"textDocument/didOpen\"") {
            std::fs::write(&marker, format!("{literal}\ndidOpen"))?;
        } else if message.contains("\"initialize\"") || message.contains("\"shutdown\"") {
            let id = message
                .split("\"id\":")
                .nth(1)
                .and_then(|rest| {
                    rest.trim_start()
                        .split(|ch: char| !ch.is_ascii_digit())
                        .next()
                })
                .filter(|id| !id.is_empty())
                .ok_or_else(|| io::Error::other("missing request id"))?;
            let result = if message.contains("\"initialize\"") {
                "{\"capabilities\":{}}"
            } else {
                "null"
            };
            let response = format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{result}}}");
            write!(
                output,
                "Content-Length: {}\r\n\r\n{}",
                response.len(),
                response
            )?;
            output.flush()?;
        } else if message.contains("\"exit\"") {
            return Ok(());
        }
    }
}
