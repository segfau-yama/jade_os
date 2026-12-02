//! jade-runtime: runs a WASI 0.3 (p3) component: a `wasi:cli/command`, or a `wasi:http/service`
//! behind a built-in HTTP server. PID 1 on jade_os, or a plain host process.
//!
//! This library holds everything but process handling, so integration tests can use it.

pub mod executor;
pub mod permission;
mod server;
pub mod valid_component;
pub mod valid_cwasm;

use wasmtime::Result;

use executor::Executor;
use permission::Permission;
use valid_component::ValidComponent;
use valid_cwasm::ValidCwasm;

/// Loads the `.cwasm` at `path`, then runs it as a command or serves it as an HTTP service.
pub async fn run(path: &str) -> Result<()> {
    let cwasm = ValidCwasm::read(path)?;
    let executor = Executor::new()?;
    let component = ValidComponent::deserialize(executor.engine(), cwasm)?;
    executor.run(&component, &Permission::load(path)).await
}
