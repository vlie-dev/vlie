// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::diagnostics::keymap::{CompilerKeyMap, Narrowing, split_narrowing};

/// ADR-0395 step 3: a fragment-narrowed descriptor key maps only the
/// diagnostics with that fragment, and the rest fall back to the codes
/// named without one.
#[test]
fn a_fragment_narrows_a_shared_javac_key() {
    let mut map = CompilerKeyMap::from_entries(&[("prob.found.req", &["J08001"])], &[], &[]);
    map.add_fragment_codes(
        "prob.found.req",
        "incompatible.ret.type.in.lambda",
        &["J08009"],
    );
    let key = "compiler.err.prob.found.req";
    assert_eq!(
        map.codes_narrowed(
            key,
            Some("compiler.misc.incompatible.ret.type.in.lambda"),
            None
        ),
        Some(&["J08009".to_string()][..])
    );
    assert_eq!(
        map.codes_narrowed(key, Some("compiler.misc.inconvertible.types"), None),
        Some(&["J08001".to_string()][..])
    );
    assert_eq!(
        split_narrowing("a.b(c.d)"),
        Some(Narrowing::Fragment("a.b", "c.d"))
    );
}
