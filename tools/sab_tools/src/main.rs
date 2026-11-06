//! `sab_tools` — The Saboteur's command-line tools, one subcommand family per format, each a thin
//! layer over `sab_formats`. Every failure exits non-zero with a message naming what failed.

use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "\
usage:
  sab_tools lua compile <in.lua> <out> [--chunk-name <name>]
      Compile Lua 5.1 source to a bytecode chunk in the game's dialect (sab_formats::luac).
      <name> is the chunk's source name (debug info, error messages); default `@<in file name>`.
      The engine loads loose scripts from a script folder by the `.lua` extension only, so a
      compiled chunk dropped into e.g. DLC/01/Scripts must keep a `.lua` name
      (docs/formats/lua_scripts.md, \"Loose scripts in a folder\").";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match refs.as_slice() {
        ["lua", "compile", rest @ ..] => lua_compile(rest),
        _ => Err(USAGE.to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn lua_compile(args: &[&str]) -> Result<(), String> {
    let (input, output, chunk_name) = match args {
        [input, output] => {
            let name = Path::new(input)
                .file_name()
                .ok_or_else(|| format!("{input}: not a file path"))?
                .to_string_lossy();
            (*input, *output, format!("@{name}"))
        }
        [input, output, "--chunk-name", name] => (*input, *output, (*name).to_string()),
        _ => return Err(USAGE.to_string()),
    };
    let source = std::fs::read_to_string(input).map_err(|e| format!("read {input}: {e}"))?;
    let chunk = sab_formats::luac::compile(&source, &chunk_name)?;
    std::fs::write(output, &chunk).map_err(|e| format!("write {output}: {e}"))?;
    let written = std::fs::read(output).map_err(|e| format!("read back {output}: {e}"))?;
    if written != chunk {
        return Err(format!("{output}: the file read back differs from the chunk written"));
    }
    println!("{output}: {} bytes, chunk name {chunk_name}", chunk.len());
    Ok(())
}
