// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `editorconfig` core command line over Vlie's resolver, which the
//! official core test suite drives. It is a test adapter and is not shipped.
//!
//! `editorconfig [-f <name>] [-b <version>] <file>...` prints `key=value`
//! lines, under a `[<file>]` header each when there are several files.

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use vlie_sync_dispatch::{EditorConfigLookup, SpecVersion};

fn main() -> ExitCode {
    match run(std::env::args_os().skip(1), &mut io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            // Nothing is left to report a failed report to.
            let _ = writeln!(io::stderr(), "editorconfig: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(mut args: impl Iterator<Item = OsString>, out: &mut impl Write) -> Result<(), String> {
    let mut lookup = EditorConfigLookup::default();
    let mut files = Vec::new();
    while let Some(arg) = args.next() {
        let mut value = |flag| args.next().ok_or(format!("{flag} needs a value"));
        match arg.to_str() {
            Some("-v" | "--version") => {
                return writeln!(
                    out,
                    "EditorConfig Vlie core - Specification Version {}",
                    SpecVersion::CURRENT
                )
                .map_err(|error| error.to_string());
            }
            Some("-f") => lookup.file_name = value("-f")?.into(),
            Some("-b") => {
                lookup.version = value("-b")?
                    .to_string_lossy()
                    .parse()
                    .map_err(|error: vlie_sync_dispatch::SpecVersionError| error.to_string())?;
            }
            _ => files.push(arg),
        }
    }
    if files.is_empty() {
        return Err("usage: editorconfig [-f <name>] [-b <version>] <file>...".to_owned());
    }
    print(&lookup, &files, out).map_err(|error| error.to_string())
}

fn print(lookup: &EditorConfigLookup, files: &[OsString], out: &mut impl Write) -> io::Result<()> {
    for file in files {
        if files.len() > 1 {
            writeln!(out, "[{}]", Path::new(file).display())?;
        }
        for (name, value) in lookup.properties(Path::new(file)).iter() {
            writeln!(out, "{name}={value}")?;
        }
    }
    Ok(())
}
