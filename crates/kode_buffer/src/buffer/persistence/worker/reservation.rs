// @author kongweiguang
#![deny(unsafe_code)]

//! Preflight queue reservations that release automatically on every failed edit.

use super::{RecoveryQueueError, RecoveryTask, RecoveryWorker};

/// Owns byte capacity after admission and before a candidate edit exists.
pub(crate) struct QueueReservation<'a> {
    worker: &'a RecoveryWorker,
    bytes: usize,
    armed: bool,
}

impl RecoveryWorker {
    /// Reserves queue bytes without making a partial task visible to the worker.
    pub(crate) fn reserve(&self, bytes: usize) -> Result<QueueReservation<'_>, RecoveryQueueError> {
        let mut state = self.lock_state()?;
        let available = self.shared.budget.saturating_sub(state.queued_bytes);
        if bytes > available || bytes > self.shared.budget {
            return Err(RecoveryQueueError::QueueFull {
                requested: bytes,
                budget: self.shared.budget,
            });
        }
        if !state.accepting || state.shutdown {
            return Err(RecoveryQueueError::Shutdown);
        }
        if state.degraded {
            return Err(RecoveryQueueError::CheckpointDegraded);
        }
        let queued_bytes =
            state
                .queued_bytes
                .checked_add(bytes)
                .ok_or(RecoveryQueueError::QueueFull {
                    requested: bytes,
                    budget: self.shared.budget,
                })?;
        let reservations = state
            .reservations
            .checked_add(1)
            .ok_or(RecoveryQueueError::Poisoned)?;
        state.queued_bytes = queued_bytes;
        state.reservations = reservations;
        Ok(QueueReservation {
            worker: self,
            bytes,
            armed: true,
        })
    }

    /// Converts a preflight reservation into its immutable task without changing its charge.
    pub(crate) fn push_reserved<T>(
        &self,
        task: T,
        mut reservation: QueueReservation<'_>,
    ) -> Result<(), RecoveryQueueError>
    where
        T: RecoveryTask,
    {
        if !core::ptr::eq(self, reservation.worker) || task.reserved_bytes() != reservation.bytes {
            return Err(RecoveryQueueError::Poisoned);
        }
        let mut state = self.lock_state()?;
        if !state.accepting || state.shutdown {
            return Err(RecoveryQueueError::Shutdown);
        }
        if state.degraded {
            return Err(RecoveryQueueError::CheckpointDegraded);
        }
        state.queue.push_back(Box::new(task));
        state.reservations = state.reservations.saturating_sub(1);
        reservation.armed = false;
        self.shared.changed.notify_all();
        Ok(())
    }
}

impl Drop for QueueReservation<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        if let Ok(mut state) = self.worker.shared.state.lock() {
            state.queued_bytes = state.queued_bytes.saturating_sub(self.bytes);
            state.reservations = state.reservations.saturating_sub(1);
            self.worker.shared.changed.notify_all();
        }
    }
}
