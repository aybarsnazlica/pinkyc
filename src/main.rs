//! Command-line entry point for building and running Pinky programs.

mod ast;
mod bytecode;
mod compiler;
mod lexer;
mod parser;
mod vm;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::{env, fs, io};

const USAGE: &str = "Usage: pinky build <source.pinky>\n       pinky run <source.pinky|file.pbc>";

fn is_bytecode(path: &Path) -> bool {
    path.extension() == Some(OsStr::new("pbc"))
}

/// Compiles a source file and returns the path to its sibling `.pbc` file.
fn build(source_path: &Path) -> Result<PathBuf, String> {
    if is_bytecode(source_path) {
        return Err("build expects Pinky source, not a .pbc file".into());
    }
    let source = fs::read_to_string(source_path)
        .map_err(|err| format!("reading {}: {err}", source_path.display()))?;
    let code =
        compiler::compile(&source).map_err(|err| format!("{}: {err}", source_path.display()))?;
    let bytes = bytecode::encode(&code)?;
    let output_path = source_path.with_extension("pbc");
    fs::write(&output_path, bytes)
        .map_err(|err| format!("writing {}: {err}", output_path.display()))?;
    Ok(output_path)
}

/// Loads a `.pbc` file and sends the VM's output to standard output.
fn run(path: &Path) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|err| format!("reading {}: {err}", path.display()))?;
    let code = bytecode::decode(&bytes).map_err(|err| format!("{}: {err}", path.display()))?;
    vm::run(&code, &mut io::stdout().lock()).map_err(|err| format!("{}: {err}", path.display()))
}

fn cli() -> Result<(), String> {
    let mut args = env::args_os().skip(1);
    let command = args.next().ok_or(USAGE)?;
    if (command == "--help" || command == "-h") && args.len() == 0 {
        println!("{USAGE}");
        return Ok(());
    }
    let path = PathBuf::from(args.next().ok_or(USAGE)?);
    if args.len() != 0 {
        return Err(USAGE.into());
    }
    match command.to_str() {
        Some("build") => build(&path).map(|_| ()),
        Some("run") if is_bytecode(&path) => run(&path),
        Some("run") => run(&build(&path)?),
        _ => Err(USAGE.into()),
    }
}

fn main() -> ExitCode {
    match cli() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{err}");
            ExitCode::FAILURE
        }
    }
}
