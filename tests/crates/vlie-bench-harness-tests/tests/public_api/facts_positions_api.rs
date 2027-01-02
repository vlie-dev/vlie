// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_bench_harness::facts::Facts;
use vlie_bench_harness::facts::positions::{Category, Expected, rule_description};
use vlie_bench_harness::facts::schema::{Pos, Span};

const SUMMARY: &str = r#"{"k":"summary","project":"p","jdk":"25","files":1,"compilations":1,"errors":0,"unresolved":0,"max_unresolved":0}"#;

/// Servers differ on whether they list `Object` among a class's
/// supertypes, so the expectation names the others and a class with no
/// other supertype is no site.
#[test]
fn a_type_hierarchy_site_expects_every_supertype_but_object() {
    let sup = |name: &str, supers: &str| {
        format!(
            r#"{{"k":"super","file":"A.java","sym":"p.{name}","name":"{name}","kind":"class","name_range":[1,6,1,7],"supers":{supers},"body_end":[2,0],"overridable":[]}}"#
        )
    };
    let text = [
        sup("A", r#"["java.lang.Object","p.Base","java.io.Serializable"]"#),
        sup("B", r#"["java.lang.Object"]"#),
        r#"{"k":"summary","project":"p","jdk":"25","files":1,"compilations":1,"errors":0,"unresolved":0,"max_unresolved":0}"#.to_string(),
    ]
    .join("\n");
    let facts = Facts::parse(std::path::Path::new("/p"), &text).unwrap();
    let sites = facts.positions(Category::TypeHierarchy, 10);
    assert_eq!(sites.len(), 1);
    assert_eq!(
        sites[0].expected,
        Expected::Supertypes(vec![
            "p.Base".to_string(),
            "java.io.Serializable".to_string()
        ])
    );
}

/// REQ-4008: completion leaves a member type's import out by
/// specification, so no import site names a member type.
#[test]
fn an_import_site_names_no_member_type() {
    let text = [
        r#"{"k":"import","file":"A.java","name":"a.List","static":false,"range":[1,9,1,13],"sym":"a.List"}"#,
        r#"{"k":"import","file":"A.java","name":"a.Map.Entry","static":false,"range":[2,13,2,18],"sym":"a.Map$Entry"}"#,
        r#"{"k":"ref","file":"A.java","range":[5,4,5,8],"name":"List","sym":"a.List","target_kind":"interface","origin":"classpath","class":"a.List","qualified":false,"ctx":"other"}"#,
        r#"{"k":"ref","file":"A.java","range":[6,4,6,9],"name":"Entry","sym":"a.Map$Entry","target_kind":"interface","origin":"classpath","class":"a.Map","qualified":false,"ctx":"other"}"#,
        SUMMARY,
    ]
    .join("\n");
    let facts = Facts::parse(std::path::Path::new("/p"), &text).unwrap();
    let sites = facts.positions(Category::ImportedType, 10);
    let positions: Vec<Pos> = sites.iter().map(|s| s.position).collect();
    assert_eq!(positions, [Pos(1, 9)]);
}

/// REQ-4008: an override site expects a method `Object` doesn't
/// declare where the class can override one, since every class can
/// override `clone`.
#[test]
fn an_override_site_prefers_a_method_object_does_not_declare() {
    let sup = |name: &str, overridable: &str| {
        format!(
            r#"{{"k":"super","file":"A.java","sym":"p.{name}","name":"{name}","kind":"class","name_range":[1,6,1,7],"supers":["p.Base"],"body_end":[{0},0],"overridable":{overridable}}}"#,
            if name == "A" { 2 } else { 4 }
        )
    };
    let text = [
        sup(
            "A",
            r#"["clone","equals","finalize","hashCode","run","toString"]"#,
        ),
        sup("B", r#"["clone","equals","hashCode","toString"]"#),
        SUMMARY.to_string(),
    ]
    .join("\n");
    let facts = Facts::parse(std::path::Path::new("/p"), &text).unwrap();
    let labels: Vec<Expected> = facts
        .positions(Category::OverrideSite, 10)
        .into_iter()
        .map(|s| s.expected)
        .collect();
    assert_eq!(
        labels,
        [
            Expected::Label("run".into()),
            Expected::Label("clone".into())
        ]
    );
}

/// REQ-4010: linked editing is asked at a label and at each `break` and
/// `continue` naming it, each expecting all of them.
#[test]
fn a_label_is_asked_at_its_declaration_and_every_use() {
    let text = [
        r#"{"k":"label","file":"A.java","name":"outer","name_range":[3,8,3,13],"uses":[[5,22,5,27],[6,25,6,30]]}"#,
        r#"{"k":"summary","project":"p","jdk":"25","files":1,"compilations":1,"errors":0,"unresolved":0,"max_unresolved":0}"#,
    ]
    .join("\n");
    let facts = Facts::parse(std::path::Path::new("/p"), &text).unwrap();
    let sites = facts.positions(Category::StatementLabel, 10);
    let positions: Vec<Pos> = sites.iter().map(|s| s.position).collect();
    assert_eq!(positions, [Pos(3, 8), Pos(5, 22), Pos(6, 25)]);
    let all: Vec<Span> = vec![Span(3, 8, 3, 13), Span(5, 22, 5, 27), Span(6, 25, 6, 30)];
    for site in &sites {
        let Expected::Target(target) = &site.expected else {
            panic!("{site:?}")
        };
        assert_eq!(target.name, "outer");
        let ranges: Vec<Span> = target.occurrences.iter().map(|o| o.range).collect();
        assert_eq!(ranges, all);
    }
}

#[test]
fn the_rule_is_stated_for_the_record() {
    assert!(rule_description().contains("floor(i * (n - 1) / (c - 1))"));
}

const SOURCE_FILE: &str =
    r#"{"k":"file","file":"A.java","module":":","compilation":"main","lines":21,"chars":200}"#;

#[test]
fn a_constructor_call_s_signature_is_named_by_its_class() {
    let call = serde_json::json!({
        "k": "call", "file": "A.java", "range": [1, 0, 1, 4], "caller": "p.A#m()",
        "callee": "p.Outer$Std#<init>(p.Name)", "callee_kind": "constructor",
        "name": "this", "ctx": "call", "paren": [1, 4], "args": [], "overloads": 2
    });
    let text = format!("{call}\n{SUMMARY}");
    let facts = Facts::parse(std::path::Path::new("/p"), &text).unwrap();
    let sites = facts.positions(Category::OverloadedCall, 1);
    assert_eq!(sites.len(), 1);
    assert_eq!(
        sites[0].expected,
        Expected::Signature {
            name: "Std".into(),
            active_parameter: 0,
        }
    );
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
        SOURCE_FILE.to_string(),
        decl("class", "A", [0, 0, 20, 1]),
        decl("field", "count", [1, 4, 1, 14]),
        decl("method", "run", [2, 4, 10, 5]),
        decl("method", "call", [4, 12, 6, 13]),
        r#"{"k":"summary","project":"p","jdk":"25","files":1,"compilations":1,"errors":0,"unresolved":0,"max_unresolved":0}"#.to_string(),
    ]
    .join("\n");
    let facts = Facts::parse(std::path::Path::new("/p"), &text).unwrap();
    let sites = facts.positions(Category::SourceFile, 1);
    assert_eq!(sites.len(), 1);
    assert_eq!(
        sites[0].expected,
        Expected::Symbols(["A", "count", "run"].map(str::to_string).to_vec())
    );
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
    let text = [
        SOURCE_FILE.to_string(),
        field("a", 8, 9),
        field("b", 11, 13),
        SUMMARY.to_string(),
    ]
    .join("\n");
    let facts = Facts::parse(std::path::Path::new("/p"), &text).unwrap();
    let sites = facts.positions(Category::SourceFile, 1);
    assert_eq!(sites.len(), 1);
    assert_eq!(
        sites[0].expected,
        Expected::Symbols(["a", "b"].map(str::to_string).to_vec())
    );
}

#[test]
fn the_rule_takes_the_first_the_last_and_evenly_spaced_sites() {
    let spread = |n: usize, count| -> Vec<usize> {
        let mut lines: Vec<String> = (0..n)
            .rev()
            .map(|line| {
            format!(r#"{{"k":"label","file":"A.java","name":"outer{line}","name_range":[{line},0,{line},5],"uses":[]}}"#)
            })
            .collect();
        lines.push(SUMMARY.to_string());
        let facts = Facts::parse(std::path::Path::new("/p"), &lines.join("\n")).unwrap();
        facts
            .positions(Category::StatementLabel, count)
            .iter()
            .map(|site| site.position.line() as usize)
            .collect()
    };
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
