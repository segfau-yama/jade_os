//! jade-runtime: runs a WASI 0.3 (p3) command component. PID 1 on jade_os, or a plain host process.

use std::io::Write;

use wasmtime::component::{Component, Linker, ResourceTable};
use wasmtime::{format_err, Config, Engine, Result, Store};
use wasmtime_wasi::p3::bindings::Command;
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

/// App started when no path is given (jade_os boots jade-runtime without arguments).
const DEFAULT_APP: &str = "/hello.wasm";

struct State {
    ctx: WasiCtx,
    table: ResourceTable,
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.ctx,
            table: &mut self.table,
        }
    }
}

/// Core of the p3 check: accepts only `wasi:*@0.3.x` imports and requires `wasi:cli/run@0.3.x`.
fn check_p3_command(component: &Component, engine: &Engine) -> Result<()> {
    let ty = component.component_type();
    for (name, _) in ty.imports(engine) {
        if name.starts_with("wasi:") && !is_wasi_03(name) {
            return Err(format_err!(
                "not a WASI 0.3 component: unsupported import `{name}`"
            ));
        }
    }
    if !ty.exports(engine).any(|(name, _)| {
        name.split_once('@')
            .is_some_and(|(iface, _)| iface == "wasi:cli/run")
            && is_wasi_03(name)
    }) {
        return Err(format_err!(
            "not a wasi:cli/command@0.3.x component: no `wasi:cli/run@0.3.x` export"
        ));
    }
    Ok(())
}

/// True for `iface@0.3.N` (N numeric); pre-release suffixes such as `-rc-...` are rejected.
fn is_wasi_03(name: &str) -> bool {
    name.split_once('@')
        .and_then(|(_, version)| version.strip_prefix("0.3."))
        .is_some_and(|patch| !patch.is_empty() && patch.bytes().all(|b| b.is_ascii_digit()))
}

/// Component binaries start with `\0asm` followed by version 0x0d and layer 1.
fn is_component(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\0asm\x0d\0\x01\0")
}

async fn run(path: &str) -> Result<()> {
    let bytes = std::fs::read(path).map_err(|e| format_err!("cannot read `{path}`: {e}"))?;
    if !is_component(&bytes) {
        return Err(format_err!("`{path}` is not a WebAssembly component"));
    }

    let mut config = Config::new();
    config.wasm_component_model_async(true);
    let engine = Engine::new(&config)?;
    let component = Component::new(&engine, &bytes)?;
    check_p3_command(&component, &engine)?;

    let mut linker = Linker::new(&engine);
    wasmtime_wasi::p3::add_to_linker(&mut linker)?;
    let state = State {
        ctx: WasiCtx::builder().inherit_stdio().inherit_args().build(),
        table: ResourceTable::new(),
    };
    let mut store = Store::new(&engine, state);
    let command = Command::instantiate_async(&mut store, &component, &linker).await?;
    store
        .run_concurrent(async move |store| command.wasi_cli_run().call_run(store).await)
        .await??
        .map_err(|()| format_err!("`wasi:cli/run` returned an error"))
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let pid = std::process::id();
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| DEFAULT_APP.into());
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_release_0_3() {
        assert!(is_wasi_03("wasi:cli/run@0.3.2"));
        assert!(!is_wasi_03("wasi:cli/run@0.3.0-rc-2026-03-15"));
        assert!(!is_wasi_03("wasi:io/poll@0.2.9"));
        assert!(!is_wasi_03("wasi:cli/run"));
        assert!(!is_wasi_03("wasi:cli/run@0.3."));
    }

    #[test]
    fn detects_component_header() {
        assert!(is_component(b"\0asm\x0d\0\x01\0rest"));
        assert!(!is_component(b"\0asm\x01\0\0\0"));
    }
}
