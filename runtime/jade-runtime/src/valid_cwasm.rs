//! Bytes of a precompiled component (`.cwasm`), checked to be one.

use wasmtime::{format_err, Result};

/// The bytes of a `.cwasm` file. Only the ELF header is checked here: this does not establish that
/// the bytes are trustworthy. Deserializing them (see `ValidComponent`) requires a trusted source;
/// Wasmtime only rejects artifacts from another version, target or configuration.
pub(crate) struct ValidCwasm(Vec<u8>);

impl ValidCwasm {
    /// Reads `path`; fails if it is unreadable or not a precompiled component (e.g. a plain `.wasm`).
    pub(crate) fn read(path: &str) -> Result<Self> {
        let bytes = std::fs::read(path).map_err(|e| format_err!("cannot read `{path}`: {e}"))?;
        if !is_cwasm(&bytes) {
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

/// Compiled components (`jade-precompile`) are ELF files; a plain `.wasm` starts with `\0asm`.
fn is_cwasm(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x7fELF")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_compiled_component() {
        assert!(is_cwasm(b"\x7fELF\x02\x01"));
        assert!(!is_cwasm(b"\0asm\x0d\0\x01\0"));
    }
}
