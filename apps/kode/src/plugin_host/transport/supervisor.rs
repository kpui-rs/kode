// @author kongweiguang

//! Native implementation of the frozen process-supervisor contract.

use std::collections::BTreeMap;
use std::io;
#[cfg(test)]
use std::process::ChildStderr;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use kode_core::services::{
    ProcessError, ProcessHandle, ProcessPolicy, ProcessSpec, ProcessSupervisor, RestartBudget,
};

/// Output stream selected for the RPC protocol frame reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ProcessOutputKind {
    /// Production helper frames use the single binary's stdout pipe.
    Stdout,
    /// The Rust test harness reserves stderr for test-child protocol frames.
    #[cfg(test)]
    Stderr,
}

/// Child output stream erased only across the stdout and stderr transport modes.
#[derive(Debug)]
pub(super) enum ProcessOutput {
    /// Production helper stdout stream.
    Stdout(ChildStdout),
    /// Test harness protocol stderr stream.
    #[cfg(test)]
    Stderr(ChildStderr),
}

impl io::Read for ProcessOutput {
    /// Reads bytes from the configured child protocol stream.
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Stdout(stream) => io::Read::read(stream, output),
            #[cfg(test)]
            Self::Stderr(stream) => io::Read::read(stream, output),
        }
    }
}

/// Process state retained until the supervisor has waited for child exit.
#[derive(Debug)]
struct ProcessRecord {
    child: Child,
    input: Option<ChildStdin>,
    output: Option<ProcessOutput>,
    last_heartbeat: Instant,
}

/// Supervised children and the shared frozen restart budget.
#[derive(Debug)]
struct SupervisorState {
    next_handle: u64,
    processes: BTreeMap<ProcessHandle, ProcessRecord>,
    restart_budget: RestartBudget,
}

/// Safe OS process manager used by the reference plugin stdio transport.
#[derive(Debug)]
pub(super) struct NativeProcessSupervisor {
    output_kind: ProcessOutputKind,
    policy: ProcessPolicy,
    state: Mutex<SupervisorState>,
}

impl NativeProcessSupervisor {
    /// Creates a supervisor using the frozen three-per-minute and five-second policy.
    pub(super) fn new(output_kind: ProcessOutputKind) -> Self {
        let policy = ProcessPolicy::default();
        Self {
            output_kind,
            policy,
            state: Mutex::new(SupervisorState {
                next_handle: 1,
                processes: BTreeMap::new(),
                restart_budget: RestartBudget::new(policy),
            }),
        }
    }

    /// Transfers the one-time pipe handles to the framed RPC transport.
    pub(super) fn take_stdio(
        &self,
        handle: ProcessHandle,
    ) -> Result<(ChildStdin, ProcessOutput), ProcessError> {
        let mut state = lock(&self.state);
        let record = state
            .processes
            .get_mut(&handle)
            .ok_or(ProcessError::UnknownHandle)?;
        let input = record.input.take().ok_or(ProcessError::HostFailure)?;
        let output = record.output.take().ok_or(ProcessError::HostFailure)?;
        Ok((input, output))
    }

    /// Kills one active process while retaining its slot for a budgeted restart.
    pub(super) fn kill_for_cancellation(&self, handle: ProcessHandle) -> Result<(), ProcessError> {
        let mut state = lock(&self.state);
        let record = state
            .processes
            .get_mut(&handle)
            .ok_or(ProcessError::UnknownHandle)?;
        stop_child(&mut record.child)?;
        Ok(())
    }

    /// Records a validated response as the process's latest heartbeat.
    pub(super) fn mark_heartbeat(&self, handle: ProcessHandle) {
        if let Some(record) = lock(&self.state).processes.get_mut(&handle) {
            record.last_heartbeat = Instant::now();
        }
    }

    /// Checks whether a child is still active without exposing its process handle.
    pub(super) fn is_alive(&self, handle: ProcessHandle) -> bool {
        self.heartbeat_age(handle).is_ok()
    }

