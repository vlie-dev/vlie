// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Forwards `VLIE_TEST_UPGRADE_BUILD` cfg to `vlie-tests` integration tests.

fn main() {
    println!("cargo:rerun-if-env-changed=VLIE_TEST_UPGRADE_BUILD");
    println!("cargo:rustc-check-cfg=cfg(vlie_test_upgrade_build)");
    if option_env!("VLIE_TEST_UPGRADE_BUILD").is_some() {
        println!("cargo:rustc-cfg=vlie_test_upgrade_build");
    }
}
