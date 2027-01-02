// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The sites the position rule takes, category by category.

use serde_json::{Value, json};
use vlie_bench_harness::facts::positions::{Category, Expected};
use vlie_bench_harness::facts::schema::{Pos, Span};

use super::support::{
    call, decl, facts, file, location, outside_ref, path, positions, source_ref, target, with,
};

/// The sites of `category` in `lines`: each position with what it expects.
fn found(lines: &[Value], category: Category) -> Vec<(Pos, Expected)> {
    facts(lines)
        .positions(category, 100)
        .into_iter()
        .map(|s| (s.position, s.expected))
        .collect()
}

fn at(lines: &[Value], category: Category) -> Vec<Pos> {
    found(lines, category).into_iter().map(|(p, _)| p).collect()
}

fn label(name: &str) -> Expected {
    Expected::Label(name.into())
}

fn signature(name: &str, active_parameter: u32) -> Expected {
    Expected::Signature {
        name: name.into(),
        active_parameter,
    }
}

#[test]
fn a_select_is_drawn_by_its_kind_and_receiver() {
    let select = |line: u32, kind: &str, receiver: &str, receiver_kind: &str, name: &str| {
        json!({"k": "select", "file": "A.java", "pos": [line, 2], "kind": kind,
            "receiver": receiver, "receiver_kind": receiver_kind, "name": name,
            "name_range": [line, 2, line, 5], "members": []})
    };
    let lines = [
        select(1, "member", "a.B", "local", "m"),
        select(2, "member", "a.B", "param", "m"),
        select(3, "member", "a.B", "field", "m"),
        select(4, "member", "a.B", "lambda_param", "m"),
        select(5, "member", "a.B<a.C>", "call", "m"),
        select(6, "member", "a.B", "call", "m"),
        select(7, "member", "a.B<a.C>", "new", "m"),
        select(8, "static", "a.B", "type", "m"),
        select(9, "method_ref", "a.B", "type", "m"),
        select(10, "method_ref", "a.B", "type", "new"),
        select(11, "member", "a.B", "other", "m"),
    ];
    for (category, drawn) in [
        (Category::MemberSelect, &[1, 2, 3][..]),
        (Category::LambdaParameterSelect, &[4]),
        (Category::GenericChain, &[5]),
        (Category::StaticSelect, &[8]),
        (Category::MethodReference, &[9]),
    ] {
        let expected: Vec<(Pos, Expected)> =
            drawn.iter().map(|&l| (Pos(l, 2), label("m"))).collect();
        assert_eq!(found(&lines, category), expected, "{category:?}");
    }
}

fn scope(line: u32, locals: &[&str], fields: &[&str]) -> Value {
    json!({"k": "scope", "file": "A.java", "pos": [line, 8], "locals": locals,
        "fields": fields})
}

#[test]
fn a_statement_start_expects_a_local_before_a_field_or_the_keywords() {
    let lines = [
        scope(1, &["a", "b"], &["f"]),
        scope(2, &[], &["f"]),
        scope(3, &[], &[]),
    ];
    assert_eq!(
        found(&lines, Category::UnqualifiedName),
        [(Pos(1, 8), label("a")), (Pos(2, 8), label("f"))]
    );
    let keywords = Expected::Labels(vec!["if".into(), "return".into()]);
    assert_eq!(
        found(&lines, Category::StatementStart),
        [1, 2, 3].map(|l| (Pos(l, 8), keywords.clone()))
    );
}

#[test]
fn the_largest_scopes_come_first_with_ties_in_path_order() {
    let other = with(scope(1, &["z"], &["f", "g"]), json!({"file": "B.java"}));
    let facts = facts(&[
        scope(9, &["a"], &[]),
        other.clone(),
        scope(5, &["x", "y", "z"], &[]),
        scope(3, &[], &["f", "g", "h"]),
        scope(7, &[], &[]),
        other,
    ]);
    let sites = facts.largest_scopes(3);
    let order: Vec<_> = sites
        .iter()
        .map(|s| (s.file.clone(), s.position, s.expected.clone()))
        .collect();
    assert_eq!(
        order,
        [
            (path("A.java"), Pos(3, 8), label("f")),
            (path("A.java"), Pos(5, 8), label("x")),
            (path("B.java"), Pos(1, 8), label("z")),
        ]
    );
    assert_eq!(
        facts.largest_scopes(9).len(),
        4,
        "the empty scope is no site"
    );
    assert!(facts.largest_scopes(0).is_empty());
}

