// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::{bare, type_tokens};

#[test]
fn a_qualified_type_prints_by_its_simple_names() {
    assert_eq!(
        type_tokens("java.util.Map<java.lang.String, a.B$C>[]"),
        ["Map", "<", "String", ",", "B$C", ">", "[", "]"]
    );
    assert_eq!(bare("get(int index) : E"), "get");
}
