// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The host-call table against what a script really finds.

use std::collections::BTreeSet;

use vlie_script::HOST_CALLS;

use crate::support::{json, workspace};

/// A call missing from the table would have no stability (REQ-0795).
#[test]
fn the_table_holds_every_call_a_script_can_make() {
    let db = workspace(&[("A.java", "class A { int f(int n) { return n; } }")]);
    let mut found = BTreeSet::from(["rename_preview".to_owned()]);
    for (name, value) in [
        ("workspace", "workspace"),
        ("file", "workspace.file('A.java')"),
        ("declaration", "workspace.find('A').items[0]"),
        ("declaration", "workspace.find('A#f').items[0]"),
        ("node", "workspace.file('A.java').node_at((1, 1))"),
    ] {
        let calls = json(
            &db,
            &format!(
                "x = {value}\n[n for n in dir(x) if type(getattr(x, n)) == type(workspace.files)]"
            ),
        );
        let calls = calls.as_array().expect("a list of names").iter();
        found.extend(calls.map(|call| format!("{name}.{}", call.as_str().expect("a name"))));
    }
    let listed: BTreeSet<String> = HOST_CALLS.iter().map(|c| c.name.to_owned()).collect();
    assert_eq!(found, listed);
    let reference = vlie_script::reference();
    for call in HOST_CALLS {
        let line = format!(
            "- {}({}) [{}]",
            call.name,
            call.params,
            call.stability.as_str()
        );
        assert!(reference.contains(&line), "{line}");
    }
}
