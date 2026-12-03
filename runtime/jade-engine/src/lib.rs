//! Engine shared by `jade-precompile` and `jade-runtime`. A `.cwasm` only loads into an engine whose
//! configuration and Wasmtime version match the one that produced it, so both sides build their
//! `Engine` here.

use wasmtime::{Config, Engine, Result};

/// Code generation target: x86_64 machine code, or Pulley (Wasmtime's portable interpreter bytecode).
pub enum Target {
    Native,
    Pulley,
}

pub fn engine(target: Target) -> Result<Engine> {
    let mut config = Config::new();
    config.wasm_component_model_async(true);
    // Lets the host interrupt a guest that never yields (Ctrl-C on an endless loop). Part of the
    // configuration a `.cwasm` is checked against, so jade-precompile gets it from here too.
    config.epoch_interruption(true);
    // Always an explicit target: it disables host CPU feature detection, so the code is baseline
    // x86_64 and loads on any CPU (the build host may have AVX-VNNI etc. that QEMU or the
    // deployment machine lacks). jade_os is x86_64 musl, hence the musl triple.
    config.target(match target {
        Target::Native => "x86_64-unknown-linux-musl",
        Target::Pulley => "pulley64",
    })?;
    Engine::new(&config)
}
