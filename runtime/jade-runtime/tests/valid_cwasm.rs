use jade_runtime::valid_cwasm::ValidCwasm;

mod common;
use common::TempFile;

fn read_error(path: &str) -> String {
    ValidCwasm::read(path).err().expect("must fail").to_string()
}

#[test]
fn unreadable_path_is_reported() {
    let error = read_error("/nonexistent/app.cwasm");
    assert!(
        error.contains("cannot read `/nonexistent/app.cwasm`"),
        "{error}"
    );
}

#[test]
fn plain_wasm_is_rejected() {
    let file = TempFile::with_contents("plain.wasm", b"\0asm\x0d\0\x01\0");
    let error = read_error(file.path());
    assert!(error.contains("not a precompiled component"), "{error}");
}

#[test]
fn elf_without_wasmtime_header_is_rejected() {
    let file = TempFile::with_contents("fake.cwasm", b"\x7fELF\x02\x01\x01\0");
    let error = read_error(file.path());
    assert!(error.contains("not a precompiled component"), "{error}");
}