#[test]
fn a_call_is_a_site_by_its_context_overloads_and_arguments() {
    let new = with(
        call("p.T#<init>()", 1),
        json!({"ctx": "new", "name": "T",
        "callee_kind": "constructor", "overloads": 2, "args": [[1, 12], [1, 15]]}),
    );
    let overloaded = with(call("p.A#run()", 2), json!({"overloads": 2}));
    let mut no_paren = with(call("p.A#run()", 3), json!({"overloads": 2}));
    no_paren.as_object_mut().unwrap().remove("paren");
    let one_argument = with(call("p.A#run()", 4), json!({"args": [[4, 12]]}));
    let two_arguments = with(call("p.A#run()", 5), json!({"args": [[5, 12], [5, 15]]}));
    let lines = [new, overloaded, no_paren, one_argument, two_arguments];
    assert_eq!(
        found(&lines, Category::ConstructorCall),
        [(Pos(1, 8), label("T"))]
    );
    assert_eq!(
        found(&lines, Category::OverloadedCall),
        [(Pos(2, 12), signature("run", 0))]
    );
    assert_eq!(
        found(&lines, Category::SecondArgument),
        [(Pos(5, 15), signature("run", 1))]
    );
}

#[test]
fn a_constructor_signature_is_named_by_the_class_it_constructs() {
    for (callee, name) in [
        ("p.T#<init>()", "T"),
        ("p.Outer$Inner#<init>(int)", "Inner"),
        ("p.Outer$1Local#<init>()", "Local"),
        ("T#<init>()", "T"),
    ] {
        let call = with(
            call(callee, 1),
            json!({"callee_kind": "constructor",
            "name": "super", "overloads": 2}),
        );
        assert_eq!(
            found(&[call], Category::OverloadedCall),
            [(Pos(1, 12), signature(name, 0))],
            "{callee}"
        );
    }
}

#[test]
fn annotations_and_tags_are_sites_at_their_names() {
    let tag = json!({"k": "tag", "file": "A.java", "at": [3, 3], "name": "see"});
    let lines = [
        with(
            outside_ref("annotation", "a.N", "jdk", 1),
            json!({"ctx": "annotation"}),
        ),
        outside_ref("annotation", "a.N", "jdk", 2),
        tag,
    ];
    assert_eq!(
        found(&lines, Category::AnnotationName),
        [(Pos(1, 8), label("n"))]
    );
    assert_eq!(
        found(&lines, Category::JavadocTag),
        [(Pos(3, 4), label("see"))]
    );
}

#[test]
fn a_literal_or_a_comment_word_expects_nothing() {
    let lit = |range: [u32; 4]| json!({"k": "lit", "file": "A.java", "range": range});
    let comment = |line: u32, kind: &str, inside: bool| {
        let mut comment = json!({"k": "comment", "file": "A.java", "range": [line, 0, line, 9],
            "kind": kind, "urls": []});
        if inside {
            comment["inside"] = json!([line, 7]);
        }
        comment
    };
    let lines = [
        lit([1, 4, 1, 6]),
        lit([2, 4, 2, 5]),
        lit([3, 4, 5, 9]),
        comment(6, "line", true),
        comment(7, "line", false),
        comment(8, "block", true),
        comment(9, "javadoc", true),
    ];
    for (category, drawn) in [
        (Category::StringLiteral, Pos(1, 5)),
        (Category::LineComment, Pos(6, 7)),
        (Category::BlockComment, Pos(8, 7)),
    ] {
        assert_eq!(
            found(&lines, category),
            [(drawn, Expected::Empty)],
            "{category:?}"
        );
    }
}

fn class(name: &str, kind: &str, line: u32, supers: &[&str]) -> Value {
    json!({"k": "super", "file": "A.java", "sym": name, "name": name, "kind": kind,
        "name_range": [line, 6, line, 7], "supers": supers, "body_end": [line, 20],
        "overridable": []})
}

