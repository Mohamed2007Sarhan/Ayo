//! ayo-core: GUI-free core of AYO Linux.
//!
//! Everything here is testable without GTK/WebKit/PipeWire. The Tauri shell
//! (`src-tauri`) is a thin layer over this crate.

pub mod agent;
pub mod app;
pub mod automation;
pub mod ai;
pub mod context;
pub mod database;
pub mod error;
pub mod fileops;
pub mod gmail;
pub mod proactive;
pub mod security;
pub mod system;
pub mod translate;
pub mod websearch;
pub mod workflow;
pub mod timeutil;

pub use error::{AyoError, Result};
