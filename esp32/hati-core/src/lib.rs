//! Portable HATi logic shared by firmware and native apps.
#![no_std]

extern crate alloc;

pub mod admin;
pub mod admin_documents;
pub mod admin_settings;
pub mod admin_api;
pub mod admin_security;
pub mod backup;
pub mod documents;
pub mod document_client;
pub mod document_dispatch;
pub mod document_service;
pub mod document_wire;
pub mod desktop_lease;
pub mod energy;
pub mod folders;
pub mod gallery;
pub mod gallery_frame;
pub mod gallery_gif;
pub mod gallery_index;
pub mod gallery_media_json;
#[cfg(feature = "websocket-diagnostics")]
pub mod websocket_diagnostics;
#[cfg(feature = "gallery-png")]
pub mod gallery_png;
pub mod gallery_scan;
pub mod gallery_scale;
pub mod gallery_worker;
pub mod grid;
pub mod ha;
pub mod ha_commands;
pub mod ha_discovery_cache;
mod ha_state_stream;
pub mod ha_states_export;
pub mod ha_events;
pub mod ha_entities;
pub mod ha_entity_set;
pub mod ha_entity_pump;
pub mod ha_entity_driver;
mod ha_entity_envelope;
mod ha_entity_json;
pub mod ha_entity_complexity;
pub mod ha_energy;
pub mod ha_handshake;
pub mod ha_snapshot;
pub mod ha_subscriptions;
pub mod layout;
pub mod remote_documents;
pub mod settings;
pub mod service_settings;
pub mod settings_client;
pub mod tile;