#[test]
fn an_override_site_needs_a_class_with_a_method_to_override() {
    let overriding = |name: &str, kind: &str, line: u32| {
        with(
            class(name, kind, line, &[]),
            json!({"overridable": ["run"]}),
        )
    };
    let lines = [
        overriding("I", "interface", 1),
        overriding("N", "annotation", 2),
        overriding("E", "enum", 3),
        class("C", "class", 4, &[]),
    ];
    assert_eq!(
        found(&lines, Category::OverrideSite),
        [(Pos(3, 20), label("run"))]
    );
}

#[test]
fn implementors_are_the_classes_below_an_interface_through_any_supertype() {
    let lines = [
        class("p.Top", "interface", 1, &[]),
        class("p.Mid", "interface", 2, &["p.Top"]),
        class("p.Lonely", "interface", 3, &[]),
        class("p.Base", "class", 4, &["p.Mid", "lib.Gone"]),
        class("p.Leaf", "class", 5, &["p.Base", "p.Top"]),
        class("p.E", "enum", 6, &["p.Top"]),
        class("p.N", "annotation", 7, &["p.Top"]),
    ];
    let classes = |on: &[u32]| {
        Expected::Implementors(
            on.iter()
                .map(|&l| location("A.java", Span(l, 6, l, 7)))
                .collect(),
        )
    };
    assert_eq!(
        found(&lines, Category::InterfaceWithImplementors),
        [
            (Pos(1, 6), classes(&[4, 5, 6])),
            (Pos(2, 6), classes(&[4, 5]))
        ]
    );
}

/// A cycle of supertypes, which broken sources give, ends.
#[test]
fn implementors_end_on_a_cycle_of_supertypes() {
    let lines = [
        class("p.I", "interface", 1, &["p.J"]),
        class("p.J", "interface", 2, &["p.I"]),
        class("p.C", "class", 3, &["p.I"]),
    ];
    assert_eq!(
        at(&lines, Category::InterfaceWithImplementors),
        [Pos(1, 6), Pos(2, 6)]
    );
}

#[test]
fn callers_are_the_method_calls_naming_the_declaration_in_its_file() {
    let lines = [
        decl("method", "run", "p.A#run()", 1),
        decl("method", "idle", "p.A#idle()", 2),
        decl("constructor", "A", "p.A#<init>()", 3),
        call("p.A#run()", 9),
        call("p.A#run()", 7),
        with(call("p.A#idle()", 8), json!({"callee_file": "B.java"})),
        with(
            call("p.A#<init>()", 10),
            json!({"callee_kind": "constructor"}),
        ),
    ];
    let calls = [7, 9].map(|l| location("A.java", Span(l, 8, l, 11)));
    assert_eq!(
        found(&lines, Category::MethodWithCallers),
        [(Pos(1, 4), Expected::Callers(calls.to_vec()))]
    );
}

#[test]
fn a_hierarchy_site_is_at_the_types_name() {
    let lines = [
        class("p.C", "class", 2, &["p.B"]),
        class("p.B", "class", 3, &[]),
    ];
    assert_eq!(
        found(&lines, Category::TypeHierarchy),
        [(Pos(2, 6), Expected::Supertypes(vec!["p.B".into()]))]
    );
}

#[test]
fn a_reference_is_drawn_by_what_it_names_and_where_that_is_declared() {
    let declared = |kind: &str, sym: &str, access: &str| {
        with(decl(kind, "n", sym, 0), json!({"access": access}))
    };
    let lines = [
        declared("method", "m", "public"),
        declared("method", "pm", "private"),
        declared("field", "f", "private"),
        declared("field", "g", "public"),
        declared("enum_constant", "k", "public"),
        declared("local", "l", "package"),
        declared("class", "T", "public"),
        source_ref("method", "m", 1),
        source_ref("method", "pm", 2),
        source_ref("field", "f", 3),
        source_ref("field", "g", 4),
        source_ref("enum_constant", "k", 5),
        with(source_ref("local", "l", 6), json!({"type": "a.B<a.C>"})),
        source_ref("class", "T", 7),
        with(source_ref("class", "T", 8), json!({"ctx": "new"})),
        outside_ref("class", "J", "jdk", 9),
        outside_ref("interface", "L", "classpath", 10),
        outside_ref("method", "J#x()", "jdk", 11),
        // A member javac generates has no declaration, so it is no site.
        source_ref("method", "generated", 12),
    ];
    for (category, drawn) in [
        (Category::CallSite, &[1, 2][..]),
        (Category::PublicMember, &[1]),
        (Category::PrivateMember, &[2, 3]),
        (Category::FieldIdentifier, &[3, 4, 5]),
        (Category::LocalIdentifier, &[6]),
        (Category::GenericLocal, &[6]),
        (Category::TypeName, &[7]),
        (Category::JdkType, &[9]),
        (Category::LibraryType, &[10]),
    ] {
        let expected: Vec<Pos> = drawn.iter().map(|&l| Pos(l, 8)).collect();
        assert_eq!(at(&lines, category), expected, "{category:?}");
    }
}

