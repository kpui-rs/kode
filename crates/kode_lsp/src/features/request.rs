// @author kongweiguang
#![deny(unsafe_code)]

//! Pollable typed request adapter with a second freshness check at result consumption.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use crate::error::LspError;
use crate::session::{LspRequest, LspSession, StampedResponse};
use crate::stamp::AnalysisStamp;

use super::types::StampedFeatureResult;

pub(super) type ResultDecoder<T> = dyn Fn(&Value) -> Result<T, LspError> + Send + Sync;

/// One cancellable feature request that decodes only a still-current response.
pub struct LspFeatureRequest<T> {
    request: LspRequest,
    session: Arc<LspSession>,
    stamp: AnalysisStamp,
    decoder: Box<ResultDecoder<T>>,
}

impl<T> LspFeatureRequest<T> {
    /// Creates one typed request around the existing stamped session ticket.
    pub(crate) fn new(
        request: LspRequest,
        session: Arc<LspSession>,
        stamp: AnalysisStamp,
        decoder: Box<ResultDecoder<T>>,
    ) -> Self {
        Self {
            request,
            session,
            stamp,
            decoder,
        }
    }

    /// Returns the request identity allocated by the session.
    #[must_use]
    pub fn id(&self) -> kode_core::services::RequestId {
        self.request.id()
    }

    /// Cancels the request and asks the server to stop matching work.
    pub fn cancel(&mut self) -> bool {
        self.request.cancel()
    }

    /// Polls for a typed response without blocking the caller.
    pub fn try_result(&mut self) -> Result<Option<StampedFeatureResult<T>>, LspError> {
        match self.request.try_result()? {
            Some(response) => self.decode(response).map(Some),
            None => Ok(None),
        }
    }

    /// Waits for one response up to the caller's duration and decodes it safely.
    pub fn recv_timeout(&mut self, timeout: Duration) -> Result<StampedFeatureResult<T>, LspError> {
        let response = self.request.recv_timeout(timeout)?;
        self.decode(response)
    }

    /// Rechecks the active stamp after delivery, then maps server and payload errors.
    fn decode(&self, response: StampedResponse) -> Result<StampedFeatureResult<T>, LspError> {
        if response.stamp != Some(self.stamp)
            || self.session.validate_active_stamp(self.stamp).is_err()
        {
            return Err(LspError::StaleResponseDropped);
        }
        if let Some(error) = response.response.error {
            return Err(LspError::ServerResponse {
                code: error.code,
                message: error.message,
                data: error.data,
            });
        }
        let value = response.response.result.ok_or_else(|| {
            LspError::Protocol("successful feature response has no result".into())
        })?;
        (self.decoder)(&value)
            .map(|value| StampedFeatureResult::new(self.stamp, Arc::clone(&self.session), value))
    }
}

impl<T> fmt::Debug for LspFeatureRequest<T> {
    /// Reports request and stamp identities without exposing the decoder or payload.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LspFeatureRequest")
            .field("id", &self.request.id())
            .field("stamp", &self.stamp)
            .finish_non_exhaustive()
    }
}
