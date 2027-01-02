// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use vlie_bench_harness::facts::Facts;
use vlie_bench_harness::facts::positions::{Category, Expected, Site};
use vlie_bench_harness::facts::schema::Pos;

/// `A.java` declares one method a line from line 1, each called once from
/// `B.java` on the same line: `plain` breaks its call when a parameter is
/// added, `implemented` overrides a supertype method, and `overloaded` is
/// reached among two overloads.
fn facts() -> Facts {
    let method = |line: u32, name: &str, overrides: bool| {
        let overrides = if overrides {
            r#","overrides":true"#
        } else {
            ""
        };
        format!(
            r#"{{"k":"decl","file":"A.java","kind":"method","name":"{name}","owner":"p.A","sym":"p.A#{name}()","name_range":[{line},9,{line},20],"range":[{line},4,{line},40],"access":"public","static":false,"top":false{overrides}}}"#
        )
    };
    let call = |line: u32, name: &str, overloads: u32| {
        format!(
            r#"{{"k":"call","file":"B.java","range":[{line},8,{line},19],"caller":"p.B#m()","callee":"p.A#{name}()","callee_kind":"method","callee_file":"A.java","name":"{name}","ctx":"call","paren":[{line},20],"args":[],"overloads":{overloads}}}"#
        )
    };
    let text = [
        method(1, "plain", false),
        method(2, "implemented", true),
        method(3, "overloaded", false),
        call(1, "plain", 1),
        call(2, "implemented", 1),
        call(3, "overloaded", 2),
        r#"{"k":"summary","project":"p","jdk":"25","files":2,"compilations":1,"errors":0,"unresolved":0,"max_unresolved":0}"#.to_string(),
    ]
    .join("\n");
    Facts::parse(Path::new("/p"), &text).unwrap()
}

fn site(line: u32) -> Site {
    Site {
        file: PathBuf::from("/p/A.java"),
        position: Pos(line, 9),
        expected: Expected::Empty,
    }
}

/// REQ-3994: C3 and D2 edit only a method whose calls javac rejects once
/// a parameter is added; an overriding method and one a call reaches
/// among overloads leave each call resolving to another method.
#[test]
fn a_signature_edit_picks_only_a_method_javac_breaks_every_call_to() {
    let facts = facts();
    let sites = facts.positions(Category::SignatureEdit, 100);
    let picked: Vec<Pos> = sites.iter().map(|s| s.position).collect();
    assert_eq!(picked, vec![Pos(1, 9)]);
    assert_eq!(
        facts.signature_edit_dependents(&site(1)),
        vec![PathBuf::from("/p/B.java")]
    );
    assert!(facts.signature_edit_dependents(&site(2)).is_empty());
    assert!(facts.signature_edit_dependents(&site(3)).is_empty());
}

/// Navigation and formatting still draw on every called method.
#[test]
fn a_method_with_callers_keeps_overriding_and_overloaded_methods() {
    let facts = facts();
    let sites = facts.positions(Category::MethodWithCallers, 100);
    assert_eq!(sites.len(), 3);
}