#[test]
fn a_target_has_its_declaration_and_every_reference_in_order() {
    let lines = [
        with(decl("field", "n", "f", 5), json!({"type": "int"})),
        with(
            source_ref("field", "f", 9),
            json!({"class": "p.A", "type": "int"}),
        ),
        source_ref("field", "f", 2),
        with(
            source_ref("field", "f", 7),
            json!({"target_file": "B.java"}),
        ),
    ];
    let found = facts(&lines).positions(Category::DeclarationName, 1);
    let declared = target(&found[0]);
    assert_eq!(
        declared.location,
        Some(location("A.java", Span(5, 4, 5, 5)))
    );
    assert_eq!(declared.type_text.as_deref(), Some("int"));
    assert_eq!(declared.class_name, None);
    let lines_of: Vec<u32> = declared.occurrences.iter().map(|o| o.range.0).collect();
    assert_eq!(lines_of, [2, 5, 9]);
}

#[test]
fn a_target_outside_the_project_has_no_declaration() {
    let sites = facts(&[with(
        outside_ref("class", "a.T", "jdk", 1),
        json!({"class": "a.T"}),
    )])
    .positions(Category::JdkType, 1);
    let outside = target(&sites[0]);
    assert_eq!(outside.location, None);
    assert!(outside.occurrences.is_empty());
    assert_eq!(outside.class_name.as_deref(), Some("a.T"));
}

#[test]
fn an_interface_typed_variable_expects_the_interface() {
    let typed = |kind: &str, line: u32, type_sym: &str| {
        with(
            source_ref(kind, "v", line),
            json!({"type": "p.I", "type_sym": type_sym}),
        )
    };
    let lines = [
        decl("interface", "I", "p.I", 0),
        decl("class", "C", "p.C", 1),
        typed("local", 2, "p.I"),
        typed("param", 3, "p.I"),
        typed("lambda_param", 4, "p.I"),
        typed("field", 5, "p.I"),
        typed("method", 6, "p.I"),
        typed("local", 7, "p.C"),
        source_ref("local", "v", 8),
    ];
    let sites = facts(&lines).positions(Category::InterfaceTypedVariable, 10);
    assert_eq!(
        positions(&sites),
        [Pos(2, 8), Pos(3, 8), Pos(4, 8), Pos(5, 8)]
    );
    let interface = target(&sites[0]);
    assert_eq!(interface.name, "I");
    assert_eq!(interface.class_name.as_deref(), Some("p.I"));
    assert_eq!(
        interface.location,
        Some(location("A.java", Span(0, 4, 0, 5)))
    );
}

#[test]
fn declarations_are_sites_by_kind_and_top_level() {
    let kinds = [
        "class",
        "interface",
        "enum",
        "record",
        "annotation",
        "method",
        "field",
        "constructor",
        "local",
        "param",
        "enum_constant",
        "type_param",
    ];
    let mut lines: Vec<Value> = (0..)
        .zip(kinds)
        .map(|(line, kind)| decl(kind, "n", kind, line))
        .collect();
    assert_eq!(
        at(&lines, Category::DeclarationName),
        (0..7).map(|l| Pos(l, 4)).collect::<Vec<_>>()
    );
    lines[1]["top"] = json!(true);
    assert_eq!(at(&lines, Category::TopLevelType), [Pos(1, 4)]);
}

