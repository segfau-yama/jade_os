//! Bindings of `jade:process/launcher`. The `wasi:cli/run` export of the world is the one `wasip3`
//! already provides, so only the import is generated here.

wasip3::wit_bindgen::generate!({
    path: "../../wit/jade-process",
    world: "shell",
    runtime_path: "wasip3::wit_bindgen::rt",
    with: { "wasi:cli/run@0.3.2": wasip3::exports::cli::run },
});
