// @author kongweiguang

//! Versioned stdio protocol and child supervisor for the in-process PTY helper mode.

use crate::ConPty;
use std::collections::VecDeque;
use std::env;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const MAGIC: [u8; 4] = *b"KPTY";
const VERSION: u16 = 1;
const HEADER_BYTES: usize = 12;
const MAX_FRAME_BYTES: usize = 1024 * 1024;
const INPUT_CHUNK_BYTES: usize = 64 * 1024;
const HELPER_SWITCH: &str = "--kode-pty-helper";

/// Errors returned by helper startup, framing, and shutdown.
#[derive(Debug)]
pub enum HelperError {
    /// An operating-system or stream operation failed.
    Io(io::Error),
    /// A frame did not match the bounded helper protocol.
    Protocol(String),
}

impl core::fmt::Display for HelperError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "PTY helper I/O failed: {error}"),
            Self::Protocol(message) => write!(formatter, "PTY helper protocol error: {message}"),
        }
    }
}

impl std::error::Error for HelperError {}

impl From<io::Error> for HelperError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// A frame carried on the helper's standard input and output streams.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HelperMessage {
    /// Terminal output bytes read from the pseudo-console.
    Output(Vec<u8>),
    /// Input bytes tagged with a monotonically increasing sequence number.
    Input { sequence: u64, bytes: Vec<u8> },
    /// Confirms the exact number of bytes accepted by the child input pipe.
    CreditAck { sequence: u64, bytes: u32 },
    /// Changes the pseudo-console dimensions.
    Resize { cols: u16, rows: u16 },
    /// Requests orderly pseudo-console and child teardown.
    Shutdown,
    /// Reports that the helper has finished its session.
    Exited { code: i32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FrameKind {
    Output = 1,
    Input = 2,
    CreditAck = 3,
    Resize = 4,
    Shutdown = 5,
    Exited = 6,
}

/// Runs the helper protocol when the early application entry point sees its switch.
///
/// `args` may contain the process executable as its first element or may start at the first option.
pub fn maybe_run_pty_helper_from_args(args: &[String]) -> Option<Result<i32, HelperError>> {
    let index = if args.first().is_some_and(|arg| arg == HELPER_SWITCH) {
        Some(0)
    } else if args.get(1).is_some_and(|arg| arg == HELPER_SWITCH) {
        Some(1)
    } else {
        None
    }?;
    Some(run_helper(&args[index + 1..]))
}

/// Spawns the current executable in helper mode and supervises its framed stream.
#[derive(Debug)]
pub struct PtyHelperClient {
    child: Option<Child>,
    input: Option<ChildStdin>,
    events: Receiver<Result<HelperMessage, HelperError>>,
    reader: Option<JoinHandle<()>>,
    stopped: bool,
}

impl PtyHelperClient {
    /// Starts `current_exe --kode-pty-helper` with a shell command and initial dimensions.
    pub fn spawn(command: &str, cols: u16, rows: u16) -> Result<Self, HelperError> {
        Self::spawn_in(command, cols, rows, None)
    }

    /// Starts `current_exe --kode-pty-helper` in an optional validated working directory.
    pub fn spawn_in(
        command: &str,
        cols: u16,
        rows: u16,
        working_dir: Option<&Path>,
    ) -> Result<Self, HelperError> {
        let mut process = Command::new(env::current_exe()?);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            process.creation_flags(0x0800_0000);
        }
        process
            .arg(HELPER_SWITCH)
            .arg("--command")
            .arg(command)
            .arg("--cols")
            .arg(cols.max(1).to_string())
            .arg("--rows")
            .arg(rows.max(1).to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(dir) = crate::resolve_working_dir(working_dir) {
            process.current_dir(&dir);
            if let Some(text) = dir.to_str() {
                process.arg("--cwd").arg(text);
            }
        }
        Self::from_command(process)
    }

    #[cfg(test)]
    pub(crate) fn spawn_crashing_for_test() -> Result<Self, HelperError> {
        #[cfg(windows)]
        let mut command = {
            let mut command = Command::new("cmd.exe");
            command.args(["/d", "/c", "exit", "7"]);
            command
        };
        #[cfg(not(windows))]
        let mut command = {
            let mut command = Command::new("sh");
            command.args(["-c", "exit 7"]);
            command
        };
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        Self::from_command(command)
    }

    fn from_command(mut command: Command) -> Result<Self, HelperError> {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let mut child = command.spawn()?;
        let Some(input) = child.stdin.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(HelperError::Protocol(
                "helper stdin was not piped".to_owned(),
            ));
        };
        let Some(mut output) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(HelperError::Protocol(
                "helper stdout was not piped".to_owned(),
            ));
        };
        let (sender, events) = mpsc::channel();
        let reader = thread::Builder::new()
            .name("kode-pty-helper-reader".to_owned())
            .spawn(move || {
                loop {
                    match read_message(&mut output) {
                        Ok(message) => {
                            let exited = matches!(message, HelperMessage::Exited { .. });
                            if sender.send(Ok(message)).is_err() || exited {
                                break;
                            }
                        }
                        Err(error) => {
                            let _ = sender.send(Err(error));
                            break;
                        }
                    }
                }
            })?;
        Ok(Self {
            child: Some(child),
            input: Some(input),
            events,
            reader: Some(reader),
            stopped: false,
        })
    }

    /// Sends one bounded input frame to the helper.
    pub fn send_input(&mut self, sequence: u64, bytes: &[u8]) -> Result<(), HelperError> {
        if bytes.is_empty() || bytes.len() > INPUT_CHUNK_BYTES {
            return Err(HelperError::Protocol(
                "input frame size is outside 1..=65536".to_owned(),
            ));
        }
        let mut payload = Vec::with_capacity(8 + bytes.len());
        payload.extend_from_slice(&sequence.to_le_bytes());
        payload.extend_from_slice(bytes);
        self.send(FrameKind::Input, &payload)
    }

    /// Sends a checked resize command to the helper.
    pub fn resize(&mut self, cols: u16, rows: u16) -> Result<(), HelperError> {
        let mut payload = Vec::with_capacity(4);
        payload.extend_from_slice(&cols.max(1).to_le_bytes());
        payload.extend_from_slice(&rows.max(1).to_le_bytes());
        self.send(FrameKind::Resize, &payload)
    }

    /// Reads the next output, acknowledgement, exit, or framing fault without blocking.
    pub fn try_event(&self) -> Result<Option<HelperMessage>, HelperError> {
        match self.events.try_recv() {
            Ok(Ok(message)) => Ok(Some(message)),
            Ok(Err(error)) => Err(error),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(HelperError::Protocol(
                "helper output stream closed without an Exited frame".to_owned(),
            )),
        }
    }

    /// Shuts down the helper, then kills and reaps it if it ignores the bounded grace period.
    pub fn shutdown(&mut self) -> Result<(), HelperError> {
        if self.stopped {
            return Ok(());
        }
        self.stopped = true;
        let _ = self.send(FrameKind::Shutdown, &[]);
        self.input.take();
        if let Some(child) = self.child.as_mut() {
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                if child.try_wait()?.is_some() {
                    break;
                }
                if Instant::now() >= deadline {
                    child.kill()?;
                    let _ = child.wait()?;
                    break;
                }
                thread::sleep(Duration::from_millis(5));
            }
        }
        self.child.take();
        if let Some(reader) = self.reader.take() {
            reader
                .join()
                .map_err(|_| HelperError::Protocol("helper reader panicked".to_owned()))?;
        }
        Ok(())
    }

    fn send(&mut self, kind: FrameKind, payload: &[u8]) -> Result<(), HelperError> {
        let Some(input) = self.input.as_mut() else {
            return Err(HelperError::Protocol("helper input is closed".to_owned()));
        };
        write_message(input, kind, payload)
    }
}