#[test]
fn an_import_site_expects_the_simple_uses_of_a_top_level_type() {
    let import = |line: u32, name: &str, sym: &str, is_static: bool| {
        json!({"k": "import", "file": "A.java", "name": name, "static": is_static,
            "range": [line, 9, line, 10], "sym": sym})
    };
    let lines = [
        import(0, "a.Used", "a.Used", false),
        import(1, "a.Unused", "a.Unused", false),
        import(2, "a.Qualified", "a.Qualified", false),
        import(3, "a.S.m", "a.S", true),
        outside_ref("class", "a.Used", "jdk", 5),
        with(
            outside_ref("class", "a.Qualified", "jdk", 6),
            json!({"qualified": true}),
        ),
        outside_ref("class", "a.S", "jdk", 7),
    ];
    let sites = facts(&lines).positions(Category::ImportedType, 10);
    assert_eq!(positions(&sites), [Pos(0, 9)]);
    let used = target(&sites[0]);
    assert_eq!(used.name, "Used");
    assert_eq!(used.occurrences, [location("A.java", Span(5, 8, 5, 9))]);
}

#[test]
fn a_second_site_at_one_position_is_dropped_and_files_sort_first() {
    let lit =
        |name: &str, line: u32| json!({"k": "lit", "file": name, "range": [line, 0, line, 2]});
    let facts = facts(&[
        lit("B.java", 1),
        lit("A.java", 9),
        lit("A.java", 9),
        lit("A.java", 2),
    ]);
    let sites = facts.positions(Category::StringLiteral, 10);
    let order: Vec<_> = sites
        .iter()
        .map(|s| (s.file.clone(), s.position.line()))
        .collect();
    assert_eq!(
        order,
        [
            (path("A.java"), 2),
            (path("A.java"), 9),
            (path("B.java"), 1)
        ]
    );
}

#[test]
fn every_category_is_listed_once_and_empty_facts_give_no_site() {
    let empty = facts(&[]);
    let mut names: Vec<String> = Category::ALL.iter().map(|c| format!("{c:?}")).collect();
    for category in Category::ALL {
        assert!(empty.positions(category, 10).is_empty(), "{category:?}");
    }
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 35);
    assert!(empty.largest_scopes(3).is_empty());
    assert!(empty.largest_file(100).is_none());
    assert!(empty.smallest_class_file().is_none());
    assert!(empty.soak_member_sites(3).is_empty());
}

#[test]
fn a_soak_site_is_below_the_brace_of_an_executable_block() {
    let select = |line: u32, column: u32| {
        json!({"k": "select", "file": "A.java", "pos": [line, column], "kind": "member",
            "receiver": "a.B", "receiver_kind": "local", "name": "m",
            "name_range": [line, column, line, column], "members": []})
    };
    let block = |kind: &str, range: [u32; 4]| {
        json!({"k": "block", "file": "A.java", "kind": kind, "range": range,
            "head": [range[0], 0]})
    };
    let facts = facts(&[
        block("type", [0, 0, 100, 1]),
        block("method", [10, 20, 14, 5]),
        block("block", [30, 20, 34, 5]),
        select(5, 0),
        select(10, 30),
        select(11, 0),
        select(14, 4),
        select(14, 5),
        select(31, 0),
    ]);
    assert_eq!(
        positions(&facts.soak_member_sites(10)),
        [Pos(11, 0), Pos(14, 4), Pos(31, 0)]
    );
    assert_eq!(positions(&facts.soak_member_sites(1)), [Pos(11, 0)]);
}

#[test]
fn a_private_symbol_position_uses_what_only_the_file_can_name() {
    let declared = |kind: &str, sym: &str, access: &str| {
        with(decl(kind, "n", sym, 0), json!({"access": access}))
    };
    let facts = facts(&[
        declared("method", "pm", "private"),
        declared("field", "f", "private"),
        declared("field", "g", "package"),
        declared("class", "T", "private"),
        declared("local", "l", "package"),
        declared("param", "p", "package"),
        declared("lambda_param", "e", "package"),
        source_ref("method", "pm", 1),
        source_ref("field", "f", 2),
        source_ref("field", "g", 3),
        source_ref("class", "T", 4),
        source_ref("local", "l", 5),
        source_ref("param", "p", 6),
        source_ref("lambda_param", "e", 7),
        outside_ref("method", "J#x()", "jdk", 8),
        source_ref("local", "gone", 9),
        with(source_ref("local", "l", 10), json!({"file": "B.java"})),
    ]);
    let lines: Vec<u32> = facts
        .private_symbol_positions(&path("A.java"), 20)
        .iter()
        .map(|p| p.line())
        .collect();
    assert_eq!(lines, [1, 2, 5, 6, 7]);
    assert_eq!(
        facts.private_symbol_positions(&path("A.java"), 2),
        [Pos(1, 8), Pos(7, 8)]
    );
}

