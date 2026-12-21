// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fn main() {
    println!("cargo:rerun-if-changed=src/fault.c");
    if std::env::var_os("CARGO_CFG_UNIX").is_some() {
        cc::Build::new().file("src/fault.c").compile("vlie_fault");
    }
}
