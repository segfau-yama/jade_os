//! Runs a validated component with the permissions it was granted.

use wasmtime::component::{Linker, ResourceTable};
use wasmtime::{format_err, Engine, Result, Store};
use wasmtime_wasi::p3::bindings::Command;
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};
use wasmtime_wasi_http::p3::bindings::Service;
use wasmtime_wasi_http::{WasiHttpCtx, WasiHttpCtxView, WasiHttpView};

use crate::permission::Permission;
use crate::server;
use crate::valid_component::{Kind, ValidComponent};

/// Per-guest store data: WASI context, HTTP context and resource table.
pub(crate) struct State {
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

/// Wasmtime engine plus a linker with the WASI p3 and HTTP p3 interfaces.
pub(crate) struct Executor {
    engine: Engine,
    linker: Linker<State>,
}

impl Executor {
    /// App started when no path is given (jade_os boots jade-runtime without arguments).
    pub(crate) const DEFAULT_APP: &str = "/app.cwasm";

    /// Address of a `wasi:http/service` app. Asterinas cannot bind 0.0.0.0, so this is the fixed
    /// address of its virtio-net interface. Override with `JADE_HTTP_ADDR` (e.g. on a dev host).
    const DEFAULT_HTTP_ADDR: &str = "10.0.2.15:80";

    pub(crate) fn new() -> Result<Self> {
        let target = jade_engine::Target::from_pulley_feature(cfg!(feature = "pulley"));
        let engine = Engine::new(&jade_engine::config(target)?)?;
        let mut linker = Linker::new(&engine);
        wasmtime_wasi::p3::add_to_linker(&mut linker)?;
        wasmtime_wasi_http::p3::add_to_linker(&mut linker)?;
        Ok(Self { engine, linker })
    }

    /// The engine components must be deserialized with before being passed to `run`: a component
    /// from another engine is rejected by Wasmtime at run time, not by the type system.
    pub(crate) fn engine(&self) -> &Engine {
        &self.engine
    }

    /// Runs a command to completion, or serves a service over HTTP (does not return normally).
    pub(crate) async fn run(
        &self,
        component: &ValidComponent,
        permission: &Permission,
    ) -> Result<()> {
        let state = State {
            ctx: permission.to_wasi_ctx(component.kind()),
            http: WasiHttpCtx::new(),
            hooks: server::NoOutgoingRequests,
            table: ResourceTable::new(),
        };
        let mut store = Store::new(&self.engine, state);
        let kind = component.kind();
        let component = component.component();
        match kind {
            Kind::Command => {
                let command =
                    Command::instantiate_async(&mut store, component, &self.linker).await?;
                store
                    .run_concurrent(async move |store| command.wasi_cli_run().call_run(store).await)
                    .await??
                    .map_err(|()| format_err!("`wasi:cli/run` returned an error"))
            }
            Kind::Service => {
                let service =
                    Service::instantiate_async(&mut store, component, &self.linker).await?;
                let addr = std::env::var("JADE_HTTP_ADDR")
                    .unwrap_or_else(|_| Self::DEFAULT_HTTP_ADDR.into());
                server::serve(&mut store, service, &addr).await
            }
        }
    }
}
