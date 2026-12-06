//! The hidden subcommand `nick __bridge <piece> <operation> [args]` (NS-77, decision D1 of the
//! epic NS-76): while the launcher is bash (until the R5), each library ported to Rust is called
//! by bin/nick-agent through the binary, in the place of the bash it replaces. Temporary: it
//! goes away in the R5, with the bash side of each bridge (lib/<piece>/bridge.sh). Not shown in
//! the usage of `nick`: it is no text for the user, so a wrong use is an internal error, with the
//! code 2.
//!
//! The protocol is by lines and strict, in the style of `--check` (launch.rs: `parse_check`):
//! - `__bridge config load <file>`: what config_load did. One line `KEY=value` on stdout for
//!   each key that got a value, in the order of the registry, with its final value (bytes as
//!   they are: a value never has a line break, the reader is by line, nor a NUL, which it drops);
//!   the three warnings on stderr, byte by byte as bash wrote them; exit 0. A file that can't be
//!   read: `Erro: não consegui ler <file>: <reason>.` and exit 1.
//! - `__bridge config legacy-check <dir>`: what config_cwd_legacy_check did, with `<dir>` as the
//!   $PWD of bash (the logical path, which the message shows): nothing on stdout, the message on
//!   stderr, exit 0 or 1.
//!
//! Called by `handle_args` of main.rs before anything of the TUI (no database, no state dir).

use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::ExitCode;

use crate::config::{self, Legacy};

/// The usage of the bridge, in the internal error.
const USAGE: &str =
    "esperado __bridge config load <arquivo> ou __bridge config legacy-check <diretório>.";

/// Runs `nick __bridge <args>` (`args` without the `__bridge`) and gives the exit code.
pub fn run(args: &[OsString]) -> ExitCode {
    let args: Vec<&[u8]> = args.iter().map(|arg| arg.as_bytes()).collect();
    match args.as_slice() {
        [b"config", b"load", file] => load(OsStr::from_bytes(file)),
        [b"config", b"legacy-check", dir] => legacy_check(OsStr::from_bytes(dir)),
        _ => {
            eprintln!("Erro: uso interno do nick: {USAGE}");
            ExitCode::from(2)
        }
    }
}

/// `__bridge config load <file>`.
fn load(file: &OsStr) -> ExitCode {
    let bytes = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(err) => {
            let mut message = b"Erro: n\xc3\xa3o consegui ler ".to_vec();
            message.extend_from_slice(file.as_bytes());
            message.extend_from_slice(format!(": {err}.\n").as_bytes());
            write_err(&message);
            return ExitCode::FAILURE;
        }
    };
    let loaded = config::load(file.as_bytes(), &bytes);
    let mut out = Vec::new();
    for (key, value) in &loaded.values {
        out.extend_from_slice(key.as_bytes());
        out.push(b'=');
        out.extend_from_slice(value);
        out.push(b'\n');
    }
    let _ = std::io::stdout().lock().write_all(&out);
    write_err(&loaded.warnings);
    ExitCode::SUCCESS
}

/// `__bridge config legacy-check <dir>`.
fn legacy_check(dir: &OsStr) -> ExitCode {
    match config::legacy_check(dir, Path::exists) {
        Legacy::Silent => ExitCode::SUCCESS,
        Legacy::Warning(message) => {
            write_err(&message);
            ExitCode::SUCCESS
        }
        Legacy::Error(message) => {
            write_err(&message);
            ExitCode::FAILURE
        }
    }
}

/// Writes `bytes` on stderr, as they are.
fn write_err(bytes: &[u8]) {
    let _ = std::io::stderr().lock().write_all(bytes);
}
