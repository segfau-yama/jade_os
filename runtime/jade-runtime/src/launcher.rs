//! Entry point of the runtime: loads an app from disk and runs it.

use wasmtime::Result;

use crate::executor::Executor;
use crate::permission::Permission;
use crate::valid_component::ValidComponent;
use crate::valid_cwasm::ValidCwasm;

/// Loads the `.cwasm` at `path`, then runs it as a command or serves it as an HTTP service.
pub async fn run(path: &str) -> Result<()> {
    let cwasm = ValidCwasm::read(path)?;
    let executor = Executor::new()?;
    let component = ValidComponent::deserialize(executor.engine(), cwasm)?;
    executor.run(&component, &Permission::load(path)).await
}
