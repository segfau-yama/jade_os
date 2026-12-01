//! jade-runtime: runs a WASI 0.3 (p3) component: a `wasi:cli/command`, or a `wasi:http/service`
//! behind a built-in HTTP server. PID 1 on jade_os, or a plain host process.

mod server;

use std::io::Write;
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;

use jade_engine::Target;
use wasmtime::component::{Component, Linker, ResourceTable};
use wasmtime::{format_err, Engine, Result, Store};
use wasmtime_wasi::p3::bindings::Command;
use wasmtime_wasi::sockets::SocketAddrUse;
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};
use wasmtime_wasi_http::p3::bindings::Service;
use wasmtime_wasi_http::{WasiHttpCtx, WasiHttpCtxView, WasiHttpView};

/// App started when no path is given (jade_os boots jade-runtime without arguments).
const DEFAULT_APP: &str = "/app.cwasm";

/// Address of a `wasi:http/service` app. Asterinas cannot bind 0.0.0.0, so this is the fixed
/// address of its virtio-net interface. Override with `JADE_HTTP_ADDR` (e.g. on a dev host).
const DEFAULT_HTTP_ADDR: &str = "10.0.2.15:80";

/// The only address a guest may bind (the virtio-net interface); see `DEFAULT_HTTP_ADDR`.
const GUEST_BIND_IP: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 2, 15));

pub struct State {
    ctx: WasiCtx,
    http: WasiHttpCtx,
    hooks: server::NoOutgoingRequests,
    table: ResourceTable,
}

impl WasiHttpView for State {
    fn http(&mut self) -> WasiHttpCtxView<'_> {
        WasiHttpCtxView {
            ctx: &mut self.http,
            table: &mut self.table,
            hooks: &mut self.hooks,
        }
    }
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.ctx,
            table: &mut self.table,
        }
    }
}

/// What a component exports: a command (`wasi:cli/run`) or an HTTP service (`wasi:http/handler`).
enum Kind {
    Command,
    Service,
}

/// Whether the capabilities file next to the app (`/app.cwasm` -> `/app.caps`) grants the guest
/// network access. A missing file grants nothing. Written by `image/build.sh` per app.
fn guest_may_use_network(app: &str) -> bool {
    std::fs::read_to_string(Path::new(app).with_extension("caps"))
        .is_ok_and(|caps| caps.lines().any(|line| line.trim() == "net"))
}

/// Guest permissions: stdio and args always. Only a command granted `net` may listen on TCP
/// (bind restricted to `GUEST_BIND_IP`, no outbound connects). A service never gets sockets:
/// the host serves HTTP for it. UDP and name lookup stay denied.
fn guest_ctx(kind: &Kind, net: bool) -> WasiCtx {
    let mut builder = WasiCtx::builder();
    builder.inherit_stdio().inherit_args();
    if matches!(kind, Kind::Command) && net {
        builder
            .inherit_network()
            .allow_tcp(true)
            .allow_udp(false)
            .allow_ip_name_lookup(false)
            .socket_addr_check(|addr, use_| {
                let allowed = match use_ {
                    SocketAddrUse::TcpBind | SocketAddrUse::TcpListen => addr.ip() == GUEST_BIND_IP,
                    SocketAddrUse::TcpAccept => true,
                    _ => false,
                };
                Box::pin(async move { allowed })
            });
    }
    builder.build()
}

/// Core of the p3 check: accepts only `wasi:*@0.3.x` imports and requires a `wasi:cli/run@0.3.x`
/// or `wasi:http/handler@0.3.x` export.
fn check_p3(component: &Component, engine: &Engine) -> Result<Kind> {
    let ty = component.component_type();
    for (name, _) in ty.imports(engine) {
        if name.starts_with("wasi:") && !is_wasi_03(name) {
            return Err(format_err!(
                "not a WASI 0.3 component: unsupported import `{name}`"
            ));
        }
    }
    let exports_03 = |iface: &str| {
        ty.exports(engine).any(|(name, _)| {
            name.split_once('@').is_some_and(|(n, _)| n == iface) && is_wasi_03(name)
        })
    };
    if exports_03("wasi:cli/run") {
        Ok(Kind::Command)
    } else if exports_03("wasi:http/handler") {
        Ok(Kind::Service)
    } else {
        Err(format_err!(
            "not a WASI 0.3 command or service component: no `wasi:cli/run@0.3.x` or `wasi:http/handler@0.3.x` export"
        ))
    }
}

/// True for `iface@0.3.N` (N numeric); pre-release suffixes such as `-rc-...` are rejected.
fn is_wasi_03(name: &str) -> bool {
    name.split_once('@')
        .and_then(|(_, version)| version.strip_prefix("0.3."))
        .is_some_and(|patch| !patch.is_empty() && patch.bytes().all(|b| b.is_ascii_digit()))
}

/// Compiled components (`jade-precompile`) are ELF files; a plain `.wasm` starts with `\0asm`.
fn is_cwasm(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x7fELF")
}

async fn run(path: &str) -> Result<()> {
    let bytes = std::fs::read(path).map_err(|e| format_err!("cannot read `{path}`: {e}"))?;
    if !is_cwasm(&bytes) {
        return Err(format_err!(
            "`{path}` is not a precompiled component (.cwasm); run it through jade-precompile first"
        ));
    }

    let target = Target::from_pulley_feature(cfg!(feature = "pulley"));
    let engine = Engine::new(&jade_engine::config(target)?)?;
    // SAFETY: `Component::deserialize` trusts its input to be output of `Engine::precompile_component`;
    // arbitrary bytes can execute arbitrary code. The file is the app baked into the initramfs by
    // image/build.sh (or a path the operator passes), never network input. Wasmtime still rejects
    // artifacts from another Wasmtime version, target or configuration.
    let component = unsafe { Component::deserialize(&engine, &bytes)? };
    let kind = check_p3(&component, &engine)?;

    let mut linker = Linker::new(&engine);
    wasmtime_wasi::p3::add_to_linker(&mut linker)?;
    wasmtime_wasi_http::p3::add_to_linker(&mut linker)?;
    let state = State {
        ctx: guest_ctx(&kind, guest_may_use_network(path)),
        http: WasiHttpCtx::new(),
        hooks: server::NoOutgoingRequests,
        table: ResourceTable::new(),
    };
    let mut store = Store::new(&engine, state);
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
            let addr = std::env::var("JADE_HTTP_ADDR").unwrap_or_else(|_| DEFAULT_HTTP_ADDR.into());
            server::serve(&mut store, service, &addr).await
        }
    }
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
    fn detects_compiled_component() {
        assert!(is_cwasm(b"\x7fELF\x02\x01"));
        assert!(!is_cwasm(b"\0asm\x0d\0\x01\0"));
    }
}
