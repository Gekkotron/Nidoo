//! The Home Assistant bridge's pure side: the WebSocket messages, the registry rows, which
//! entities are bridged, how an HA entity becomes MQTT discovery and state, and how a command
//! on a bridge topic becomes an HA service call.
//!
//! No I/O and no async: the hub owns the socket (`crates/nidoo/src/homeassistant/`).
//! Design: `docs/superpowers/specs/2026-12-06-home-assistant-bridge-design.md`.
#![forbid(unsafe_code)]

pub mod command;
pub mod filter;
pub mod protocol;
pub mod registry;
pub mod translate;
