// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use vlie_core::javac_option_takes_value;

#[test]
fn an_option_takes_the_next_word_unless_its_value_is_in_its_own() {
    assert!(javac_option_takes_value("-d"));
    assert!(javac_option_takes_value("--release"));
    assert!(!javac_option_takes_value("--release=17"));
    assert!(!javac_option_takes_value("-Xlint:all"));
    assert!(!javac_option_takes_value("-Akey=value"));
    assert!(!javac_option_takes_value("-proc:none"));
}
