// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

const SUMMARY: &str = r#"{"k":"summary","project":"p","jdk":"25","files":1,"errors":0,"unresolved":0,"max_unresolved":0}"#;

#[test]
fn a_constructor_call_s_signature_is_named_by_its_class() {
    let call: super::super::schema::Call = serde_json::from_value(serde_json::json!({
        "k": "call", "file": "A.java", "range": [1, 0, 1, 4], "caller": "p.A#m()",
        "callee": "p.Outer$Std#<init>(p.Name)", "callee_kind": "constructor",
        "name": "this", "ctx": "call", "paren": [1, 4], "args": [], "overloads": 2
    }))
    .unwrap();
    assert_eq!(signature_name(&call), "Std");
}

/// An outline lists members, so a method of an anonymous class inside
/// another method's body isn't expected among a file's symbols.
#[test]
fn a_member_inside_a_body_is_not_an_expected_symbol() {
    let decl = |kind: &str, name: &str, range: [u32; 4]| {
        format!(
            r#"{{"k":"decl","file":"A.java","kind":"{kind}","name":"{name}","owner":"p","sym":"p.{name}","name_range":[{0},0,{0},1],"range":[{0},{1},{2},{3}],"access":"public","static":false,"top":false}}"#,
            range[0], range[1], range[2], range[3]
        )
    };
    let text = [
        decl("class", "A", [0, 0, 20, 1]),
        decl("field", "count", [1, 4, 1, 14]),
        decl("method", "run", [2, 4, 10, 5]),
        decl("method", "call", [4, 12, 6, 13]),
        r#"{"k":"summary","project":"p","jdk":"25","files":1,"errors":0,"unresolved":0,"max_unresolved":0}"#.to_string(),
    ]
    .join("\n");
    let facts = Facts::parse(std::path::Path::new("/p"), &text).unwrap();
    assert_eq!(facts.declared_names("A.java"), ["A", "count", "run"]);
}

/// javac starts each declaration of `int a, b;` at the shared type, so `b`'s
/// range holds `a`'s, and an outline still lists both.
#[test]
fn fields_declared_together_are_all_expected_symbols() {
    let field = |name: &str, column: u32, end: u32| {
        format!(
            r#"{{"k":"decl","file":"A.java","kind":"field","name":"{name}","owner":"p.A","sym":"p.A#{name}","name_range":[1,{column},1,{0}],"range":[1,4,1,{end}],"access":"public","static":false,"top":false}}"#,
            column + 1
        )
    };
    let text = [field("a", 8, 9), field("b", 11, 13), SUMMARY.to_string()].join("\n");
    let facts = Facts::parse(std::path::Path::new("/p"), &text).unwrap();
    assert_eq!(facts.declared_names("A.java"), ["a", "b"]);
}

#[test]
fn the_rule_takes_the_first_the_last_and_evenly_spaced_sites() {
    assert_eq!(spread(10, 4), vec![0, 3, 6, 9]);
    assert_eq!(spread(10, 2), vec![0, 9]);
    assert_eq!(spread(10, 1), vec![0]);
    assert_eq!(spread(3, 5), vec![0, 1, 2]);
    assert_eq!(spread(0, 5), Vec::<usize>::new());
    assert_eq!(spread(5, 0), Vec::<usize>::new());
    let many = spread(1000, 7);
    assert_eq!(many.first(), Some(&0));
    assert_eq!(many.last(), Some(&999));
    assert!(many.windows(2).all(|w| w[0] < w[1]));
}
