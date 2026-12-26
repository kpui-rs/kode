// @author kongweiguang
#![deny(unsafe_code)]

//! Profile-isolated loopback single-instance accept server with OS CSPRNG tokens
//! and `--wait` (`GIT_EDITOR`) EOF-release semantics.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::{
    ForwardRequest, InstanceLock, InstanceMode, decode_forward_request, escape_json,
    instance_lock_path, single_instance_key,
};

/// Generates a 128-bit lowercase-hex OS CSPRNG token for local IPC authentication.
pub(crate) fn csprng_instance_token() -> String {
    let mut bytes = [0_u8; 16];
    if kpui::os::fill_os_random_bytes(&mut bytes).is_ok() {
        let mut hex = String::with_capacity(32);
        for b in bytes {
            let _ = core::fmt::Write::write_fmt(&mut hex, format_args!("{b:02x}"));
        }
        return hex;
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0_u128, |d| d.as_nanos());
    format!("{:08x}-{nanos:032x}", std::process::id())
}

/// Incoming authenticated IPC request queued for the UI thread.
///
/// When `wait_stream` is `Some`, dropping it after the opened tab or window closes
/// unblocks the calling `kode --wait` / `GIT_EDITOR` process cleanly with exit code `0`.
#[allow(
    dead_code,
    reason = "Consumed by the live IPC dispatch queue and unit tests"
)]
pub(crate) struct PendingIpcRequest {
    pub(crate) req: ForwardRequest,
    pub(crate) wait_stream: Option<TcpStream>,
}

/// Live background single-instance server strictly scoped to one `user_data_dir` and mode.
pub(crate) struct SingleInstanceServer {
    lock_path: PathBuf,
    port: u16,
    stop: Arc<AtomicBool>,
    queue: Arc<Mutex<VecDeque<PendingIpcRequest>>>,
    accept_thread: Option<JoinHandle<()>>,
}

impl SingleInstanceServer {
    /// Binds `127.0.0.1:0`, writes `<user_data_dir>/instance.json`, and spawns the accept thread.
    pub(crate) fn start(user_data_dir: &Path, mode: InstanceMode) -> std::io::Result<Self> {
        fs::create_dir_all(user_data_dir)?;
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let lock = InstanceLock {
            port,
            token: csprng_instance_token(),
            mode,
            pid: std::process::id(),
        };
        let key = single_instance_key(user_data_dir, mode);
        let lock_path = instance_lock_path(user_data_dir);
        let payload = format!(
            "{{\"port\":{},\"token\":\"{}\",\"mode\":\"{}\",\"key\":\"{}\",\"pid\":{}}}\n",
            lock.port,
            escape_json(&lock.token),
            lock.mode.as_str(),
            escape_json(&key),
            lock.pid
        );
        let mut file = File::create(&lock_path)?;
        file.write_all(payload.as_bytes())?;
        file.sync_all()?;

        let stop = Arc::new(AtomicBool::new(false));
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let stop_bg = Arc::clone(&stop);
        let queue_bg = Arc::clone(&queue);
        let expected_token = lock.token;

        let accept_thread = thread::Builder::new()
            .name("kode-ipc-accept".to_owned())
            .spawn(move || {
                for incoming in listener.incoming() {
                    if stop_bg.load(Ordering::Relaxed) {
                        break;
                    }
                    let Ok(stream) = incoming else {
                        continue;
                    };
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                    let Ok(writer_clone) = stream.try_clone() else {
                        continue;
                    };
                    let mut reader = BufReader::new(stream);
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        continue;
                    }
                    let Some(req) = decode_forward_request(&line, &expected_token, mode) else {
                        continue;
                    };
                    let mut writer = writer_clone;
                    if writer.write_all(b"OK\n").is_err() || writer.flush().is_err() {
                        continue;
                    }
                    let wait_stream = req.wait.then_some(writer);
                    if let Ok(mut guard) = queue_bg.lock() {
                        guard.push_back(PendingIpcRequest { req, wait_stream });
                    }
                }
            })?;

        Ok(Self {
            lock_path,
            port,
            stop,
            queue,
            accept_thread: Some(accept_thread),
        })
    }

    /// Drains all authenticated IPC requests received since the previous poll.
    #[allow(
        dead_code,
        reason = "Polled from the native event loop hook during live IPC integration"
    )]
    pub(crate) fn drain_requests(&self) -> Vec<PendingIpcRequest> {
        let Ok(mut guard) = self.queue.lock() else {
            return Vec::new();
        };
        guard.drain(..).collect()
    }
}

impl Drop for SingleInstanceServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Nudge blocking `listener.accept()` so shutdown never hangs.
        let addr = SocketAddr::from(([127, 0, 0, 1], self.port));
        let _ = TcpStream::connect_timeout(&addr, Duration::from_millis(50));
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
        let _ = fs::remove_file(&self.lock_path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::{parse_path_location, try_forward_to_existing_instance};

    #[test]
    fn csprng_token_is_non_empty_and_unique() {
        let a = csprng_instance_token();
        let b = csprng_instance_token();
        assert!(a.len() >= 32);
        assert_ne!(a, b);
    }

    #[test]
    fn single_instance_server_accepts_wait_releases_on_drop_and_cleans_lockfile() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("kode-p72b-srv-{}-{nanos}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let server = SingleInstanceServer::start(&dir, InstanceMode::E2e)
            .unwrap_or_else(|e| panic!("server start failed: {e}"));
        let lock_file = instance_lock_path(&dir);
        assert!(lock_file.is_file());

        let dir_client = dir.clone();
        let client = thread::Builder::new()
            .name("kode-ipc-wait-client".to_owned())
            .spawn(move || {
                let target = parse_path_location("src/lib.rs:7:3");
                try_forward_to_existing_instance(
                    &dir_client,
                    InstanceMode::E2e,
                    &[target],
                    None,
                    true,
                )
            })
            .unwrap_or_else(|e| panic!("client spawn failed: {e}"));

        let mut received = Vec::new();
        for _ in 0..40 {
            received = server.drain_requests();
            if !received.is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(received.len(), 1);
        assert!(received[0].req.wait);
        assert_eq!(received[0].req.targets[0].line, Some(7));
        assert_eq!(received[0].req.targets[0].col, Some(3));

        // Dropping the wait stream must unblock the waiting client with Ok(true).
        drop(received);
        let forwarded = client
            .join()
            .unwrap_or_else(|_| panic!("client panicked"))
            .unwrap_or_else(|e| panic!("client forward failed: {e}"));
        assert!(forwarded);

        drop(server);
        assert!(!lock_file.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
