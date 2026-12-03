//! The clock that makes a running guest interruptible: it advances the engine's epoch.

use std::thread::JoinHandle;
use std::time::Duration;

use wasmtime::{format_err, Engine, Result};

/// Time between two epochs: how long a guest can run before the host may interrupt it.
const EPOCH_TICK: Duration = Duration::from_millis(10);

/// Advances the engine's epoch on a thread of its own (a computing guest blocks the executor, so
/// a task could not). The thread ends with the engine.
pub(crate) struct Ticker(JoinHandle<()>);

impl Ticker {
    pub(crate) fn start(engine: &Engine) -> Result<Self> {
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
            .map(Self)
            .map_err(|e| format_err!("cannot start the epoch thread: {e}"))
    }

    /// False once the engine is gone and the thread has ended.
    pub(crate) fn is_running(&self) -> bool {
        !self.0.is_finished()
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use jade_engine::Target;

    use super::Ticker;

    #[test]
    fn the_ticker_ends_with_its_engine() {
        let engine = jade_engine::engine(Target::Pulley).unwrap();
        let ticker = Ticker::start(&engine).unwrap();
        assert!(ticker.is_running());
        drop(engine);
        let until = Instant::now() + Duration::from_secs(5);
        while ticker.is_running() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!ticker.is_running());
    }
}