    /// Spawns one process with only the protocol streams piped and no shell intermediary.
    fn spawn_record(&self, spec: &ProcessSpec) -> Result<ProcessRecord, ProcessError> {
        let mut command = Command::new(&spec.executable);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // TOKEN-ALLOW: Win32 CREATE_NO_WINDOW process flag
        }
        command.args(&spec.arguments).stdin(Stdio::piped());
        match self.output_kind {
            ProcessOutputKind::Stdout => {
                command.stdout(Stdio::piped()).stderr(Stdio::null());
            }
            #[cfg(test)]
            ProcessOutputKind::Stderr => {
                command.stdout(Stdio::null()).stderr(Stdio::piped());
            }
        }
        let mut child = command.spawn().map_err(|_| ProcessError::HostFailure)?;
        let input = match child.stdin.take() {
            Some(input) => input,
            None => {
                let _ = stop_child(&mut child);
                return Err(ProcessError::HostFailure);
            }
        };
        let output = match self.output_kind {
            ProcessOutputKind::Stdout => child.stdout.take().map(ProcessOutput::Stdout),
            #[cfg(test)]
            ProcessOutputKind::Stderr => child.stderr.take().map(ProcessOutput::Stderr),
        };
        let Some(output) = output else {
            let _ = stop_child(&mut child);
            return Err(ProcessError::HostFailure);
        };
        Ok(ProcessRecord {
            child,
            input: Some(input),
            output: Some(output),
            last_heartbeat: Instant::now(),
        })
    }
}

impl ProcessSupervisor for NativeProcessSupervisor {
    /// Returns the frozen process restart and heartbeat limits.
    fn policy(&self) -> ProcessPolicy {
        self.policy
    }

    /// Starts one helper and gives it a stable supervisor-local handle.
    fn start(&self, spec: &ProcessSpec) -> Result<ProcessHandle, ProcessError> {
        let mut state = lock(&self.state);
        let handle = ProcessHandle::new(state.next_handle);
        state.next_handle = state
            .next_handle
            .checked_add(1)
            .ok_or(ProcessError::HostFailure)?;
        let record = self.spawn_record(spec)?;
        state.processes.insert(handle, record);
        Ok(handle)
    }

    /// Stops and relaunches one helper only after the frozen restart budget permits it.
    fn restart(
        &self,
        handle: ProcessHandle,
        spec: &ProcessSpec,
    ) -> Result<ProcessHandle, ProcessError> {
        let mut state = lock(&self.state);
        if !state.restart_budget.record_restart(Instant::now()) {
            return Err(ProcessError::PolicyRejected);
        }
        let Some(mut previous) = state.processes.remove(&handle) else {
            return Err(ProcessError::UnknownHandle);
        };
        stop_child(&mut previous.child)?;
        let record = self.spawn_record(spec)?;
        state.processes.insert(handle, record);
        Ok(handle)
    }

    /// Kills, waits for, and removes one helper process.
    fn terminate(&self, handle: ProcessHandle) -> Result<(), ProcessError> {
        let Some(mut record) = lock(&self.state).processes.remove(&handle) else {
            return Err(ProcessError::UnknownHandle);
        };
        stop_child(&mut record.child)
    }

    /// Returns the elapsed time since the last successful response or heartbeat.
    fn heartbeat_age(&self, handle: ProcessHandle) -> Result<Duration, ProcessError> {
        let mut state = lock(&self.state);
        let record = state
            .processes
            .get_mut(&handle)
            .ok_or(ProcessError::UnknownHandle)?;
        match record.child.try_wait() {
            Ok(Some(_)) => Err(ProcessError::UnknownHandle),
            Ok(None) => Ok(Instant::now().saturating_duration_since(record.last_heartbeat)),
            Err(_) => Err(ProcessError::HostFailure),
        }
    }
}

impl Drop for NativeProcessSupervisor {
    /// Reaps every child so dropping the host cannot leave a helper zombie.
    fn drop(&mut self) {
        let state = match self.state.get_mut() {
            Ok(state) => state,
            Err(poisoned) => poisoned.into_inner(),
        };
        for (_, mut record) in std::mem::take(&mut state.processes) {
            let _ = stop_child(&mut record.child);
        }
    }
}

/// Kills a live child if needed and waits until the operating system reaps it.
fn stop_child(child: &mut Child) -> Result<(), ProcessError> {
    match child.try_wait() {
        Ok(Some(_)) => Ok(()),
        Ok(None) => {
            if child.kill().is_err() && child.try_wait().ok().flatten().is_none() {
                return Err(ProcessError::HostFailure);
            }
            child
                .wait()
                .map(|_| ())
                .map_err(|_| ProcessError::HostFailure)
        }
        Err(_) => Err(ProcessError::HostFailure),
    }
}

/// Locks process state and retains a valid table after a poisoned helper thread.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}
