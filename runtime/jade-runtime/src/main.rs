//! jade-runtime: runs a WASI 0.3 (p3) component: a `wasi:cli/command`, or a `wasi:http/service`
//! behind a built-in HTTP server. PID 1 on jade_os, or a plain host process.

mod component;
mod guest;
mod server;

use std::io::Write;

use jade_engine::Target;
use wasmtime::component::Linker;
use wasmtime::{format_err, Result, Store};
use wasmtime_wasi::p3::bindings::Command;
use wasmtime_wasi_http::p3::bindings::Service;

use component::Kind;
use guest::{State, INTERFACE_IP};

/// App started when no path is given (jade_os boots jade-runtime without arguments).
const DEFAULT_APP: &str = "/app.cwasm";

/// Port of a `wasi:http/service` app. Override the whole address with `JADE_HTTP_ADDR` (e.g. on a
/// dev host).
const DEFAULT_HTTP_PORT: u16 = 80;

/// The kind of `.cwasm` this build loads.
const TARGET: Target = if cfg!(feature = "pulley") {
    Target::Pulley
} else {
    Target::Native
};

/// Writes `message` to stderr; `writeln!` instead of `eprintln!` because as PID 1 a closed stderr
/// must not panic.
fn log(message: std::fmt::Arguments) {
    let _ = writeln!(std::io::stderr(), "jade-runtime: {message}");
}

async fn run(path: &str) -> Result<()> {
    let engine = jade_engine::engine(TARGET)?;
    let (component, kind) = component::load(&engine, path)?;

    let mut linker = Linker::new(&engine);
    wasmtime_wasi::p3::add_to_linker(&mut linker)?;
    wasmtime_wasi_http::p3::add_to_linker(&mut linker)?;
    let mut store = Store::new(&engine, State::new(&kind, path));
    match kind {
        Kind::Command => {
            let command = Command::instantiate_async(&mut store, &component, &linker).await?;
            store
                .run_concurrent(async move |store| command.wasi_cli_run().call_run(store).await)
                .await??
                .map_err(|()| format_err!("`wasi:cli/run` returned an error"))
        }
        Kind::Service => {
            let service = Service::instantiate_async(&mut store, &component, &linker).await?;
            let addr = std::env::var("JADE_HTTP_ADDR")
                .unwrap_or_else(|_| format!("{INTERFACE_IP}:{DEFAULT_HTTP_PORT}"));
            server::serve(&mut store, service, &addr).await
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| DEFAULT_APP.into());
    let code = match run(&path).await {
        Ok(()) => 0,
        Err(e) => {
            log(format_args!("{e:?}"));
            1
        }
    };
    // PID 1 must not exit, otherwise the kernel panics: park here after the app ends or fails.
    if std::process::id() == 1 {
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    }
    std::process::exit(code);
}
