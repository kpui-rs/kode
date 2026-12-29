// @author kongweiguang

//! Worker transport specification, command channel messages, and startup bundles.

use super::super::PublishedState;
use super::super::credit::{CreditLedger, WriteReceipt};
use super::inbox;
use crate::PtyTransport;
#[cfg(test)]
use crate::helper::PtyHelperClient;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::SyncSender;
#[cfg(test)]
use std::time::Duration;

/// Transport to launch for one worker: deterministic loopback, native PTY, or helper process.
#[derive(Debug)]
pub(in crate::session) enum TransportSpec {
    Loopback,
    Pty {
        command: String,
        working_dir: Option<PathBuf>,
    },
    ConPty {
        command: String,
        working_dir: Option<PathBuf>,
        env: Vec<(String, String)>,
    },
    Helper {
        command: String,
        working_dir: Option<PathBuf>,
    },
    #[cfg(test)]
    LoopbackDelayed(Duration),
    #[cfg(test)]
    InjectedHelper(PtyHelperClient),
    InjectedPty(Box<dyn PtyTransport>),
}

/// Command accepted by the worker over its bounded input channel.
#[derive(Debug)]
pub(in crate::session) enum WorkerCommand {
    Write {
        sequence: u64,
        bytes: Vec<u8>,
        receipt: Arc<WriteReceipt>,
    },
    Resize {
        cols: u16,
        rows: u16,
    },
    RequestFullSync,
    Shutdown,
}

/// One native write still being drained into the pseudo-console input pipe.
pub(in crate::session) struct PendingWrite {
    pub(in crate::session) bytes: Vec<u8>,
    pub(in crate::session) offset: usize,
    pub(in crate::session) receipt: Arc<WriteReceipt>,
}

pub(in crate::session) use self::inbox::{InboxEvent, WorkerInbox, WorkerSender, worker_inbox};

/// On-demand foreground child-process probe returned by transports that track job members.
pub(in crate::session) type ForegroundProbe = Arc<dyn Fn() -> bool + Send + Sync>;

/// Thread entry bundle carrying the inbox end, shared state, and transport spec.
pub(in crate::session) struct WorkerStart {
    pub(in crate::session) inbox: WorkerInbox,
    pub(in crate::session) published: Arc<PublishedState>,
    pub(in crate::session) credit: Arc<CreditLedger>,
    pub(in crate::session) wake: Arc<dyn Fn() + Send + Sync>,
    pub(in crate::session) cols: u16,
    pub(in crate::session) rows: u16,
    pub(in crate::session) transport: TransportSpec,
    pub(in crate::session) ready: SyncSender<io::Result<Option<ForegroundProbe>>>,
}