#[test]
fn the_largest_and_smallest_files_break_ties_by_path() {
    let top = |name: &str| {
        with(
            decl("class", name, name, 0),
            json!({"file": name, "top": true}),
        )
    };
    let facts = facts(&[
        file("B.java", 10, 500),
        file("A.java", 10, 500),
        file("Huge.java", 11, 900),
        file("D.java", 2, 20),
        file("C.java", 2, 20),
        file("package-info.java", 1, 1),
        top("B.java"),
        top("C.java"),
        top("D.java"),
    ]);
    let largest = facts.largest_file(10).unwrap();
    assert_eq!(
        (largest.file, largest.position),
        (path("A.java"), Pos(0, 0))
    );
    assert_eq!(facts.largest_file(11).unwrap().file, path("Huge.java"));
    assert!(facts.largest_file(0).is_none());
    let smallest = facts.smallest_class_file().unwrap();
    assert_eq!(smallest.file, path("C.java"));
    assert_eq!(smallest.expected, Expected::Symbols(vec!["C.java".into()]));
}

/// No outline lists the inside of a body, an initializer block included.
#[test]
fn a_files_symbols_are_its_members_outside_every_body() {
    let spanning = |kind: &str, name: &str, from: u32, to: u32| {
        with(
            decl(kind, name, name, from),
            json!({"range": [from, 0, to, 1]}),
        )
    };
    let block = |kind: &str, from: u32, to: u32| {
        json!({"k": "block", "file": "A.java", "kind": kind, "range": [from, 0, to, 1],
            "head": [from, 0]})
    };
    let lines = [
        file("A.java", 60, 600),
        spanning("class", "A", 0, 60),
        block("type", 0, 60),
        block("block", 2, 8),
        spanning("class", "InInitializer", 3, 6),
        spanning("method", "hidden", 4, 5),
        spanning("constructor", "ctor", 10, 20),
        spanning("class", "InConstructor", 12, 13),
        spanning("field", "field", 22, 30),
        spanning("method", "inLambda", 24, 25),
        spanning("class", "Member", 32, 50),
        block("type", 32, 50),
        spanning("method", "member", 33, 34),
        spanning("type_param", "E", 35, 35),
        spanning("local", "l", 36, 36),
        spanning("enum_constant", "K", 51, 51),
        with(
            spanning("class", "Elsewhere", 3, 6),
            json!({"file": "B.java"}),
        ),
    ];
    let sites = facts(&lines).positions(Category::SourceFile, 1);
    let names = ["A", "K", "Member", "ctor", "field", "member"];
    assert_eq!(
        sites[0].expected,
        Expected::Symbols(names.map(str::to_string).to_vec())
    );
}

#[test]
fn startup_uses_the_smallest_class_a_test_file_and_the_deepest_file() {
    let smallest_decl = with(
        decl("class", "Small", "Small", 0),
        json!({"file": "src/Small.java", "top": true}),
    );
    let facts = facts(&[
        file("src/Small.java", 2, 20),
        file("src/test/A.java", 5, 50),
        file("src/tester/NotATest.java", 8, 80),
        file("src/main/java/example/deep/Deep.java", 20, 200),
        smallest_decl,
    ]);
    let kinds: Vec<_> = facts
        .additional_first_files()
        .into_iter()
        .map(|(kind, site)| (kind, site.file))
        .collect();
    assert_eq!(
        kinds,
        [
            ("smallest class", path("src/Small.java")),
            ("test file", path("src/test/A.java")),
            ("deepest file", path("src/main/java/example/deep/Deep.java")),
        ]
    );
    let empty = super::support::facts(&[]);
    assert!(empty.additional_first_files().is_empty());
}
