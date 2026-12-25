// @author kongweiguang

//! Portable PTY validation, argv splitting, and poll-event classification helpers.

use std::io;

/// Error class produced by portable PTY validation and Unix I/O mapping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnixPtyError {
    InvalidDimensions,
    InvalidCommand,
    WouldBlock,
    EndOfStream,
    Native(Option<i32>),
}

impl UnixPtyError {
    /// Maps platform error numbers without depending on Unix constants in portable code.
    #[must_use]
    pub fn from_os_error(code: Option<i32>, would_block: i32, io_closed: i32) -> Self {
        match code {
            Some(value) if value == would_block => Self::WouldBlock,
            Some(value) if value == io_closed => Self::EndOfStream,
            _ => Self::Native(code),
        }
    }

    /// Converts the portable error class into the standard I/O error API.
    #[must_use]
    pub fn into_io_error(self) -> io::Error {
        match self {
            Self::InvalidDimensions => io::Error::new(
                io::ErrorKind::InvalidInput,
                "PTY dimensions must be positive",
            ),
            Self::InvalidCommand => {
                io::Error::new(io::ErrorKind::InvalidInput, "invalid PTY shell command")
            }
            Self::WouldBlock => io::ErrorKind::WouldBlock.into(),
            Self::EndOfStream => io::ErrorKind::UnexpectedEof.into(),
            Self::Native(Some(code)) => io::Error::from_raw_os_error(code),
            Self::Native(None) => io::Error::other("Unix PTY operation failed"),
        }
    }
}

/// Confirms that both PTY dimensions are in the supported `u16` range.
pub fn validate_dimensions(cols: u16, rows: u16) -> Result<(), UnixPtyError> {
    (cols != 0 && rows != 0)
        .then_some(())
        .ok_or(UnixPtyError::InvalidDimensions)
}

/// Splits a command into argv words, using the configured shell for an empty command.
pub fn shell_argv(command: &str, default_shell: Option<&str>) -> Result<Vec<String>, UnixPtyError> {
    let words = split_argv(command)?;
    if !words.is_empty() {
        return Ok(words);
    }
    let shell = default_shell
        .filter(|value| !value.trim().is_empty())
        .unwrap_or("/bin/sh");
    if shell.contains('\0') {
        return Err(UnixPtyError::InvalidCommand);
    }
    Ok(vec![shell.to_owned()])
}

/// Parses shell-like quoting without expansion, substitution, or platform shell execution.
fn split_argv(source: &str) -> Result<Vec<String>, UnixPtyError> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut started = false;
    let mut characters = source.chars();
    while let Some(character) = characters.next() {
        if character == '\0' {
            return Err(UnixPtyError::InvalidCommand);
        }
        match quote {
            Some(mark) if character == mark => quote = None,
            Some('"') if character == '\\' => {
                word.push(characters.next().ok_or(UnixPtyError::InvalidCommand)?);
            }
            Some(_) => word.push(character),
            None if character.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            None if character == '\'' || character == '"' => {
                quote = Some(character);
                started = true;
            }
            None if character == '\\' => {
                word.push(characters.next().ok_or(UnixPtyError::InvalidCommand)?);
                started = true;
            }
            None => {
                word.push(character);
                started = true;
            }
        }
    }
    if quote.is_some() {
        return Err(UnixPtyError::InvalidCommand);
    }
    if started {
        words.push(word);
    }
    Ok(words)
}

/// Poll result used by the native non-blocking descriptor adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PollOutcome {
    Ready,
    Idle,
    Closed,
    Failed,
}

/// Classifies poll status using caller-provided POSIX event masks.
#[must_use]
pub const fn classify_poll(
    result: i32,
    events: i16,
    ready_mask: i16,
    closed_mask: i16,
    invalid_mask: i16,
) -> PollOutcome {
    match result < 0 || events & invalid_mask != 0 {
        true => PollOutcome::Failed,
        false if result == 0 => PollOutcome::Idle,
        false if events & ready_mask != 0 => PollOutcome::Ready,
        false if events & closed_mask != 0 => PollOutcome::Closed,
        false => PollOutcome::Idle,
    }
}
