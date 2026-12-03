//! Runs a validated component with the permissions it was granted.

use jade_engine::Target;

use wasmtime::component::{Linker, ResourceTable};
use wasmtime::{format_err, Engine, Result, Store};
use wasmtime_wasi::p3::bindings::Command;
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};
use wasmtime_wasi_http::p3::bindings::Service;
use wasmtime_wasi_http::{WasiHttpCtx, WasiHttpCtxView, WasiHttpView};

use crate::launcher::Link;
use crate::permission::{Permission, Stdio};
use crate::process::{self, Spawner};
use crate::server;
use crate::ticker::Ticker;
use crate::valid_component::{Kind, ValidComponent};
use crate::valid_cwasm::ValidCwasm;

/// Per-guest store data: WASI context, HTTP context and resource table.
pub(crate) struct State {
    ctx: WasiCtx,
    http: WasiHttpCtx,
    hooks: server::NoOutgoingRequests,
    table: ResourceTable,
    spawner: Spawner,
}

impl State {
    pub(crate) fn spawner(&mut self) -> &mut Spawner {
        &mut self.spawner
    }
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
pub struct Executor {
    engine: Engine,
    linker: Linker<State>,
    /// Present when guests can be interrupted (see `with_ticker`).
    ticker: Option<Ticker>,
}

impl Executor {
    /// App started when no path is given (jade_os boots jade-runtime without arguments).
    pub const DEFAULT_APP: &str = "/app.cwasm";

    /// Address of a `wasi:http/service` app. Asterinas cannot bind 0.0.0.0, so this is the fixed
    /// address of its virtio-net interface. Override with `JADE_HTTP_ADDR` (e.g. on a dev host).
    const DEFAULT_HTTP_ADDR: &str = "10.0.2.15:80";

    pub fn new() -> Result<Self> {
        Self::with_target(if cfg!(feature = "pulley") {
            Target::Pulley
        } else {
            Target::Native
        })
    }

    /// Like `new` for an explicit target. Public so tests can load Pulley components on any host.
    pub fn with_target(target: Target) -> Result<Self> {
        let engine = jade_engine::engine(target)?;
        let mut linker = Linker::new(&engine);
        wasmtime_wasi::p3::add_to_linker(&mut linker)?;
        wasmtime_wasi_http::p3::add_to_linker(&mut linker)?;
        process::add_to_linker(&mut linker)?;
        Ok(Self {
            engine,
            linker,
            ticker: None,
        })
    }

    /// The same executor, with the clock that lets the host interrupt a guest that computes
    /// without calling the host. Only an executor that runs apps for a launcher needs it: any
    /// other thread would just tick for nothing.
    pub fn with_ticker(self) -> Result<Self> {
        let ticker = Some(Ticker::start(&self.engine)?);
        Ok(Self { ticker, ..self })
    }

    /// Whether the clock for interrupting guests runs.
    pub fn is_ticking(&self) -> bool {
        self.ticker.as_ref().is_some_and(Ticker::is_running)
    }

    /// Deserializes `cwasm` with this executor's engine and checks that it is a WASI 0.3
    /// command or service.
    pub fn load(&self, cwasm: ValidCwasm) -> Result<ValidComponent> {
        ValidComponent::deserialize(&self.engine, cwasm)
    }

    /// Runs a command to completion, or serves a service over HTTP (does not return normally).
    /// Dropping the future ends the guest.
    pub async fn run(
        &self,
        component: &ValidComponent,
        permission: &Permission,
        stdio: Stdio,
    ) -> Result<()> {
        self.run_with(component, permission, stdio, None).await
    }

    /// Like `run`, with the launcher the app may use (if it has `spawn`).
    pub(crate) async fn run_with(
        &self,
        component: &ValidComponent,
        permission: &Permission,
        stdio: Stdio,
        link: Option<Link>,
    ) -> Result<()> {
        let state = State {
            ctx: permission.to_wasi_ctx(component.kind(), stdio),
            http: WasiHttpCtx::new(),
            hooks: server::NoOutgoingRequests,
            table: ResourceTable::new(),
            spawner: Spawner::new(permission.may_spawn(), link),
        };
        let mut store = Store::new(&self.engine, state);
        self.set_epoch_deadline(&mut store);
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

    /// The engine checks epochs, so every store needs a deadline: the default one is "already
    /// over" and would trap the guest at once. With the clock, a guest that computes without
    /// calling the host gives control back to the executor at each epoch, where dropping the
    /// future ends it. Without it, the epoch never moves: the deadline is out of reach.
    fn set_epoch_deadline(&self, store: &mut Store<State>) {
        if self.ticker.is_some() {
            store.set_epoch_deadline(1);
            store.epoch_deadline_async_yield_and_update(1);
        } else {
            store.set_epoch_deadline(u64::MAX);
        }
    }
}
