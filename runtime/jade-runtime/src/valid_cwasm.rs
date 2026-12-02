//! Bytes of a precompiled component (`.cwasm`), checked to be one.

use wasmtime::{format_err, Engine, Precompiled, Result};

/// The bytes of a `.cwasm` file. Only Wasmtime's header check is applied here: this does not
/// establish that the bytes are trustworthy. Deserializing them (see `ValidComponent`) requires a
/// trusted source; Wasmtime only rejects artifacts from another version, target or configuration.
pub struct ValidCwasm(Vec<u8>);

impl ValidCwasm {
    /// Reads `path`; fails if it is unreadable or not a precompiled component (e.g. a plain `.wasm`).
    pub fn read(path: &str) -> Result<Self> {
        let bytes = std::fs::read(path).map_err(|e| format_err!("cannot read `{path}`: {e}"))?;
        if !matches!(
            Engine::detect_precompiled(&bytes),
            Some(Precompiled::Component)
        ) {
            return Err(format_err!(
                "`{path}` is not a precompiled component (.cwasm); run it through jade-precompile first"
            ));
        }
        Ok(Self(bytes))
    }

    pub(crate) fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}
