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
    let permission = Permission::load(path);
    let executor = Executor::new()?;
    if !permission.may_spawn() {
        let component = executor.load(cwasm)?;
        return executor.run(&component, &permission, Stdio::Inherit).await;
    }
    // Only a launcher interrupts apps, so only here the epoch clock runs.
    let executor = executor.with_ticker()?;
    let component = executor.load(cwasm)?;
    let (console, _terminal) = Console::start()?;
    let launcher = Arc::new(Launcher::new(
        executor,
        AppCatalog::scan(Path::new(&apps_dir())),
        console,
    ));
    // `_terminal` outlives the shell: the terminal gets its settings back when it returns.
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

/// Why a child app was not started.
pub(crate) enum LaunchError {
    Catalog(CatalogError),
    /// Apps that may spawn are already nested `Link::MAX_DEPTH` deep.
    TooDeep,
}

impl From<CatalogError> for LaunchError {
    fn from(error: CatalogError) -> Self {
        Self::Catalog(error)
    }
}

/// A launcher, as seen from one running app: how deep that app is nested (the shell is 0, an app
/// it starts is 1, and so on). Bounded, so that apps that may spawn cannot start each other
/// without end.
#[derive(Clone)]
pub(crate) struct Link {
    launcher: Arc<Launcher>,
    depth: usize,
}

impl Link {
    /// The deepest an app may be nested. `run` from an app this deep is `too-deep`.
    pub(crate) const MAX_DEPTH: usize = 4;

    pub(crate) fn new(launcher: Arc<Launcher>, depth: usize) -> Self {
        Self { launcher, depth }
    }

    pub(crate) fn app_names(&self) -> Vec<String> {
        self.launcher.app_names()
    }

    /// Runs the catalog app `name`, one level deeper than the caller.
    pub(crate) async fn run_app(
        &self,
        name: &str,
        args: Vec<String>,
    ) -> Result<Outcome, LaunchError> {
        if self.depth >= Self::MAX_DEPTH {
            return Err(LaunchError::TooDeep);
        }
        let child = Self::new(self.launcher.clone(), self.depth + 1);
        Ok(self.launcher.run_app(name, args, child).await?)
    }
}

/// Starts apps from the catalog, one in the foreground at a time.
pub(crate) struct Launcher {
    executor: Executor,
    catalog: AppCatalog,
    console: Arc<Console>,
}

impl Launcher {
    pub(crate) fn new(executor: Executor, catalog: AppCatalog, console: Arc<Console>) -> Self {
        Self {
            executor,
            catalog,
            console,
        }
    }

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
            .run_with(
                component,
                permission,
                stdio,
                Some(Link::new(self.clone(), 0)),
            )
            .await
    }

    /// Runs the catalog app `name` in the foreground until it ends or the user presses Ctrl-C.
    /// `link` is what the app gets if it may spawn itself.
    async fn run_app(
        &self,
        name: &str,
        args: Vec<String>,
        link: Link,
    ) -> Result<Outcome, CatalogError> {
        let app = self.catalog.find(name)?;
        let (cwasm, permission) = self.catalog.read(app)?;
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
            .run_with(&component, &permission, stdio, Some(link));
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
