//! Host side of `jade:process/launcher` (wit/jade-process): lets an app that holds the `spawn`
//! permission start other apps.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use wasmtime::component::{Accessor, HasData, Linker};
use wasmtime::Result;

use crate::catalog::CatalogError;
use crate::executor::State;
use crate::launcher::{LaunchError, Link, Outcome};

mod bindings {
    wasmtime::component::bindgen!({
        path: "../../wit/jade-process",
        world: "shell",
        imports: { "jade:process/launcher.run": async | store },
        exports: { default: async },
    });
}

use bindings::jade::process::launcher::{ErrorCode, ExitStatus, Host, HostWithStore};

/// Whether an app is inside a `run` call. `run` is an async function, so a guest can call it
/// again before the first call returned; both would then fight for the terminal. The flag is
/// atomic because the guard that clears it lives in a future that may be dropped at any time.
#[derive(Clone, Default)]
pub(crate) struct RunSlot(Arc<AtomicBool>);

/// Holds the slot; dropping it (also when the call is cancelled) frees the slot.
struct RunGuard(Arc<AtomicBool>);

impl RunSlot {
    fn take(&self) -> Option<RunGuard> {
        self.0
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
            .then(|| RunGuard(self.0.clone()))
    }
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Who may call the launcher: only an app that was granted `spawn`.
#[derive(Clone)]
pub(crate) enum Spawner {
    Allowed { link: Link, slot: RunSlot },
    Denied,
}

impl Spawner {
    /// `Allowed` only if the app may spawn and there is a launcher at all.
    pub(crate) fn new(may_spawn: bool, link: Option<Link>) -> Self {
        match link {
            Some(link) if may_spawn => Self::Allowed {
                link,
                slot: RunSlot::default(),
            },
            _ => Self::Denied,
        }
    }

    fn apps(&self) -> Vec<String> {
        match self {
            Self::Allowed { link, .. } => link.app_names(),
            Self::Denied => Vec::new(),
        }
    }

    /// Runs the app in the foreground and says how it ended.
    async fn run(&self, name: &str, args: Vec<String>) -> Result<ExitStatus, ErrorCode> {
        let Self::Allowed { link, slot } = self else {
            return Err(ErrorCode::Denied);
        };
        let _guard = slot.take().ok_or(ErrorCode::Busy)?;
        match link.run_app(name, args).await {
            Ok(Outcome::Success) => Ok(ExitStatus::Success),
            Ok(Outcome::Failure) => Ok(ExitStatus::Failure),
            Ok(Outcome::Interrupted) => Ok(ExitStatus::Interrupted),
            Err(LaunchError::Catalog(CatalogError::NotFound)) => Err(ErrorCode::NotFound),
            Err(LaunchError::Catalog(CatalogError::Invalid)) => Err(ErrorCode::Invalid),
            Err(LaunchError::TooDeep) => Err(ErrorCode::TooDeep),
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
        Spawner::apps(self)
    }
}

impl<T> HostWithStore<T> for Process {
    async fn run(
        accessor: &Accessor<T, Self>,
        name: String,
        args: Vec<String>,
    ) -> Result<ExitStatus, ErrorCode> {
        let spawner = accessor.with(|mut access| access.get().clone());
        spawner.run(&name, args).await
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use jade_engine::Target;

    use super::{ErrorCode, ExitStatus, Spawner};
    use crate::catalog::AppCatalog;
    use crate::console::Console;
    use crate::executor::Executor;
    use crate::launcher::{Launcher, Link};

    /// A link to a launcher with an empty catalog, at `depth`.
    fn link(depth: usize) -> Link {
        let executor = Executor::with_target(Target::Pulley).unwrap();
        let catalog = AppCatalog::scan(Path::new("/nonexistent/apps"));
        let launcher = Launcher::new(executor, catalog, Console::new());
        Link::new(Arc::new(launcher), depth)
    }

    fn is_allowed(spawner: &Spawner) -> bool {
        matches!(spawner, Spawner::Allowed { .. })
    }

    #[test]
    fn only_an_app_that_may_spawn_and_has_a_launcher_is_allowed() {
        assert!(is_allowed(&Spawner::new(true, Some(link(0)))));
        assert!(!is_allowed(&Spawner::new(true, None)));
        assert!(!is_allowed(&Spawner::new(false, Some(link(0)))));
        assert!(!is_allowed(&Spawner::new(false, None)));
    }

    #[tokio::test]
    async fn an_app_without_spawn_gets_denied() {
        let spawner = Spawner::new(false, Some(link(1)));
        let result = spawner.run("hello", Vec::new()).await;
        assert!(matches!(result, Err(ErrorCode::Denied)));
        assert!(spawner.apps().is_empty());
    }

    #[tokio::test]
    async fn an_unknown_app_is_not_found() {
        let result = Spawner::new(true, Some(link(0)))
            .run("hello", Vec::new())
            .await;
        assert!(matches!(result, Err(ErrorCode::NotFound)));
    }

    #[tokio::test]
    async fn a_second_run_while_one_is_active_is_busy() {
        let spawner = Spawner::new(true, Some(link(0)));
        let Spawner::Allowed { slot, .. } = &spawner else {
            panic!("must be allowed");
        };
        let active = slot.take().expect("the slot is free");
        let busy: Result<ExitStatus, ErrorCode> = spawner.run("hello", Vec::new()).await;
        assert!(matches!(busy, Err(ErrorCode::Busy)));
        drop(active);
        let freed = spawner.run("hello", Vec::new()).await;
        assert!(matches!(freed, Err(ErrorCode::NotFound)));
    }

    #[tokio::test]
    async fn apps_nested_too_deep_are_refused() {
        let at_limit = Spawner::new(true, Some(link(Link::MAX_DEPTH)));
        let result = at_limit.run("hello", Vec::new()).await;
        assert!(matches!(result, Err(ErrorCode::TooDeep)));
        let below = Spawner::new(true, Some(link(Link::MAX_DEPTH - 1)));
        let result = below.run("hello", Vec::new()).await;
        assert!(matches!(result, Err(ErrorCode::NotFound)));
    }
}
