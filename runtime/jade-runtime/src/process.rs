//! Host side of `jade:process/launcher` (wit/jade-process): lets an app that holds the `spawn`
//! permission start other apps.

use std::sync::Arc;

use wasmtime::component::{Accessor, HasData, Linker};
use wasmtime::Result;

use crate::catalog::CatalogError;
use crate::executor::State;
use crate::launcher::{Launcher, Outcome};

mod bindings {
    wasmtime::component::bindgen!({
        path: "../../wit/jade-process",
        world: "shell",
        imports: { "jade:process/launcher.run": async | store },
        exports: { default: async },
    });
}

use bindings::jade::process::launcher::{ErrorCode, ExitStatus, Host, HostWithStore};

/// Who may call the launcher: only an app that was granted `spawn`.
#[derive(Clone)]
pub(crate) enum Spawner {
    Allowed(Arc<Launcher>),
    Denied,
}

impl Spawner {
    /// `Allowed` only if the app may spawn and there is a launcher at all.
    pub(crate) fn new(may_spawn: bool, launcher: Option<Arc<Launcher>>) -> Self {
        match launcher {
            Some(launcher) if may_spawn => Self::Allowed(launcher),
            _ => Self::Denied,
        }
    }
}

/// Marks the `jade:process` host implementation in the linker.
struct Process;

impl HasData for Process {
    type Data<'a> = &'a mut Spawner;
}

pub(crate) fn add_to_linker(linker: &mut Linker<State>) -> Result<()> {
    bindings::jade::process::launcher::add_to_linker::<State, Process>(linker, State::spawner)
}

impl Host for &mut Spawner {
    fn apps(&mut self) -> Vec<String> {
        match self {
            Spawner::Allowed(launcher) => launcher.app_names(),
            Spawner::Denied => Vec::new(),
        }
    }
}

impl<T> HostWithStore<T> for Process {
    async fn run(
        accessor: &Accessor<T, Self>,
        name: String,
        args: Vec<String>,
    ) -> Result<ExitStatus, ErrorCode> {
        let spawner = accessor.with(|mut access| access.get().clone());
        let launcher = match spawner {
            Spawner::Allowed(launcher) => launcher,
            Spawner::Denied => return Err(ErrorCode::Denied),
        };
        match launcher.run_app(&name, args).await {
            Ok(Outcome::Success) => Ok(ExitStatus::Success),
            Ok(Outcome::Failure) => Ok(ExitStatus::Failure),
            Ok(Outcome::Interrupted) => Ok(ExitStatus::Interrupted),
            Err(CatalogError::NotFound) => Err(ErrorCode::NotFound),
            Err(CatalogError::Invalid) => Err(ErrorCode::Invalid),
        }
    }
}
