//! A deserialized component that passed the WASI 0.3 (p3) check.

use wasmtime::component::Component;
use wasmtime::{format_err, Engine, Result};

use crate::valid_cwasm::ValidCwasm;

/// What a component exports: a command (`wasi:cli/run`) or an HTTP service (`wasi:http/handler`).
#[derive(Clone, Copy)]
pub(crate) enum Kind {
    Command,
    Service,
}

/// A component that only imports `wasi:*@0.3.x` and exports a command or service. The fields are
/// private and `deserialize` is the only constructor, so nothing runs without this check.
pub(crate) struct ValidComponent {
    component: Component,
    kind: Kind,
}

impl ValidComponent {
    /// Deserializes `cwasm` for `engine` and checks that it is a WASI 0.3 command or service.
    pub(crate) fn deserialize(engine: &Engine, cwasm: ValidCwasm) -> Result<Self> {
        // SAFETY: `Component::deserialize` trusts its input to be output of `Engine::precompile_component`;
        // arbitrary bytes can execute arbitrary code. The file is the app baked into the initramfs by
        // image/build.sh (or a path the operator passes), never network input. Wasmtime still rejects
        // artifacts from another Wasmtime version, target or configuration.
        let component = unsafe { Component::deserialize(engine, cwasm.as_bytes())? };
        let kind = check_p3(&component, engine)?;
        Ok(Self { component, kind })
    }

    pub(crate) fn kind(&self) -> Kind {
        self.kind
    }

    pub(crate) fn component(&self) -> &Component {
        &self.component
    }
}

/// Core of the p3 check: accepts only `wasi:*@0.3.x` imports and requires a `wasi:cli/run@0.3.x`
/// or `wasi:http/handler@0.3.x` export.
fn check_p3(component: &Component, engine: &Engine) -> Result<Kind> {
    let ty = component.component_type();
    for (name, _) in ty.imports(engine) {
        if name.starts_with("wasi:") && !is_wasi_03(name) {
            return Err(format_err!(
                "not a WASI 0.3 component: unsupported import `{name}`"
            ));
        }
    }
    let exports_03 = |iface: &str| {
        ty.exports(engine).any(|(name, _)| {
            name.split_once('@').is_some_and(|(n, _)| n == iface) && is_wasi_03(name)
        })
    };
    if exports_03("wasi:cli/run") {
        Ok(Kind::Command)
    } else if exports_03("wasi:http/handler") {
        Ok(Kind::Service)
    } else {
        Err(format_err!(
            "not a WASI 0.3 command or service component: no `wasi:cli/run@0.3.x` or `wasi:http/handler@0.3.x` export"
        ))
    }
}

/// True for `iface@0.3.N` (N numeric); pre-release suffixes such as `-rc-...` are rejected.
fn is_wasi_03(name: &str) -> bool {
    name.split_once('@')
        .and_then(|(_, version)| version.strip_prefix("0.3."))
        .is_some_and(|patch| !patch.is_empty() && patch.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_release_0_3() {
        assert!(is_wasi_03("wasi:cli/run@0.3.2"));
        assert!(!is_wasi_03("wasi:cli/run@0.3.0-rc-2026-03-15"));
        assert!(!is_wasi_03("wasi:io/poll@0.2.9"));
        assert!(!is_wasi_03("wasi:cli/run"));
        assert!(!is_wasi_03("wasi:cli/run@0.3."));
    }
}
