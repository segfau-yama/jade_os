//! Runs a validated component with the permissions it was granted.

use jade_engine::Target;
use std::sync::Arc;
use std::time::Duration;

use wasmtime::component::{Linker, ResourceTable};
use wasmtime::{format_err, Engine, Result, Store};
use wasmtime_wasi::p3::bindings::Command;
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};
use wasmtime_wasi_http::p3::bindings::Service;
use wasmtime_wasi_http::{WasiHttpCtx, WasiHttpCtxView, WasiHttpView};

use crate::launcher::Launcher;
use crate::permission::{Permission, Stdio};
use crate::process::{self, Spawner};
use crate::server;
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

/// Time between two epochs: how long a guest can run before the host may interrupt it.
const EPOCH_TICK: Duration = Duration::from_millis(10);

/// Advances the engine's epoch on a thread of its own (a computing guest blocks the executor, so
/// a task could not). The thread ends with the engine.
fn spawn_epoch_ticker(engine: &Engine) -> Result<()> {
    let weak = engine.weak();
    std::thread::Builder::new()
        .name("epoch".into())
        .spawn(move || {
            while let Some(engine) = weak.upgrade() {
                engine.increment_epoch();
                drop(engine);
                std::thread::sleep(EPOCH_TICK);
            }
        })
        .map(drop)
        .map_err(|e| format_err!("cannot start the epoch thread: {e}"))
}

/// Wasmtime engine plus a linker with the WASI p3 and HTTP p3 interfaces.
pub struct Executor {
    engine: Engine,
    linker: Linker<State>,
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
        spawn_epoch_ticker(&engine)?;
        Ok(Self { engine, linker })
    }

    /// Deserializes `cwasm` with this executor's engine and checks that it is a WASI 0.3
    /// command or service.
    pub fn load(&self, cwasm: ValidCwasm) -> Result<ValidComponent> {
        ValidComponent::deserialize(&self.engine, cwasm)
    }

    /// Runs a command to completion, or serves a service over HTTP (does not return normally).
    pub async fn run(&self, component: &ValidComponent, permission: &Permission) -> Result<()> {
        self.run_with(component, permission, Stdio::Inherit, None)
            .await
    }

    /// Like `run`, with the given stdio and the launcher the app may use (if it has `spawn`).
    pub(crate) async fn run_with(
        &self,
        component: &ValidComponent,
        permission: &Permission,
        stdio: Stdio,
        launcher: Option<Arc<Launcher>>,
    ) -> Result<()> {
        let state = State {
            ctx: permission.to_wasi_ctx(component.kind(), stdio),
            http: WasiHttpCtx::new(),
            hooks: server::NoOutgoingRequests,
            table: ResourceTable::new(),
            spawner: Spawner::new(permission.may_spawn(), launcher),
        };
        let mut store = Store::new(&self.engine, state);
        // A guest that computes without calling the host would never let the host stop it: at each
        // epoch it gives control back to the executor, where dropping the future ends it.
        store.set_epoch_deadline(1);
        store.epoch_deadline_async_yield_and_update(1);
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
