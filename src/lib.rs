//! `pipinfo`: inspect, search, download and verify PyPI packages.
//!
//! HTTPS uses `reqwest` with rustls; no external programs are needed for
//! network access.

pub mod cache;
pub mod cli;
pub mod commands;
pub mod config;
pub mod gui;
pub mod http;
pub mod json;
pub mod pypi;
pub mod requirements;
pub mod sha256;
pub mod ui;
