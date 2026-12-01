//! Engine configuration shared by `jade-precompile` and `jade-runtime`. A `.cwasm` only loads into an
//! engine whose configuration and Wasmtime version match the one that produced it, so both sides
//! build their `Config` here.

use wasmtime::{Config, Result};

/// Code generation target: x86_64 machine code, or Pulley (Wasmtime's portable interpreter bytecode).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Native,
    Pulley,
}

impl Target {
    /// The target selected when jade-runtime is built with the `pulley` feature.
    pub const fn from_pulley_feature(pulley: bool) -> Self {
        if pulley {
            Target::Pulley
        } else {
            Target::Native
        }
    }
}

pub fn config(target: Target) -> Result<Config> {
    let mut config = Config::new();
    config.wasm_component_model_async(true);
    // Always an explicit target: it disables host CPU feature detection, so the code is baseline
    // x86_64 and loads on any CPU (the build host may have AVX-VNNI etc. that QEMU or the
    // deployment machine lacks). jade_os is x86_64 musl, hence the musl triple.
    config.target(match target {
        Target::Native => "x86_64-unknown-linux-musl",
        Target::Pulley => "pulley64",
    })?;
    Ok(config)
}
