// @author kongweiguang
#![deny(unsafe_code)]

//! DD-02 regression coverage: zero-idle-CPU ConPTY, backpressure, wake coalescing, and reaping.

use super::TerminalSession;
use crate::manager::{TerminalSessionManager, TerminalSessionMetadata};
use crate::{GridDelta, TERM_ATTR_WIDE_SPACER};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

fn delta_text(delta: &GridDelta) -> String {
    let mut text = String::new();
    for slot in 0..delta.dirty_rows().len() {
        if let Some(cells) = delta.dirty_row_cells(slot) {
            for cell in cells {
                if cell.attr_flags & TERM_ATTR_WIDE_SPACER == 0
                    && cell.scalar_or_cluster_id & 0x8000_0000 == 0
                    && let Some(ch) = char::from_u32(cell.scalar_or_cluster_id)
                {
                    text.push(ch);
                }
            }
            text.push('\n');
        }
    }
    text
}

#[cfg(windows)]
fn conpty_unsupported(error: &std::io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(50 | 120 | -2_147_024_846 | -2_147_467_263)
    ) || error.kind() == std::io::ErrorKind::Unsupported
}

#[cfg(windows)]
fn pwsh_command() -> String {
    let shells = crate::detect_available_shells();
    if let Some((_, path)) = shells
        .iter()
        .find(|(label, _)| label.to_ascii_lowercase().contains("powershell 7"))
        .or_else(|| shells.iter().find(|(label, _)| label.to_ascii_lowercase().contains("pwsh")))
    {
        return format!("\"{path}\" -NoLogo -NoProfile");
    }
    "powershell.exe -NoLogo -NoProfile".to_owned()
}

#[cfg(windows)]
fn wait_for_marker(session: &TerminalSession, marker: &str, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    let mut seen = String::new();
    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if let Some(delta) = session.wait_for_delta(remaining.min(Duration::from_millis(200))) {
            seen.push_str(&delta_text(&delta));
            if seen.contains(marker) {
                return true;
            }
        }
    }
    false
}

/// Drains output until the shell is quiet for `quiet_for`.
#[cfg(windows)]
fn wait_for_idle_silence(session: &TerminalSession, quiet_for: Duration, max_wait: Duration) {
    let deadline = Instant::now() + max_wait;
    let mut last_output = Instant::now();
    while Instant::now() < deadline {
        if session.wait_for_delta(Duration::from_millis(100)).is_some() {
            last_output = Instant::now();
        } else if last_output.elapsed() >= quiet_for {
            break;
        }
    }
}

/// Spawns a real `PowerShell` prompt, waits until idle, and verifies literally zero worker wakes.
#[cfg(windows)]
#[test]
fn conpty_idle_zero_wakeups_after_shell_prompt() {
    let session = match TerminalSession::spawn_conpty(pwsh_command(), 120, 30, Arc::new(|| {})) {
        Ok(session) => session,
        Err(error) if conpty_unsupported(&error) => return,
        Err(error) => panic!("ConPTY spawn failed unexpectedly: {error}"),
    };
    session
        .feed_bytes(b"Write-Output KODE_IDLE_READY\r\n")
        .expect("send idle marker");
    assert!(
        wait_for_marker(&session, "KODE_IDLE_READY", Duration::from_secs(12)),
        "shell did not emit KODE_IDLE_READY marker"
    );
    wait_for_idle_silence(&session, Duration::from_millis(500), Duration::from_secs(4));

    let wake_before = session.worker_wake_count();
    std::thread::sleep(Duration::from_secs(3));
    let wake_after = session.worker_wake_count();
    let wake_delta = wake_after.saturating_sub(wake_before);

    session.shutdown().expect("shutdown idle ConPTY");
    assert!(session.is_worker_joined());
    assert_eq!(
        wake_delta, 0,
        "expected 0 worker wakeups during 3 s idle prompt window, got {wake_delta}"
    );
}

/// Verifies manager wake coalescing emits exactly one wake per burst (no double wake).
#[test]
fn conpty_burst_backpressure_and_single_coalesced_wake() {
    let wake_count = Arc::new(AtomicUsize::new(0));
    let wake_target = Arc::clone(&wake_count);
    let manager = TerminalSessionManager::new(Arc::new(move || {
        wake_target.fetch_add(1, Ordering::AcqRel);
    }));
    let id = manager.spawn_session_async_with_factory(
        TerminalSessionMetadata::new("wake-check", ""),
        |wake| Ok(TerminalSession::loopback_for_tests(80, 24, wake)),
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    while manager.session(id).is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(2));
    }
    let session = manager.session(id).expect("session started");
    let _ = session.wait_for_delta(Duration::from_secs(1));
    manager.begin_drain();
    let before = wake_count.load(Ordering::Acquire);
    session.feed_bytes(b"hello-coalesced").expect("feed bytes");
    let _ = session.wait_for_delta(Duration::from_secs(1));
    assert_eq!(
        wake_count.load(Ordering::Acquire) - before,
        1,
        "publish must wake UI exactly once via coalesced latch, not wake()+emit()"
    );
    manager.shutdown_all();
    assert!(manager.wait_all_for_shutdown(Duration::from_secs(3)));
}

