// @author kongweiguang

//! Framed stdio transport for the single-binary reference extension process.

use std::collections::BTreeSet;
use std::process::ChildStdin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use kode_core::services::{
    ProcessHandle, ProcessPolicy, ProcessSpec, ProcessSupervisor, RequestId,
};

use super::super::{CancellationToken, PluginRpcTransport};
use super::supervisor::{NativeProcessSupervisor, ProcessOutput, ProcessOutputKind};
use crate::plugin_host::error::PluginHostError;
use crate::plugin_host::rpc::{
    IncomingFrame, PluginRpcRequest, PluginRpcResponse, read_response_frame, write_request_frame,
};

/// One serialized pair of child pipes; a single RPC owns both through its response.
#[derive(Debug)]
struct ProcessPipes {
    input: ChildStdin,
    output: ProcessOutput,
}

/// Single-binary child transport with independent process kill and pipe ownership.
#[derive(Debug)]
pub struct StdioSubprocessTransport {
    supervisor: Arc<NativeProcessSupervisor>,
    handle: AtomicU64,
    spec: ProcessSpec,
    pipes: Mutex<ProcessPipes>,
    active: Mutex<BTreeSet<RequestId>>,
}

impl StdioSubprocessTransport {
    /// Spawns the current `kode` executable in its earliest reference-plugin mode.
    pub fn spawn_reference_plugin() -> Result<Self, PluginHostError> {
        let executable = std::env::current_exe().map_err(|_| PluginHostError::TransportClosed)?;
        let spec = ProcessSpec {
            executable: executable.to_string_lossy().into_owned(),
            arguments: vec!["--kode-ext-reference-plugin".to_owned()],
        };
        Self::spawn(spec)
    }

    /// Spawns a supervised executable with separate arguments and no shell intermediary.
    pub fn spawn(spec: ProcessSpec) -> Result<Self, PluginHostError> {
        Self::spawn_with_output(spec, ProcessOutputKind::Stdout)
    }

    /// Starts a process and moves its piped stdin and protocol output into one transport.
    fn spawn_with_output(
        spec: ProcessSpec,
        output_kind: ProcessOutputKind,
    ) -> Result<Self, PluginHostError> {
        let supervisor = Arc::new(NativeProcessSupervisor::new(output_kind));
        let handle = supervisor.start(&spec)?;
        let (input, output) = match supervisor.take_stdio(handle) {
            Ok(pipes) => pipes,
            Err(error) => {
                let _ = supervisor.terminate(handle);
                return Err(error.into());
            }
        };
        Ok(Self {
            supervisor,
            handle: AtomicU64::new(handle.raw()),
            spec,
            pipes: Mutex::new(ProcessPipes { input, output }),
            active: Mutex::new(BTreeSet::new()),
        })
    }

    /// Spawns this test binary as an ignored libtest child and reserves stderr for RPC bytes.
    #[cfg(test)]
    pub(super) fn spawn_test_harness() -> Result<Self, PluginHostError> {
        let executable = std::env::current_exe().map_err(|_| PluginHostError::TransportClosed)?;
        let spec = ProcessSpec {
            executable: executable.to_string_lossy().into_owned(),
            arguments: vec![
                "--exact".to_owned(),
                "plugin_host::process_tests::reference_plugin_child_mode".to_owned(),
                "--ignored".to_owned(),
                "--nocapture".to_owned(),
            ],
        };
        Self::spawn_with_output(spec, ProcessOutputKind::Stderr)
    }

    /// Kills the OS child while leaving its supervisor slot available for a budgeted restart.
    #[cfg(test)]
    pub fn crash_child(&self) -> Result<(), PluginHostError> {
        self.supervisor
            .kill_for_cancellation(self.current_handle())
            .map_err(Into::into)
    }

