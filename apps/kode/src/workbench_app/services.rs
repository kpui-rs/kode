// @author kongweiguang
#![deny(unsafe_code)]

//! Host feedback services: Toast notification stack/history and 6-channel `OutputHub`.

pub(crate) mod keymap_io;
pub(crate) mod notifications;
pub(crate) mod ops_bridge;
pub(crate) mod output;

#[cfg(test)]
mod tests_wp_g4;
