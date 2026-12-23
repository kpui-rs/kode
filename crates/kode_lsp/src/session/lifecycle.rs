// @author kongweiguang
#![deny(unsafe_code)]

//! Document lifecycle notifications that preserve session stamp and sync eligibility.

use crate::error::LspError;
use crate::protocol::{DidChangeIncrementalParams, DidCloseParams, DidSaveParams};
use crate::stamp::AnalysisStamp;
use crate::sync::SyncEligibility;

use super::dispatch::validate_stamp_header;
use super::{LspSession, lock_recover};

impl LspSession {
    /// Sends ranged changes only after checking the resulting complete source against sync limits.
    pub fn did_change_incremental(
        &self,
        stamp: AnalysisStamp,
        params: DidChangeIncrementalParams,
        resulting_text: &str,
    ) -> Result<SyncEligibility, LspError> {
        if params.changes.is_empty() || params.changes.iter().any(|change| change.range.is_none()) {
            return Err(LspError::Protocol(
                "incremental didChange requires ranged content changes".into(),
            ));
        }
        let eligibility = SyncEligibility::check(resulting_text);
        self.set_current_stamp(stamp)?;
        if let Some(reason) = eligibility.reason() {
            if let Some(document) = lock_recover(&self.inner.state)
                .documents
                .get_mut(&stamp.document_id)
            {
                document.sync_ineligible = Some(reason);
            }
            return Ok(eligibility);
        }
        let mut state = lock_recover(&self.inner.state);
        validate_stamp_header(&state, stamp)?;
        let document = state
            .documents
            .get(&stamp.document_id)
            .ok_or(LspError::StampMismatch)?;
        if document.stamp != stamp {
            return Err(LspError::StampMismatch);
        }
        if document.uri.as_deref() != Some(params.uri.as_str()) {
            return Err(LspError::Protocol(
                "incremental didChange requires the active opened document URI".into(),
            ));
        }
        if params.version != stamp.revision {
            return Err(LspError::Protocol(
                "didChange version must match the active document revision".into(),
            ));
        }
        self.inner
            .client
            .send_notification("textDocument/didChange", Some(params.to_value()))?;
        if let Some(document) = state.documents.get_mut(&stamp.document_id) {
            document.version = params.version;
            document.synced_stamp = Some(stamp);
            document.sync_ineligible = None;
        }
        Ok(eligibility)
    }

    /// Sends `didSave` only for the exact synchronized revision and admitted optional text.
    pub fn did_save(&self, stamp: AnalysisStamp, params: DidSaveParams) -> Result<(), LspError> {
        self.validate_active_stamp(stamp)?;
        if let Some(text) = params.text.as_deref()
            && let Some(reason) = SyncEligibility::check(text).reason()
        {
            return Err(LspError::SyncIneligible(reason));
        }
        let state = lock_recover(&self.inner.state);
        let document = state
            .documents
            .get(&stamp.document_id)
            .ok_or(LspError::StampMismatch)?;
        if document.synced_stamp != Some(stamp)
            || document.uri.as_deref() != Some(params.uri.as_str())
        {
            return Err(LspError::StampMismatch);
        }
        self.inner
            .client
            .send_notification("textDocument/didSave", Some(params.to_value()))?;
        Ok(())
    }

    /// Closes the matching active document and reports whether it had been opened on the server.
    pub fn did_close(
        &self,
        stamp: AnalysisStamp,
        params: DidCloseParams,
    ) -> Result<bool, LspError> {
        let mut state = lock_recover(&self.inner.state);
        validate_stamp_header(&state, stamp)?;
        let Some(document) = state.documents.get(&stamp.document_id) else {
            return Ok(false);
        };
        if document.stamp != stamp {
            return Err(LspError::StampMismatch);
        }
        if document.uri.as_deref().is_some_and(|uri| uri != params.uri) {
            return Err(LspError::Protocol(
                "didClose URI does not match the active document".into(),
            ));
        }
        let was_open = document.uri.is_some();
        if was_open {
            self.inner
                .client
                .send_notification("textDocument/didClose", Some(params.to_value()))?;
        }
        state.documents.remove(&stamp.document_id);
        Ok(was_open)
    }
}