    /// Exchanges one request under a five-second deadline and validates the matching response.
    fn exchange_with_deadline(
        &self,
        request: &PluginRpcRequest,
        cancellation: &CancellationToken,
        pipes: &mut ProcessPipes,
    ) -> Result<PluginRpcResponse, PluginHostError> {
        if cancellation.is_cancelled() {
            return Err(PluginHostError::Cancelled);
        }
        write_request_frame(&mut pipes.input, request)?;
        let timed_out = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        let timeout_flag = Arc::clone(&timed_out);
        let finish_flag = Arc::clone(&finished);
        let supervisor = Arc::clone(&self.supervisor);
        let handle = self.current_handle();
        let timeout = ProcessPolicy::default().heartbeat_timeout();
        let timer = thread::Builder::new()
            .name("kode-extension-heartbeat-deadline".to_owned())
            .spawn(move || {
                let started = Instant::now();
                while started.elapsed() < timeout && !finish_flag.load(Ordering::Acquire) {
                    thread::sleep(Duration::from_millis(10));
                }
                if !finish_flag.load(Ordering::Acquire) {
                    timeout_flag.store(true, Ordering::Release);
                    let _ = supervisor.kill_for_cancellation(handle);
                }
            })
            .map_err(|_| {
                PluginHostError::Process(kode_core::services::ProcessError::HostFailure)
            })?;
        let response = loop {
            if cancellation.is_cancelled() {
                break Err(PluginHostError::Cancelled);
            }
            match read_response_frame(&mut pipes.output)? {
                Some(IncomingFrame::Heartbeat) => {
                    self.supervisor.mark_heartbeat(handle);
                }
                Some(IncomingFrame::Response(response)) => {
                    if response.request_id() != request.request_id() {
                        break Err(PluginHostError::ProtocolViolation);
                    }
                    if cancellation.is_cancelled() {
                        break Err(PluginHostError::Cancelled);
                    }
                    break Ok(response);
                }
                None => break Err(PluginHostError::TransportClosed),
            }
        };
        finished.store(true, Ordering::Release);
        let _ = timer.join();
        if timed_out.load(Ordering::Acquire) {
            return Err(PluginHostError::HeartbeatTimeout);
        }
        if response.is_ok() {
            self.supervisor.mark_heartbeat(handle);
        }
        response
    }

    /// Returns the current handle after a process restart.
    fn current_handle(&self) -> ProcessHandle {
        ProcessHandle::new(self.handle.load(Ordering::Acquire))
    }
}

impl PluginRpcTransport for StdioSubprocessTransport {
    /// Writes one request and drains heartbeats until its matching response arrives.
    fn exchange(
        &self,
        request: &PluginRpcRequest,
        cancellation: &CancellationToken,
    ) -> Result<PluginRpcResponse, PluginHostError> {
        {
            let mut active = lock(&self.active);
            if !active.insert(request.request_id()) {
                return Err(PluginHostError::ProtocolViolation);
            }
        }
        let _marker = ActiveRequestMarker {
            active: &self.active,
            request_id: request.request_id(),
        };
        let mut pipes = lock(&self.pipes);
        self.exchange_with_deadline(request, cancellation, &mut pipes)
    }

    /// Kills the child only while the matching request still owns the pipe transaction.
    fn cancel(&self, request_id: RequestId) {
        if lock(&self.active).contains(&request_id) {
            let _ = self.supervisor.kill_for_cancellation(self.current_handle());
        }
    }

    /// Restarts the exact child command under both frozen restart-budget contracts.
    fn restart(&self) -> Result<(), PluginHostError> {
        if !lock(&self.active).is_empty() {
            return Err(PluginHostError::SessionUnavailable);
        }
        let old_handle = self.current_handle();
        let new_handle = self.supervisor.restart(old_handle, &self.spec)?;
        let (input, output) = self.supervisor.take_stdio(new_handle)?;
        *lock(&self.pipes) = ProcessPipes { input, output };
        self.handle.store(new_handle.raw(), Ordering::Release);
        Ok(())
    }

    /// Returns process heartbeat age from the frozen supervisor contract.
    fn heartbeat_age(&self) -> Option<Duration> {
        self.supervisor.heartbeat_age(self.current_handle()).ok()
    }

    /// Checks the OS process handle and reports only a coarse alive state.
    fn is_alive(&self) -> bool {
        self.supervisor.is_alive(self.current_handle())
    }
}

impl Drop for StdioSubprocessTransport {
    /// Terminates and reaps the child when its owning host is dropped.
    fn drop(&mut self) {
        let _ = self.supervisor.terminate(self.current_handle());
    }
}

/// Removes an in-flight id even when transport or commit returns an early error.
struct ActiveRequestMarker<'a> {
    active: &'a Mutex<BTreeSet<RequestId>>,
    request_id: RequestId,
}

impl Drop for ActiveRequestMarker<'_> {
    /// Releases the per-process serialized request identity.
    fn drop(&mut self) {
        lock(self.active).remove(&self.request_id);
    }
}

/// Recovers process pipe state if a transport worker panicked while holding a lock.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}
