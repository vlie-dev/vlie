// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_lsp_protocol::diagnostics::code_span;

#[test]
fn a_code_span_survives_backticks_inside() {
    assert_eq!(code_span("List<T>"), "`List<T>`");
    assert_eq!(code_span("a`b"), "``a`b``");
    assert_eq!(code_span("`x"), "`` `x ``");
}
