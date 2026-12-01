//! Compiles a WebAssembly component to a `.cwasm` that jade-runtime loads without a compiler.
//! Usage: jade-precompile <native|pulley> <in.wasm> <out.cwasm>
//! The target must match the one jade-runtime was built for (`pulley` feature = pulley).

use std::process::ExitCode;

use jade_engine::Target;
use wasmtime::{format_err, Engine, Result};

fn run(args: &[String]) -> Result<()> {
    let [target, input, output] = args else {
        return Err(format_err!(
            "usage: jade-precompile <native|pulley> <in.wasm> <out.cwasm>"
        ));
    };
    let target = match target.as_str() {
        "native" => Target::Native,
        "pulley" => Target::Pulley,
        other => return Err(format_err!("unknown target `{other}` (native or pulley)")),
    };
    let engine = Engine::new(&jade_engine::config(target)?)?;
    let wasm = std::fs::read(input).map_err(|e| format_err!("cannot read `{input}`: {e}"))?;
    let cwasm = engine.precompile_component(&wasm)?;
    std::fs::write(output, cwasm).map_err(|e| format_err!("cannot write `{output}`: {e}"))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("jade-precompile: {e:?}");
            ExitCode::FAILURE
        }
    }
}
