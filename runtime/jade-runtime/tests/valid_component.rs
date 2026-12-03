//! Compiles tiny components for Pulley (runs on any host) and checks the WASI 0.3 rules.

use jade_engine::Target;
use jade_runtime::executor::Executor;
use jade_runtime::valid_component::{Kind, ValidComponent};
use jade_runtime::valid_cwasm::ValidCwasm;

mod common;
use common::TempFile;

/// A component exporting the interface `export` (an instance with one function), plus `imports`.
fn component_wat(imports: &[&str], export: Option<&str>) -> String {
    let imports: String = imports
        .iter()
        .map(|name| format!("(import \"{name}\" (instance))"))
        .collect();
    let export = export.map_or_else(String::new, |name| {
        format!("(instance $i (export \"run\" (func $f))) (export \"{name}\" (instance $i))")
    });
    format!(
        r#"(component {imports}
            (core module $m (func (export "f")))
            (core instance $c (instantiate $m))
            (func $f (canon lift (core func $c "f")))
            {export})"#
    )
}

fn compile(imports: &[&str], export: Option<&str>) -> TempFile {
    let engine = jade_engine::engine(Target::Pulley).unwrap();
    let cwasm = engine
        .precompile_component(component_wat(imports, export).as_bytes())
        .unwrap();
    TempFile::with_contents("component.cwasm", &cwasm)
}

fn load(imports: &[&str], export: Option<&str>) -> Result<ValidComponent, String> {
    let file = compile(imports, export);
    let cwasm = ValidCwasm::read(file.path()).unwrap();
    Executor::with_target(Target::Pulley)
        .unwrap()
        .load(cwasm)
        .map_err(|e| e.to_string())
}

#[test]
fn release_0_3_imports_are_accepted() {
    let imports = ["wasi:cli/stdout@0.3.2", "wasi:cli/stdin@0.3.10"];
    assert!(load(&imports, Some("wasi:cli/run@0.3.2")).is_ok());
}

#[test]
fn pre_release_import_is_rejected() {
    let error = load(
        &["wasi:cli/stdout@0.3.0-rc-2026-03-15"],
        Some("wasi:cli/run@0.3.0"),
    )
    .err()
    .expect("must fail");
    assert!(
        error.contains("unsupported import `wasi:cli/stdout@0.3.0-rc-2026-03-15`"),
        "{error}"
    );
}

#[test]
fn unversioned_export_is_rejected() {
    let error = load(&[], Some("wasi:cli/run")).err().expect("must fail");
    assert!(error.contains("no `wasi:cli/run@0.3.x`"), "{error}");
}

#[test]
fn run_export_is_a_command() {
    let component = load(&["wasi:cli/stdout@0.3.0"], Some("wasi:cli/run@0.3.0")).unwrap();
    assert_eq!(component.kind(), Kind::Command);
}

#[test]
fn handler_export_is_a_service() {
    let component = load(&[], Some("wasi:http/handler@0.3.0")).unwrap();
    assert_eq!(component.kind(), Kind::Service);
}

#[test]
fn non_0_3_wasi_import_is_rejected() {
    let error = load(&["wasi:io/poll@0.2.9"], Some("wasi:cli/run@0.3.0")).err();
    let error = error.expect("must fail");
    assert!(
        error.contains("unsupported import `wasi:io/poll@0.2.9`"),
        "{error}"
    );
}

#[test]
fn non_wasi_import_is_ignored() {
    let component = load(&["acme:logger/log@1.0.0"], Some("wasi:cli/run@0.3.0")).unwrap();
    assert_eq!(component.kind(), Kind::Command);
}

#[test]
fn launcher_import_is_accepted() {
    let imports = ["wasi:cli/stdout@0.3.2", "jade:process/launcher@0.1.0"];
    let component = load(&imports, Some("wasi:cli/run@0.3.2")).unwrap();
    assert_eq!(component.kind(), Kind::Command);
}

#[test]
fn missing_export_is_rejected() {
    let error = load(&[], None).err().expect("must fail");
    assert!(error.contains("no `wasi:cli/run@0.3.x`"), "{error}");
}

#[test]
fn pre_release_export_is_rejected() {
    let error = load(&[], Some("wasi:cli/run@0.3.0-rc-2026-03-15"))
        .err()
        .expect("must fail");
    assert!(error.contains("no `wasi:cli/run@0.3.x`"), "{error}");
}

#[test]
fn cwasm_from_another_target_is_rejected() {
    let file = compile(&[], Some("wasi:cli/run@0.3.0"));
    let cwasm = ValidCwasm::read(file.path()).unwrap();
    let native = Executor::with_target(Target::Native).unwrap();
    assert!(native.load(cwasm).is_err());
}