impl Drop for PtyHelperClient {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

fn run_helper(args: &[String]) -> Result<i32, HelperError> {
    let command = argument_value(args, "--command").unwrap_or_else(default_shell);
    let cols = argument_value(args, "--cols")
        .and_then(|value| value.parse().ok())
        .unwrap_or(80_u16);
    let rows = argument_value(args, "--rows")
        .and_then(|value| value.parse().ok())
        .unwrap_or(24_u16);
    let cwd = argument_value(args, "--cwd").map(PathBuf::from);
    let mut pty = ConPty::spawn_in(&command, cols.max(1), rows.max(1), cwd.as_deref())?;
    let (sender, receiver) = mpsc::channel();
    let input_reader = thread::Builder::new()
        .name("kode-pty-helper-input".to_owned())
        .spawn(move || {
            let stdin = io::stdin();
            let mut input = stdin.lock();
            loop {
                match read_message(&mut input) {
                    Ok(message) => {
                        let done = matches!(message, HelperMessage::Shutdown);
                        if sender.send(Ok(message)).is_err() || done {
                            break;
                        }
                    }
                    Err(error) => {
                        let _ = sender.send(Err(error));
                        break;
                    }
                }
            }
        })?;
    let stdout = io::stdout();
    let mut output = stdout.lock();
    let mut buffer = [0_u8; 16 * 1024];
    let mut pending = VecDeque::<(u64, Vec<u8>, usize)>::new();
    let mut shutdown = false;
    while !shutdown {
        for event in receiver.try_iter() {
            match event? {
                HelperMessage::Input { sequence, bytes } => pending.push_back((sequence, bytes, 0)),
                HelperMessage::Resize { cols, rows } => pty.resize(cols, rows)?,
                HelperMessage::Shutdown => shutdown = true,
                _ => return Err(HelperError::Protocol("unexpected parent frame".to_owned())),
            }
        }
        for _ in 0..8 {
            let count = pty.try_read(&mut buffer)?;
            if count == 0 {
                break;
            }
            write_message(&mut output, FrameKind::Output, &buffer[..count])?;
        }
        if let Some((sequence, bytes, offset)) = pending.front_mut() {
            match pty.write_bytes(&bytes[*offset..]) {
                Ok(0) => shutdown = true,
                Ok(count) => {
                    *offset += count;
                    if *offset == bytes.len() {
                        let sequence = *sequence;
                        let length = u32::try_from(bytes.len()).map_err(|_| {
                            HelperError::Protocol("input acknowledgement overflow".to_owned())
                        })?;
                        pending.pop_front();
                        let mut ack = Vec::with_capacity(12);
                        ack.extend_from_slice(&sequence.to_le_bytes());
                        ack.extend_from_slice(&length.to_le_bytes());
                        write_message(&mut output, FrameKind::CreditAck, &ack)?;
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(HelperError::Io(error)),
            }
        }
        thread::sleep(Duration::from_millis(1));
    }
    let _ = pty.shutdown();
    write_message(&mut output, FrameKind::Exited, &0_i32.to_le_bytes())?;
    let _ = input_reader.join();
    Ok(0)
}

fn default_shell() -> String {
    if cfg!(windows) {
        "cmd.exe".to_owned()
    } else {
        "sh".to_owned()
    }
}

fn argument_value(args: &[String], name: &str) -> Option<String> {
    let index = args.iter().position(|arg| arg == name)?;
    args.get(index + 1).cloned()
}

fn read_message(reader: &mut impl Read) -> Result<HelperMessage, HelperError> {
    let mut header = [0_u8; HEADER_BYTES];
    reader.read_exact(&mut header)?;
    if header[..4] != MAGIC {
        return Err(HelperError::Protocol("invalid frame magic".to_owned()));
    }
    let version = u16::from_le_bytes([header[4], header[5]]);
    if version != VERSION {
        return Err(HelperError::Protocol(format!(
            "unsupported frame version {version}"
        )));
    }
    let kind = decode_kind(u16::from_le_bytes([header[6], header[7]]))?;
    let length = u32::from_le_bytes([header[8], header[9], header[10], header[11]]) as usize;
    if length > MAX_FRAME_BYTES {
        return Err(HelperError::Protocol("frame exceeds 1 MiB".to_owned()));
    }
    let mut payload = vec![0_u8; length];
    reader.read_exact(&mut payload)?;
    decode_payload(kind, &payload)
}

fn write_message(
    writer: &mut impl Write,
    kind: FrameKind,
    payload: &[u8],
) -> Result<(), HelperError> {
    if payload.len() > MAX_FRAME_BYTES {
        return Err(HelperError::Protocol("frame exceeds 1 MiB".to_owned()));
    }
    let length = u32::try_from(payload.len())
        .map_err(|_| HelperError::Protocol("frame length overflow".to_owned()))?;
    writer.write_all(&MAGIC)?;
    writer.write_all(&VERSION.to_le_bytes())?;
    writer.write_all(&(kind as u16).to_le_bytes())?;
    writer.write_all(&length.to_le_bytes())?;
    writer.write_all(payload)?;
    writer.flush()?;
    Ok(())
}

fn decode_kind(value: u16) -> Result<FrameKind, HelperError> {
    match value {
        1 => Ok(FrameKind::Output),
        2 => Ok(FrameKind::Input),
        3 => Ok(FrameKind::CreditAck),
        4 => Ok(FrameKind::Resize),
        5 => Ok(FrameKind::Shutdown),
        6 => Ok(FrameKind::Exited),
        _ => Err(HelperError::Protocol("unknown frame kind".to_owned())),
    }
}

fn decode_payload(kind: FrameKind, payload: &[u8]) -> Result<HelperMessage, HelperError> {
    let sequence = || read_u64(payload);
    match kind {
        FrameKind::Output => Ok(HelperMessage::Output(payload.to_vec())),
        FrameKind::Input if payload.len() > 8 => Ok(HelperMessage::Input {
            sequence: sequence()?,
            bytes: payload[8..].to_vec(),
        }),
        FrameKind::CreditAck if payload.len() == 12 => Ok(HelperMessage::CreditAck {
            sequence: sequence()?,
            bytes: u32::from_le_bytes(payload[8..12].try_into().map_err(|_| {
                HelperError::Protocol("invalid acknowledgement payload".to_owned())
            })?),
        }),
        FrameKind::Resize if payload.len() == 4 => Ok(HelperMessage::Resize {
            cols: u16::from_le_bytes([payload[0], payload[1]]).max(1),
            rows: u16::from_le_bytes([payload[2], payload[3]]).max(1),
        }),
        FrameKind::Shutdown if payload.is_empty() => Ok(HelperMessage::Shutdown),
        FrameKind::Exited if payload.len() == 4 => Ok(HelperMessage::Exited {
            code: i32::from_le_bytes(
                payload
                    .try_into()
                    .map_err(|_| HelperError::Protocol("invalid exit payload".to_owned()))?,
            ),
        }),
        _ => Err(HelperError::Protocol(
            "invalid frame payload length".to_owned(),
        )),
    }
}

fn read_u64(payload: &[u8]) -> Result<u64, HelperError> {
    let bytes: [u8; 8] = payload
        .get(..8)
        .ok_or_else(|| HelperError::Protocol("frame payload is too short".to_owned()))?
        .try_into()
        .map_err(|_| HelperError::Protocol("invalid sequence payload".to_owned()))?;
    Ok(u64::from_le_bytes(bytes))
}

#[cfg(test)]
mod tests;