/// Verifies closing a terminal running a child process returns fast and reaps the child tree.
#[cfg(windows)]
#[test]
fn conpty_close_reaps_child_tree_without_blocking() {
    let mut pty = match crate::ConPty::spawn(pwsh_command().as_str(), 120, 30) {
        Ok(pty) => pty,
        Err(error) if conpty_unsupported(&error) => return,
        Err(error) => panic!("ConPTY spawn failed unexpectedly: {error}"),
    };
    pty.write_bytes(b"ping.exe -n 60 127.0.0.1\r\n")
        .expect("launch long-lived ping child");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !pty.has_foreground_child() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    let pids = pty.process_tree_pids();
    assert!(
        pids.len() >= 2,
        "expected shell + ping.exe child process in process tree before shutdown, got {pids:?}"
    );
    assert!(pty.has_foreground_child());

    let started = Instant::now();
    pty.shutdown().expect("shutdown busy ConPTY");
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_millis(200),
        "shutdown blocked for {elapsed:?} (limit 200 ms)"
    );
    assert!(!pty.has_foreground_child());

    // Confirm every PID in the job tree exits promptly after TerminateJobObject.
    let reap_deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < reap_deadline {
        let alive = pids.iter().any(|pid| process_is_alive(*pid));
        if !alive {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let survivors: Vec<u32> = pids.into_iter().filter(|pid| process_is_alive(*pid)).collect();
    assert!(
        survivors.is_empty(),
        "expected zero surviving processes after ConPTY shutdown, found {survivors:?}"
    );
}

#[cfg(windows)]
fn process_is_alive(pid: u32) -> bool {
    std::process::Command::new("tasklist.exe")
        .args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .output()
        .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).contains(&pid.to_string()))
}

/// Verifies on-demand foreground detection reports false at idle prompt and true for a child.
#[cfg(windows)]
#[test]
fn foreground_process_detection_reports_busy_shell_child() {
    let session = match TerminalSession::spawn_conpty(pwsh_command(), 120, 30, Arc::new(|| {})) {
        Ok(session) => session,
        Err(error) if conpty_unsupported(&error) => return,
        Err(error) => panic!("ConPTY spawn failed unexpectedly: {error}"),
    };
    session
        .feed_bytes(b"Write-Output KODE_FG_IDLE\r\n")
        .expect("send idle marker");
    assert!(
        wait_for_marker(&session, "KODE_FG_IDLE", Duration::from_secs(12)),
        "shell did not emit KODE_FG_IDLE"
    );
    wait_for_idle_silence(&session, Duration::from_millis(300), Duration::from_secs(3));
    assert!(
        !session.has_foreground_child(),
        "idle shell prompt must report no foreground child"
    );

    session
        .feed_bytes(b"ping.exe -n 30 127.0.0.1\r\n")
        .expect("spawn child process");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut seen = String::new();
    while !session.has_foreground_child() && Instant::now() < deadline {
        if let Some(delta) = session.wait_for_delta(Duration::from_millis(50)) {
            seen.push_str(&delta_text(&delta));
        }
    }
    let has_child = session.has_foreground_child();
    session.shutdown().expect("cleanup busy shell");
    assert!(
        has_child,
        "running ping.exe child must report busy foreground child; output was:\n{seen}"
    );
    assert!(!session.has_foreground_child());
}

/// Verifies DEC mode 2026 defers intermediate frames and flushes on end or 150 ms timeout.
#[test]
fn mode_2026_sync_output_defers_and_times_out() {
    let session = TerminalSession::loopback_for_tests(40, 8, Arc::new(|| {}));
    let _ = session.wait_for_delta(Duration::from_secs(1));

    session
        .feed_bytes(b"\x1b[?2026hHOLD_ME")
        .expect("begin sync output");
    assert!(
        session.wait_for_delta(Duration::from_millis(30)).is_none(),
        "mode 2026 must hold frame past normal 4.17 ms interval"
    );
    let timed_out = session
        .wait_for_delta(Duration::from_millis(300))
        .expect("mode 2026 must flush after ~150 ms grace period");
    assert!(delta_text(&timed_out).contains("HOLD_ME"));

    // Closing mode 2026 publishes promptly without waiting for timeout.
    session
        .feed_bytes(b"\x1b[?2026lFLUSH_NOW")
        .expect("end sync output");
    let flushed = session
        .wait_for_delta(Duration::from_millis(50))
        .expect("ending mode 2026 must flush promptly");
    assert!(delta_text(&flushed).contains("FLUSH_NOW"));

    session.shutdown().expect("shutdown loopback session");
}
