use std::path::PathBuf;

use jade_engine::Target;
use jade_runtime::catalog::{AppCatalog, AppName, CatalogError};

fn names(candidates: &[&str]) -> Vec<bool> {
    candidates
        .iter()
        .map(|name| AppName::parse(name).is_some())
        .collect()
}

#[test]
fn only_letters_digits_and_dashes_are_names() {
    let accepted = names(&["hello", "line-echo", "App2", "a", "-"]);
    assert!(accepted.iter().all(|&ok| ok));
}

#[test]
fn paths_and_other_characters_are_rejected() {
    let rejected = names(&[
        "",
        "..",
        "../x",
        "a/b",
        "/apps/hello",
        "a.b",
        "a b",
        "a_b",
        "hello\n",
        "é",
        "a\0",
    ]);
    assert!(rejected.iter().all(|&ok| !ok));
}

/// A directory with the given files, removed on drop.
struct Dir(PathBuf);

impl Dir {
    fn with_files(test: &str, files: &[&str]) -> Self {
        let dir = std::env::temp_dir().join(format!("jade-catalog-{}-{test}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for file in files {
            std::fs::write(dir.join(file), b"").unwrap();
        }
        Self(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn scan_lists_valid_cwasm_names_sorted() {
    let dir = Dir::with_files(
        "scan",
        &[
            "spin.cwasm",
            "hello.cwasm",
            "hello.caps",
            "bad name.cwasm",
            "notes.txt",
        ],
    );
    assert_eq!(AppCatalog::scan(&dir.0).names(), ["hello", "spin"]);
}

#[test]
fn only_listed_names_are_found() {
    let dir = Dir::with_files("find", &["hello.cwasm"]);
    let catalog = AppCatalog::scan(&dir.0);
    assert_eq!(catalog.find("hello").map(AppName::as_str), Ok("hello"));
    for name in ["nosuch", "../hello", "hello/", "", "hello.cwasm"] {
        assert_eq!(
            catalog.find(name).err(),
            Some(CatalogError::NotFound),
            "{name}"
        );
    }
}

#[test]
fn missing_directory_is_an_empty_catalog() {
    let catalog = AppCatalog::scan(&PathBuf::from("/nonexistent/apps"));
    assert!(catalog.names().is_empty());
}

#[test]
fn a_listed_file_that_is_not_a_cwasm_is_invalid() {
    let dir = Dir::with_files("invalid", &["hello.cwasm"]);
    let catalog = AppCatalog::scan(&dir.0);
    let error = catalog.read(catalog.find("hello").unwrap()).err();
    assert_eq!(error, Some(CatalogError::Invalid));
}

#[test]
fn a_listed_cwasm_is_read_with_its_caps() {
    let engine = jade_engine::engine(Target::Pulley).unwrap();
    let cwasm = engine.precompile_component(b"(component)").unwrap();
    let dir = Dir::with_files("read", &[]);
    std::fs::write(dir.0.join("shell.cwasm"), &cwasm).unwrap();
    std::fs::write(dir.0.join("shell.caps"), b"spawn\n").unwrap();
    std::fs::write(dir.0.join("plain.cwasm"), &cwasm).unwrap();
    let catalog = AppCatalog::scan(&dir.0);
    let (_, shell) = catalog.read(catalog.find("shell").unwrap()).unwrap();
    let (_, plain) = catalog.read(catalog.find("plain").unwrap()).unwrap();
    assert!(shell.may_spawn());
    assert!(!plain.may_spawn());
}
