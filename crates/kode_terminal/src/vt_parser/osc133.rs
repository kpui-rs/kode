// @author kongweiguang
#![deny(unsafe_code)]

//! Shell-integration `OSC 133` (`A`/`B`/`C`/`D[;exit]`) event types and parser.

/// Shell integration event parsed from `OSC 133` (`A`/`B`/`C`/`D[;exit]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Osc133Event {
    /// `OSC 133;A` — prompt start.
    PromptStart,
    /// `OSC 133;B` — command input start.
    CommandStart,
    /// `OSC 133;C` — command execution / output start.
    OutputStart,
    /// `OSC 133;D[;exit_code]` — command completed.
    CommandFinished {
        /// Exit status code reported by the shell, when present.
        exit_code: Option<i32>,
    },
}

/// Parses an `OSC 133` shell-integration payload (`A`, `B`, `C`, `D[;exit]`).
#[must_use]
pub(super) fn parse_osc_133(payload: &str) -> Option<Osc133Event> {
    let mut parts = payload.split(';');
    match parts.next()? {
        "A" => Some(Osc133Event::PromptStart),
        "B" => Some(Osc133Event::CommandStart),
        "C" => Some(Osc133Event::OutputStart),
        "D" => {
            let exit_code = parts.next().and_then(|raw| raw.trim().parse::<i32>().ok());
            Some(Osc133Event::CommandFinished { exit_code })
        }
        _ => None,
    }
}
