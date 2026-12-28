// @author kongweiguang
#![deny(unsafe_code)]

//! Non-blocking open for large or slow-disk files.
//!
//! A placeholder tab is created immediately and the file is read on a worker thread. When the read
//! completes the placeholder is replaced by the real file document. Closing the placeholder before
//! completion removes it from the coordinator, so the late worker result is ignored and the file is
//! never re-opened behind the user's back.

use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::services::ViewId;

use super::super::KodeWorkbench;
use super::super::workspace_dialog_state::LoadingOpen;

/// Files at or above this size are opened through the async (loading-tab) path.
pub(crate) const ASYNC_OPEN_THRESHOLD_BYTES: u64 = 4 * 1024 * 1024;

static NEXT_OPEN_TOKEN: AtomicU64 = AtomicU64::new(1);

impl KodeWorkbench {
    /// Returns whether `view` is a still-loading placeholder tab.
    pub(crate) fn active_view_is_loading_open(&self) -> bool {
        self.registry
            .active_view()
            .is_some_and(|view| self.w8.loading_opens.contains_key(&view))
    }

    /// Returns whether `view` is a loading placeholder (used by projection/tests).
    #[allow(
        dead_code,
        reason = "Queried by unit tests and future tab projection badges."
    )]
    pub(crate) fn is_view_loading_open(&self, view: ViewId) -> bool {
        self.w8.loading_opens.contains_key(&view)
    }

    /// Returns the display label for a loading placeholder tab, if any.
    #[allow(
        dead_code,
        reason = "Consumed by unit tests and future loading-tab labels."
    )]
    pub(crate) fn loading_open_label(&self, view: ViewId) -> Option<&str> {
        self.w8
            .loading_opens
            .get(&view)
            .map(|open| open.display_name.as_str())
    }

    /// Returns whether a file should go through the async open path.
    pub(crate) fn should_open_async(&self, relative_path: &str) -> bool {
        std::fs::metadata(self.root.join(relative_path))
            .map(|meta| meta.is_file() && meta.len() >= ASYNC_OPEN_THRESHOLD_BYTES)
            .unwrap_or(false)
    }

    /// Begins an asynchronous open, returning the placeholder view that is shown immediately.
    pub(crate) fn open_file_async(&mut self, relative_path: &str) -> Result<ViewId, String> {
        let requested = self.root.join(relative_path);
        let path = std::fs::canonicalize(&requested)
            .map_err(|error| format!("document could not be opened: {error}"))?;
        if !path.starts_with(&self.root) || !path.is_file() {
            return Err("document path is outside the active workspace".to_string());
        }
        // Already-open files focus synchronously; there is nothing slow to load.
        if let Some(existing) = self
            .registry
            .focus_existing_file(&path)
            .map_err(|error| format!("document view focus failed: {error}"))?
        {
            self.refresh_active_document()?;
            self.sync_cursor_from_active_view();
            return Ok(existing.view_id());
        }
        let token = NEXT_OPEN_TOKEN.fetch_add(1, Ordering::Relaxed);
        // Reserve a placeholder untitled view rendered as a loading tab.
        let serial = 1_000_000_u64.saturating_add(token);
        self.registry
            .open_untitled(serial, "")
            .map_err(|error| format!("loading tab could not be created: {error}"))?;
        let view = self
            .registry
            .active_view()
            .ok_or_else(|| "loading tab has no view".to_string())?;
        let display = relative_path
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(relative_path)
            .to_owned();
        let (tx, rx) = std::sync::mpsc::channel();
        self.w8.loading_opens.insert(
            view,
            LoadingOpen {
                relative_path: relative_path.to_owned(),
                display_name: display,
                token,
                rx,
            },
        );
        let wake = self.wake.clone();
        let read_path = path.clone();
        let spawn = std::thread::Builder::new()
            .name("kode-async-open".to_owned())
            .spawn(move || {
                // Touching the bytes off the UI thread is the point: it never blocks the frame.
                let result = std::fs::read(&read_path)
                    .map(|_| ())
                    .map_err(|error| format!("document could not be opened: {error}"));
                let _ = tx.send((token, result));
                if let Some(handle) = wake.as_ref() {
                    handle.notify();
                }
            });
        if spawn.is_err() {
            self.w8.loading_opens.remove(&view);
            let _ = self.registry.close_view(view);
            return Err("async open worker could not start".to_string());
        }
        self.refresh_active_document()?;
        Ok(view)
    }

    /// Drains completed async-open reads, replacing placeholders with real documents.
    ///
    /// Cancelled placeholders (removed from `loading_opens`) are ignored so a late result can never
    /// re-open a tab the user already closed.
    pub(crate) fn poll_async_opens(&mut self) -> bool {
        let mut ready: Vec<(ViewId, String, Result<(), String>)> = Vec::new();
        for (&view, entry) in &self.w8.loading_opens {
            match entry.rx.try_recv() {
                Ok((_, result)) => ready.push((view, entry.relative_path.clone(), result)),
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    ready.push((
                        view,
                        entry.relative_path.clone(),
                        Err("open cancelled".to_string()),
                    ));
                }
            }
        }
        let mut changed = false;
        for (view, relative, result) in ready {
            // Skip if the placeholder was already cancelled/closed between recv and handling.
            if self.w8.loading_opens.remove(&view).is_none() {
                continue;
            }
            let _ = self.close_view(view);
            match result {
                Ok(()) => match self.open_file_deferred_git(&relative) {
                    Ok(_) => changed = true,
                    Err(error) => self.push_service_error(error),
                },
                Err(error) => {
                    self.push_service_error(error);
                    changed = true;
                }
            }
        }
        changed
    }
}
