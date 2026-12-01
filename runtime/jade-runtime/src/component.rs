//! Loads a precompiled component and checks that it is a WASI 0.3 command or service.

use wasmtime::component::Component;
use wasmtime::{format_err, Engine, Precompiled, Result};

/// What a component exports: a command (`wasi:cli/run`) or an HTTP service (`wasi:http/handler`).
pub enum Kind {
    Command,
    Service,
}

/// Loads the `.cwasm` at `path`, which must be trusted: see the safety comment below.
pub fn load(engine: &Engine, path: &str) -> Result<(Component, Kind)> {
    let bytes = std::fs::read(path).map_err(|e| format_err!("cannot read `{path}`: {e}"))?;
    if !matches!(
        Engine::detect_precompiled(&bytes),
        Some(Precompiled::Component)
    ) {
        return Err(format_err!(
            "`{path}` is not a precompiled component (.cwasm); run it through jade-precompile first"
        ));
    }
    // SAFETY: `Component::deserialize` trusts its input to be output of `Engine::precompile_component`;
    // arbitrary bytes can execute arbitrary code. The file is the app baked into the initramfs by
    // image/build.sh (or a path the operator passes), never network input. Wasmtime still rejects
    // artifacts from another Wasmtime version, target or configuration.
    let component = unsafe { Component::deserialize(engine, &bytes)? };
    let kind = check_p3(&component, engine)?;
    Ok((component, kind))
}

/// Core of the p3 check: accepts only `wasi:*@0.3.x` imports and requires a `wasi:cli/run@0.3.x`
/// or `wasi:http/handler@0.3.x` export.
fn check_p3(component: &Component, engine: &Engine) -> Result<Kind> {
    let ty = component.component_type();
    for (name, _) in ty.imports(engine) {
        if name.starts_with("wasi:") && wasi_03_interface(name).is_none() {
            return Err(format_err!(
                "not a WASI 0.3 component: unsupported import `{name}`"
            ));
        }
    }
    let exports_03 = |interface: &str| {
        ty.exports(engine)
            .any(|(name, _)| wasi_03_interface(name) == Some(interface))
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

/// Returns `interface` for `interface@0.3.N` (N numeric); pre-release suffixes such as `-rc-...`
/// are rejected.
fn wasi_03_interface(name: &str) -> Option<&str> {
    let (interface, version) = name.split_once('@')?;
    let patch = version.strip_prefix("0.3.")?;
    (!patch.is_empty() && patch.bytes().all(|b| b.is_ascii_digit())).then_some(interface)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_release_0_3() {
        assert_eq!(
            wasi_03_interface("wasi:cli/run@0.3.2"),
            Some("wasi:cli/run")
        );
        for rejected in [
            "wasi:cli/run@0.3.0-rc-2026-03-15",
            "wasi:io/poll@0.2.9",
            "wasi:cli/run",
            "wasi:cli/run@0.3.",
        ] {
            assert_eq!(wasi_03_interface(rejected), None, "{rejected}");
        }
    }
}
