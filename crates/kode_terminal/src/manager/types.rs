// @author kongweiguang

//! Public identities, immutable summaries, and close-policy values for terminal sessions.

use std::sync::Arc;

/// Injectable event-loop wake hook, compatible with `kpui::platform::CoalescedWaker` callbacks.
///
/// The callback runs on producer threads and must be non-blocking; it must not synchronously close
/// a session or join a worker. The manager supplies the rising-edge coalescing latch.
pub type TerminalWakeNotifier = Arc<dyn Fn() + Send + Sync>;

/// Stable session identity; zero is an undefined sentinel and is never issued by the manager.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TerminalSessionId(u64);

impl TerminalSessionId {
    /// Constructs an identity from its raw representation; callers should treat zero as undefined.
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the underlying monotonic identity number.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Reports whether this is a defined, non-zero session identity.
    #[must_use]
    pub const fn is_defined(self) -> bool {
        self.0 != 0
    }
}

/// Human-readable metadata owned independently of any terminal view.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TerminalSessionMetadata {
    title: String,
    shell_cwd_label: String,
}

impl TerminalSessionMetadata {
    /// Creates metadata with a title and a combined shell/working-directory label.
    #[must_use]
    pub fn new(title: impl Into<String>, shell_cwd_label: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            shell_cwd_label: shell_cwd_label.into(),
        }
    }

    /// Derives useful initial metadata from a shell command.
    #[must_use]
    pub fn for_command(command: &str) -> Self {
        Self::new(command, command)
    }

    /// Changes the display title by value.
    #[must_use]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// Changes the shell/working-directory label by value.
    #[must_use]
    pub fn with_shell_cwd_label(mut self, label: impl Into<String>) -> Self {
        self.shell_cwd_label = label.into();
        self
    }

    /// Returns the display title.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Returns the combined shell and working-directory label.
    #[must_use]
    pub fn shell_cwd_label(&self) -> &str {
        &self.shell_cwd_label
    }

    /// Returns the combined label for shell-oriented workbench views.
    #[must_use]
    pub fn shell_label(&self) -> &str {
        self.shell_cwd_label()
    }

    /// Returns the combined label for working-directory-oriented workbench views.
    #[must_use]
    pub fn cwd_label(&self) -> &str {
        self.shell_cwd_label()
    }
}

impl Default for TerminalSessionMetadata {
    fn default() -> Self {
        Self::new("Terminal", "")
    }
}

/// Optional dock location reference; the manager treats it as opaque view metadata.
pub type TerminalDockSlot = String;

/// View-only attachment state; changing it never changes PTY ownership.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct TerminalViewAttachment {
    attached: bool,
    dock_slot: Option<TerminalDockSlot>,
}

impl TerminalViewAttachment {
    /// Creates an attachment snapshot with an optional opaque dock reference.
    #[must_use]
    pub fn new(attached: bool, dock_slot: Option<TerminalDockSlot>) -> Self {
        Self {
            attached,
            dock_slot,
        }
    }

    /// Creates a detached view snapshot without a dock reference.
    #[must_use]
    pub fn detached() -> Self {
        Self::default()
    }

    /// Creates an attached view snapshot at the supplied dock reference.
    #[must_use]
    pub fn to_dock(dock_slot: impl Into<TerminalDockSlot>) -> Self {
        Self::new(true, Some(dock_slot.into()))
    }

    /// Reports whether a view is currently attached.
    #[must_use]
    pub const fn is_attached(&self) -> bool {
        self.attached
    }

    /// Returns the optional opaque dock reference.
    #[must_use]
    pub fn dock_slot(&self) -> Option<&str> {
        self.dock_slot.as_deref()
    }
}

/// Manager-level lifecycle, including startup and uncertain teardown states.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TerminalSessionLifecycle {
    /// The transport factory is running off the UI thread.
    Starting,
    /// The transport is live and available to views.
    Running,
    /// The worker exited; the native transport may not expose a numeric status.
    Exited {
        /// Optional child exit status when supplied by the transport.
        code: Option<i32>,
    },
    /// Startup or transport failed with a human-readable reason.
    Failed(String),
    /// Closure or status is not yet known; confirmation must be conservative.
    Uncertain,
}

/// Backwards-compatible descriptive alias for the manager lifecycle enum.
pub type TerminalLifecycleState = TerminalSessionLifecycle;
/// Explicit alias for callers that include the session noun in the type name.
pub type TerminalSessionLifecycleState = TerminalSessionLifecycle;

/// Immutable manager projection used by tab strips and close confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TerminalSessionSummary {
    pub(super) id: TerminalSessionId,
    pub(super) metadata: TerminalSessionMetadata,
    pub(super) lifecycle: TerminalSessionLifecycle,
    pub(super) view: TerminalViewAttachment,
    pub(super) open: bool,
}

impl TerminalSessionSummary {
    /// Returns the stable session identity.
    #[must_use]
    pub const fn id(&self) -> TerminalSessionId {
        self.id
    }

    /// Returns the stable session identity using an explicit noun.
    #[must_use]
    pub const fn session_id(&self) -> TerminalSessionId {
        self.id
    }

    /// Returns the metadata snapshot.
    #[must_use]
    pub const fn metadata(&self) -> &TerminalSessionMetadata {
        &self.metadata
    }

    /// Returns the display title.
    #[must_use]
    pub fn title(&self) -> &str {
        self.metadata.title()
    }

    /// Returns the combined shell/working-directory label.
    #[must_use]
    pub fn shell_cwd_label(&self) -> &str {
        self.metadata.shell_cwd_label()
    }

    /// Returns the current manager lifecycle.
    #[must_use]
    pub const fn state(&self) -> &TerminalSessionLifecycle {
        &self.lifecycle
    }

    /// Returns the current manager lifecycle using an explicit name.
    #[must_use]
    pub const fn lifecycle_state(&self) -> &TerminalSessionLifecycle {
        &self.lifecycle
    }

    /// Returns the view-only attachment snapshot.
    #[must_use]
    pub const fn view_attachment(&self) -> &TerminalViewAttachment {
        &self.view
    }

    /// Reports whether a view is attached; this has no effect on PTY liveness.
    #[must_use]
    pub const fn is_view_attached(&self) -> bool {
        self.view.is_attached()
    }

    /// Returns the optional dock reference.
    #[must_use]
    pub fn dock_slot(&self) -> Option<&str> {
        self.view.dock_slot()
    }

    /// Reports whether this entry is still open rather than a closed historical tombstone.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }
}

/// `terminal.confirmClose` policy; the default conservatively protects active work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum TerminalConfirmClose {
    /// Never prompt for terminal sessions.
    Never,
    /// Prompt for starting, running, and uncertain sessions only.
    #[default]
    Running,
    /// Prompt for every open session entry, including finished entries awaiting disposal.
    Always,
}
