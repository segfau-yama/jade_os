//! jade-runtime: runs a WASI 0.3 (p3) component: a `wasi:cli/command`, or a `wasi:http/service`
//! behind a built-in HTTP server. PID 1 on jade_os, or a plain host process.

mod executor;
mod permission;
mod server;
mod valid_component;
mod valid_cwasm;

use std::io::Write;

use wasmtime::Result;

use executor::Executor;
use permission::Permission;
use valid_component::ValidComponent;
use valid_cwasm::ValidCwasm;

async fn run(path: &str) -> Result<()> {
    let cwasm = ValidCwasm::read(path)?;
    let executor = Executor::new()?;
    let component = ValidComponent::deserialize(executor.engine(), cwasm)?;
    executor.run(&component, &Permission::load(path)).await
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let pid = std::process::id();
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| Executor::DEFAULT_APP.into());
    let code = match run(&path).await {
        Ok(()) => 0,
        Err(e) => {
            // `writeln!` instead of `eprintln!`: as PID 1 a closed stderr must not panic.
            let _ = writeln!(std::io::stderr(), "jade-runtime: {e:?}");
            1
        }
    };
    // PID 1 must not exit, otherwise the kernel panics: park here after the app ends or fails.
    if pid == 1 {
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    }
    std::process::exit(code);
}
