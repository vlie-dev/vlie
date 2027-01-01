// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_bench_harness::facts::Facts;
use vlie_bench_harness::facts::positions::{Category, Expected, rule_description};
use vlie_bench_harness::facts::schema::{Pos, Span};

const SUMMARY: &str = r#"{"k":"summary","project":"p","jdk":"25","files":1,"errors":0,"unresolved":0,"max_unresolved":0}"#;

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
        r#"{"k":"summary","project":"p","jdk":"25","files":1,"errors":0,"unresolved":0,"max_unresolved":0}"#.to_string(),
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
        r#"{"k":"summary","project":"p","jdk":"25","files":1,"errors":0,"unresolved":0,"max_unresolved":0}"#,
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
