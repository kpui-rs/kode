// @author kongweiguang
#![deny(unsafe_code)]

//! Host feedback services: Toast notification stack/history and 6-channel `OutputHub`.

pub(crate) mod format_service;
pub(crate) mod keymap_io;
pub(crate) mod lsp_manager;
#[cfg(test)]
mod lsp_settings_ui;
pub(crate) mod notification_classify;
pub(crate) mod notifications;
pub(crate) mod ops_bridge;
pub(crate) mod output;
pub(crate) mod plugin_service;

#[cfg(test)]
mod lsp_lightweight_tests;
#[cfg(test)]
mod tests_lifecycle;
