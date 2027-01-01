// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_sync_inputs::hashes::maven_option_files;
use vlie_test_support as _;

/// REQ-0678: a comment of `maven.config` names no file, and neither does
/// an option without a value.
#[test]
fn maven_options_name_files_outside_comments() {
    let text = "# -s old.xml\n-T1C\n-s\nnew.xml\n  #--toolchains=t.xml\n\
                --global-settings=\n-gt global.xml\n--toolchains=own.xml\n";
    assert_eq!(
        maven_option_files(text),
        [
            ("-s", "new.xml"),
            ("-gt", "global.xml"),
            ("--toolchains", "own.xml"),
        ]
    );
}
