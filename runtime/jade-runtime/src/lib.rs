//! jade-runtime: runs a WASI 0.3 (p3) component: a `wasi:cli/command`, or a `wasi:http/service`
//! behind a built-in HTTP server. PID 1 on jade_os, or a plain host process.
//!
//! This library holds everything but process handling, so integration tests can use it. It only
//! declares the modules; the logic lives in the files.

pub mod catalog;
pub mod console;
pub mod executor;
mod launcher;
pub mod permission;
mod process;
mod server;
mod ticker;
pub mod valid_component;
pub mod valid_cwasm;

pub use launcher::run;
