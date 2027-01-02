// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Child executable for the paired process port contract.

use std::io::{self, Write as _};
use std::process::ExitCode;

fn main() -> io::Result<ExitCode> {
    let mode = std::env::var("VLIE_PORTS_PROCESS_CONTRACT_MODE").map_err(io::Error::other)?;
    let removed =
        std::env::var("VLIE_PORTS_PROCESS_CONTRACT_REMOVE").unwrap_or_else(|_| "absent".into());
    let overridden =
        std::env::var("VLIE_PORTS_PROCESS_CONTRACT_OVERRIDE").map_err(io::Error::other)?;
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "port:{removed}:{overridden}")?;
    if mode == "echo" {
        io::copy(&mut io::stdin().lock(), &mut stdout)?;
    }
    stdout.flush()?;
    let mut stderr = io::stderr().lock();
    match mode.as_str() {
        "fail" => {
            // Return without consuming the provided input.
            stderr.write_all(b"child failed")?;
            stderr.flush()?;
            Ok(ExitCode::from(7))
        }
        "echo" => {
            stderr.write_all(b"child diagnostic\0")?;
            stderr.flush()?;
            Ok(ExitCode::SUCCESS)
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("unknown process contract mode: {mode}"),
        )),
    }
}
