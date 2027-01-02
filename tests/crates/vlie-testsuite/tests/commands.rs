// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Command-line gold runner. Both executables are built together by CI.

use libtest_mimic::Arguments;
use vlie_test_support as _;

fn main() {
    let args = Arguments::from_args();
    let vlie = vlie_test_support::workspace_bin("vlie", "vlie");
    let vlied = vlie_test_support::workspace_bin("vlied", "vlied");
    assert_eq!(
        vlie.parent(),
        vlied.parent(),
        "client and engine must be siblings"
    );
    let trials = vlie_gold::command::command_trials(&vlie).expect("command gold trials");
    libtest_mimic::run(&args, trials).exit();
}
