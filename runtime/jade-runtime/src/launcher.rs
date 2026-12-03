//! Entry point of the runtime: loads an app from disk and runs it. An app with the `spawn`
//! permission (the shell) also gets a `Launcher` to start other apps with.

use std::path::Path;
use std::sync::Arc;

use wasmtime::Result;

use crate::catalog::{AppCatalog, CatalogError};
use crate::console::Console;
use crate::executor::Executor;
use crate::permission::{Permission, Stdio};
use crate::valid_component::{Kind, ValidComponent};
use crate::valid_cwasm::ValidCwasm;

/// Loads the `.cwasm` at `path`, then runs it as a command or serves it as an HTTP service.
pub async fn run(path: &str) -> Result<()> {
    let cwasm = ValidCwasm::read(path)?;
    let executor = Executor::new()?;
    let component = executor.load(cwasm)?;
    let permission = Permission::load(path);
    if !permission.may_spawn() {
        return executor.run(&component, &permission).await;
    }
    let launcher = Arc::new(Launcher {
        executor,
        catalog: AppCatalog::scan(Path::new(&apps_dir())),
        console: Console::start()?,
    });
    launcher.run_foreground(&component, &permission, path).await
}

/// Where the apps are. `JADE_APPS_DIR` overrides it (e.g. on a dev host).
fn apps_dir() -> String {
    std::env::var("JADE_APPS_DIR").unwrap_or_else(|_| AppCatalog::DEFAULT_DIR.into())
}

/// How a child app ended.
pub(crate) enum Outcome {
    Success,
    Failure,
    Interrupted,
}

/// Starts apps from the catalog, one in the foreground at a time.
pub(crate) struct Launcher {
    executor: Executor,
    catalog: AppCatalog,
    console: Arc<Console>,
}

impl Launcher {
    pub(crate) fn app_names(&self) -> Vec<String> {
        self.catalog.names()
    }

    /// Runs the first app (the shell) with the console as its stdin.
    async fn run_foreground(
        self: &Arc<Self>,
        component: &ValidComponent,
        permission: &Permission,
        name: &str,
    ) -> Result<()> {
        let (stdin, _attachment) = self.console.attach();
        let stdio = Stdio::Console {
            stdin,
            args: vec![name.to_owned()],
        };
        self.executor
            .run_with(component, permission, stdio, Some(self.clone()))
            .await
    }

    /// Runs the catalog app `name` in the foreground until it ends or the user presses Ctrl-C.
    pub(crate) async fn run_app(
        self: &Arc<Self>,
        name: &str,
        args: Vec<String>,
    ) -> Result<Outcome, CatalogError> {
        let (cwasm, permission) = self.catalog.read(name)?;
        let component = self
            .executor
            .load(cwasm)
            .ok()
            .filter(|component| component.kind() == Kind::Command)
            .ok_or(CatalogError::Invalid)?;
        let (stdin, attachment) = self.console.attach();
        let stdio = Stdio::Console {
            stdin,
            args: [name.to_owned()].into_iter().chain(args).collect(),
        };
        let run = self
            .executor
            .run_with(&component, &permission, stdio, Some(self.clone()));
        // Losing the race drops `run`, which ends the guest.
        Ok(tokio::select! {
            result = run => match result {
                Ok(()) => Outcome::Success,
                Err(e) => {
                    log_failure(name, &e);
                    Outcome::Failure
                }
            },
            () = attachment.interrupted() => Outcome::Interrupted,
        })
    }
}

fn log_failure(name: &str, error: &wasmtime::Error) {
    use std::io::Write;
    // `writeln!` instead of `eprintln!`: as PID 1 a closed stderr must not panic.
    let _ = writeln!(std::io::stderr(), "jade-runtime: {name}: {error}");
}
