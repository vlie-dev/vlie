// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a script reads about a workspace.

use serde_json::json;
use vlie_core::Language;
use vlie_salsa::ClasspathInput;
use vlie_script::{Limits, Script, ScriptError};
use vlie_test_mocks::TestDb;

use crate::support::{ROOT, eval, json, run_with, text, workspace};

const SHAPE: &str = "package p;

public class Shape {
    @Deprecated
    int area(int side) { return side; }
    Shape() {}
}
";
const SQUARE: &str = "package p;

class Square extends Shape {
    int area(int side) { return super.area(side) + 1; }
    int twice() { var n = area(1); return n; }
}
";
const TOP: &str = "package q

@Deprecated(\"no\") fun old(n: Int) = n
val size = old(1)
fun use() = old(2)
";

fn shapes() -> TestDb {
    workspace(&[
        ("src/q/top.kt", TOP),
        ("src/p/Square.java", SQUARE),
        ("src/p/Shape.java", SHAPE),
    ])
}

/// `targets` of the declarations an expression lists.
fn targets(db: &TestDb, list: &str) -> serde_json::Value {
    json(db, &format!("[d.target for d in {list}]"))
}

#[test]
fn files_are_listed_in_path_order_under_a_glob() {
    let db = shapes();
    let paths = |glob: &str| {
        json(
            &db,
            &format!("[f.path for f in workspace.files('{glob}').items]"),
        )
    };
    assert_eq!(
        paths("**"),
        json!(["src/p/Shape.java", "src/p/Square.java", "src/q/top.kt"])
    );
    assert_eq!(
        paths("src/p/*"),
        json!(["src/p/Shape.java", "src/p/Square.java"])
    );
    // `*` stays in its directory.
    assert_eq!(paths("src/*"), json!([]));
    assert_eq!(json(&db, "workspace.file('src/none.kt')"), json!(null));
}

#[test]
fn a_file_lists_every_declaration_in_source_order() {
    let db = shapes();
    assert_eq!(
        targets(&db, "workspace.file('src/p/Shape.java').declarations()"),
        json!(["p.Shape", "p.Shape#area", "p.Shape#<init>"])
    );
    assert_eq!(
        targets(&db, "workspace.file('src/q/top.kt').declarations()"),
        json!(["q.old", "q.size", "q.use"])
    );
}

#[test]
fn a_target_from_one_run_selects_the_same_declaration_in_the_next() {
    let db = shapes();
    let declarations = "f in workspace.files().items for d in f.declarations()";
    let first = json(&db, &format!("[(d.target, d.location) for {declarations}]"));
    for pair in first.as_array().unwrap() {
        let target = pair[0].as_str().unwrap();
        let found = json(
            &db,
            &format!("[(d.target, d.location) for d in workspace.find('{target}').items]"),
        );
        assert_eq!(found, json!([pair]), "{target}");
    }
}

#[test]
fn relations_name_the_other_declarations_and_the_places() {
    let db = shapes();
    let area = "workspace.find('p.Shape#area').items[0]";
    assert_eq!(
        json(
            &db,
            &format!(
                "[(c.declaration.target, [(s.line, s.column) for s in c.sites]) for c in {area}.callers().items]"
            )
        ),
        json!([["p.Square#area", [[4, 39]]], ["p.Square#twice", [[5, 27]]]])
    );
    assert_eq!(
        targets(&db, &format!("{area}.impls().items")),
        json!(["p.Square#area"])
    );
    assert_eq!(
        json(
            &db,
            &format!("[(r.location.line, r.kind) for r in {area}.refs().items]")
        ),
        json!([[4, "read"], [5, "read"]])
    );
    assert_eq!(
        json(
            &db,
            "[(c.declaration.target, len(c.sites)) for c in workspace.find('p.Square#twice').items[0].callees().items]"
        ),
        json!([["p.Square#area", 1]])
    );
    assert_eq!(
        targets(&db, "workspace.find('p.Shape').items[0].subtypes().items"),
        json!(["p.Square"])
    );
    assert_eq!(
        targets(
            &db,
            "workspace.find('p.Square').items[0].supertypes().items"
        ),
        json!(["p.Shape"])
    );
    assert!(matches!(
        eval(&db, &format!("{area}.subtypes()")),
        Err(ScriptError::Raised(text)) if text.contains("`subtypes` needs a type")
    ));
}

#[test]
fn a_declaration_has_the_data_model_a_plugin_reads() {
    let db = shapes();
    assert_eq!(
        json(
            &db,
            "d = workspace.find('p.Shape').items[0]
{'kind': d.kind, 'language': d.language, 'methods': [m.name for m in d.methods],
 'annotations': [a.name for a in d.methods[0].annotations],
 'returns': d.methods[0].returns.name, 'owner': d.methods[0].owner == d,
 'constructors': len(d.constructors)}"
        ),
        json!({
            "kind": "class", "language": "java", "methods": ["area"],
            "annotations": ["Deprecated"], "returns": "int", "owner": true, "constructors": 1
        })
    );
    assert_eq!(
        json(
            &db,
            "[(d.kind, d.language, d.type.name) for d in workspace.file('src/q/top.kt').declarations()]"
        ),
        json!([
            ["function", "kotlin", "kotlin.Int"],
            ["property", "kotlin", "kotlin.Int"],
            ["function", "kotlin", "kotlin.Int"]
        ])
    );
    assert_eq!(
        json(&db, "workspace.find('q.old').items[0].annotations[0].name"),
        json!("Deprecated")
    );
}

/// REQ-0780: a declaration of a class file has the fields of a source one.
#[test]
fn a_library_declaration_has_the_same_data_model() {
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        assert!(std::env::var_os("CI").is_none());
        return;
    };
    let mut db = TestDb::new();
    let classpath = ClasspathInput::new(db.db(), vec![jdk.clone()].into());
    db.db_mut().set_classpath(classpath);
    let text = "class A { String f(java.util.List<String> l) { return l.get(0); } }";
    db.add_file_at(&format!("{ROOT}/A.java"), text, Language::Java);
    db.seal_workspace();
    assert_eq!(
        json(
            &db,
            "c = workspace.find('A#f').items[0].callees().items[0].declaration
o = c.owner
{'target': c.target, 'returns': c.returns.name, 'params': [p.type.name for p in c.params],
 'owner': o.target, 'kind': o.kind, 'access': o.access, 'type_params': [t.name for t in o.type_params],
 'field': [f.name for f in workspace.find('java.lang.Boolean').items[0].fields if f.access == 'public'],
 'deprecated': [a.name for a in workspace.find('java.lang.Character#isSpace').items[0].annotations]}"
        ),
        json!({
            "target": "java.util.List#get", "returns": "E", "params": ["int"],
            "owner": "java.util.List", "kind": "interface", "access": "public",
            "type_params": ["E"], "field": ["TRUE", "FALSE", "TYPE"],
            "deprecated": ["Deprecated"]
        })
    );
}

#[test]
fn a_location_leads_to_its_node_type_and_declaration() {
    let db = shapes();
    let at = "f = workspace.file('src/p/Square.java')\n";
    let answer = json(
        &db,
        &format!(
            "{at}n = f.node_at((5, 27))
call = n.parent.parent
{{'kinds': [n.kind, call.kind], 'text': call.text.strip(),
  'children': [c.text for c in n.children if c.is_token and c.kind == 'IDENT'],
  'type': f.type_at((5, 27)).name, 'at': [d.target for d in f.resolve((5, 27))],
  'from_location': f.node_at(f.declarations()[0].location).kind == f.node_at((3, 7)).kind}}"
        ),
    );
    assert_eq!(
        answer,
        json!({
            "kinds": ["NAME_REF", "CALL_EXPR"], "text": "area(1)", "children": ["area"],
            "type": "int", "at": ["p.Square#area"], "from_location": true
        })
    );
    // A local has a place and no target.
    assert_eq!(
        json(
            &db,
            &format!(
                "{at}[(d.kind, d.name, d.target, d.location.column) for d in f.resolve((5, 43))]"
            )
        ),
        json!([["local", "n", null, 23]])
    );
    assert!(matches!(
        eval(&db, &format!("{at}f.type_at((500, 1))")),
        Err(ScriptError::Raised(text)) if text.contains("outside src/p/Square.java")
    ));
}

#[test]
fn hover_symbols_completions_and_renames_come_from_the_services() {
    let db = shapes();
    let hover = json(&db, "workspace.find('q.old').items[0].hover()");
    assert!(
        hover.as_str().unwrap().contains("fun old(n: Int)"),
        "{hover}"
    );
    assert_eq!(
        targets(&db, "workspace.symbols('Squ').items"),
        json!(["p.Square"])
    );
    assert_eq!(
        json(
            &db,
            "f = workspace.file('src/p/Square.java')\n[i.label for i in f.completions((5, 43)).items if i.label in ['n', 'twice']]"
        ),
        json!(["n", "twice"])
    );
    assert_eq!(
        json(
            &db,
            "r = rename_preview(workspace.find('q.old').items[0], 'fresh')
[(e.location.path, e.location.line, e.new_text) for e in r.edits]"
        ),
        json!([
            ["src/q/top.kt", 3, "fresh"],
            ["src/q/top.kt", 4, "fresh"],
            ["src/q/top.kt", 5, "fresh"]
        ])
    );
    assert_eq!(
        json(
            &db,
            "[e.name for e in workspace.file('src/p/Shape.java').outline()[0].children]"
        ),
        json!(["area", "Shape"])
    );
}

#[test]
fn a_diagnostic_leaves_its_fixes_to_the_call_that_asks_for_them() {
    let db = shapes();
    let found = json(&db, "workspace.diagnostics(['**/*.kt'])");
    assert_eq!(found["total"], 1);
    assert_eq!(found["items"][0]["file"], "src/q/top.kt");
    assert_eq!(found["items"][0].get("codeActions"), None);
    let file = "f = workspace.file('src/q/top.kt')\n";
    assert_eq!(
        json(
            &db,
            &format!("{file}[x.title for x in f.code_actions(f.diagnostics()[0])]")
        ),
        json!(["Fix it"])
    );
    assert!(matches!(
        eval(&db, &format!("{file}f.code_actions('J1')")),
        Err(ScriptError::Raised(_))
    ));
}

/// A cut list says how long the whole one is (REQ-0786).
#[test]
fn a_limited_read_reports_the_full_count() {
    let db = shapes();
    assert_eq!(
        json(
            &db,
            "r = workspace.find('p.Shape#area').items[0].callers(limit = 1)\n[len(r.items), r.total, r.truncated]"
        ),
        json!([1, 2, true])
    );
    assert_eq!(
        json(
            &db,
            "r = workspace.files(limit = 3)\n[len(r.items), r.total, r.truncated]"
        ),
        json!([3, 3, false])
    );
    // `area` twice, in a search that ranks before it cuts.
    assert_eq!(
        json(
            &db,
            "r = workspace.symbols('area', limit = 1)\n[len(r.items), r.total, r.truncated]"
        ),
        json!([1, 2, true])
    );
    assert!(matches!(
        eval(&db, "workspace.files(limit = 0)"),
        Err(ScriptError::Raised(text)) if text.contains("at least 1")
    ));
}

/// The bytes depend on nothing but the state and the script (REQ-0787).
#[test]
fn a_result_keeps_its_order_and_its_bytes() {
    let db = shapes();
    assert_eq!(
        eval(
            &db,
            "{'z': 1, 'a': (True, None, 1.5, \"\\\"é\"), 'm': struct(y = 1, b = [])}"
        ),
        Ok(r#"{"z":1,"a":[true,null,1.5,"\"é"],"m":{"y":1,"b":[]}}"#.to_owned())
    );
    let all = "[(d, d.callers(), d.refs(), d.hover()) for f in workspace.files().items for d in f.declarations()]";
    let first = eval(&db, all).unwrap();
    assert!(first.len() > 1_000, "{first}");
    assert_eq!(eval(&db, all).as_ref(), Ok(&first));
    // A second database holds the files in another order.
    let other = workspace(&[
        ("src/p/Shape.java", SHAPE),
        ("src/q/top.kt", TOP),
        ("src/p/Square.java", SQUARE),
    ]);
    assert_eq!(eval(&other, all).as_ref(), Ok(&first));
}

/// `print` never reaches the result (REQ-0790).
#[test]
fn printed_text_stays_out_of_the_result() {
    let db = shapes();
    let output = run_with(
        &db,
        &Script::text("inline", "print('one', 2)\nprint('three')\n[4]"),
        &[],
        Limits::default(),
    );
    assert_eq!(output.log, "one 2\nthree\n");
    assert_eq!(text(output).as_deref(), Ok("[4]"));
}

#[test]
fn a_value_json_has_no_form_for_is_refused() {
    let db = shapes();
    for source in [
        "workspace",
        "{1: 2}",
        "float('nan')",
        "len",
        "x = []\nx.append(x)\nx",
    ] {
        assert!(
            matches!(eval(&db, source), Err(ScriptError::Unrenderable(_))),
            "{source}"
        );
    }
}

/// A cut preview says so and how much there is, and so do the call sites
/// under each caller (REQ-0786).
#[test]
fn a_cut_preview_and_cut_call_sites_report_the_full_count() {
    let db = workspace(&[(
        "p/Old.java",
        "package p;\npublic class Old { Old a; Old b; static void f() {} void g() { f(); f(); f(); } }",
    )]);
    let preview = |limit: &str| {
        json(
            &db,
            &format!(
                "r = rename_preview(workspace.find('p.Old').items[0], 'New'{limit})
[len(r.edits), r.total_edits, [(m.path, m.new_name) for m in r.moves], r.total_moves, r.truncated]"
            ),
        )
    };
    let moves = json!([["p/Old.java", "New.java"]]);
    assert_eq!(preview(""), json!([3, 3, moves, 1, false]));
    assert_eq!(preview(", limit = 2"), json!([2, 3, moves, 1, true]));
    for calls in [
        "workspace.find('p.Old#f').items[0].callers",
        "workspace.find('p.Old#g').items[0].callees",
    ] {
        let sites = |limit: &str| {
            json(
                &db,
                &format!("c = {calls}({limit}).items[0]\n[len(c.sites), c.total, c.truncated]"),
            )
        };
        assert_eq!(sites(""), json!([3, 3, false]), "{calls}");
        assert_eq!(sites("limit = 2"), json!([2, 3, true]), "{calls}");
    }
}

/// `file` belongs to the diagnostic's identity: the same code, message and
/// range in another file is another diagnostic (REQ-0782).
#[test]
fn a_diagnostic_of_another_file_is_refused() {
    let db = workspace(&[("A.java", "class A {}"), ("B.java", "class B {}")]);
    let ask = |of: &str| {
        eval(
            &db,
            &format!(
                "d = workspace.file('{of}').diagnostics()[0]\n[f.title for f in workspace.file('A.java').code_actions(d)]"
            ),
        )
    };
    assert_eq!(ask("A.java").as_deref(), Ok(r#"["Fix it"]"#));
    assert!(matches!(
        ask("B.java"),
        Err(ScriptError::Raised(text)) if text.contains("the diagnostic is in B.java, not in A.java")
    ));
}

/// A caller that shows diagnostics gets those the result holds, each once
/// and with the fixes the command line prints (REQ-0746).
#[test]
fn the_diagnostics_of_a_result_come_whole_beside_it() {
    let db = workspace(&[("A.java", "class A {}"), ("B.java", "class B {}")]);
    let attached = |source: &str| {
        let output = run_with(&db, &Script::text("inline", source), &[], Limits::default());
        let result = output.result.unwrap();
        let held: Vec<(String, usize)> = result
            .diagnostics
            .iter()
            .map(|d| {
                let fixes = d["codeActions"].as_array().unwrap();
                (d["file"].as_str().unwrap().to_owned(), fixes.len())
            })
            .collect();
        held
    };
    assert_eq!(
        attached("ds = workspace.diagnostics().items\n{'b': ds[1], 'all': [ds[0], ds[1]]}"),
        [("B.java".to_owned(), 1), ("A.java".to_owned(), 1)]
    );
    assert_eq!(attached("workspace.diagnostics().total"), []);
}

/// Declarations one name matches equally well come by path and offset, not
/// by the order their files were loaded in (REQ-0787).
#[test]
fn equal_symbol_matches_come_by_path_and_offset() {
    let files = [
        ("a/One.java", "package a;\nclass One { void same() {} }"),
        (
            "b/Two.java",
            "package b;\nclass Two { void same(int n) {} void same() {} }",
        ),
        ("c/Three.java", "package c;\nclass Three { void same() {} }"),
    ];
    let places = |order: [usize; 3], limit: usize| {
        let db = workspace(&order.map(|n| files[n]));
        json(
            &db,
            &format!(
                "[(s.location.path, s.location.column) for s in workspace.symbols('same', limit = {limit}).items]"
            ),
        )
    };
    let all = json!([
        ["a/One.java", 18],
        ["b/Two.java", 18],
        ["b/Two.java", 38],
        ["c/Three.java", 20]
    ]);
    for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0]] {
        assert_eq!(places(order, 10), all, "{order:?}");
        // The cut keeps the first ones, whichever file is loaded first.
        assert_eq!(places(order, 1), json!([all[0]]), "{order:?}");
    }
}

/// Entries keep their order at each level, and a deep outline is read
/// without a call for each level.
#[test]
fn an_outline_keeps_its_nesting_and_order() {
    let db = workspace(&[(
        "N.java",
        "class N { int a; class M { int b; class L { int c; } int d; } int e; } class O {}",
    )]);
    assert_eq!(
        json(
            &db,
            "def shape(e): return [e.name, [[c.name, [[g.name, [h.name for h in g.children]] for g in c.children]] for c in e.children]]
[shape(e) for e in workspace.file('N.java').outline()]"
        ),
        json!([
            ["N", [
                ["a", []],
                ["M", [["b", []], ["L", ["c"]], ["d", []]]],
                ["e", []]
            ]],
            ["O", []]
        ])
    );
}

#[test]
fn a_type_alias_has_a_declaration_and_a_round_trip_target() {
    let db = workspace(&[(
        "src/q/Use.kt",
        "package q\n\ntypealias Side = Int\nfun use(s: Side) = s\n",
    )]);
    assert_eq!(
        targets(&db, "workspace.file('src/q/Use.kt').declarations()"),
        json!(["q.Side", "q.use"])
    );
    for query in ["q.Side", "src/q/Use.kt:3:11"] {
        assert_eq!(
            targets(&db, &format!("workspace.find('{query}').items")),
            json!(["q.Side"])
        );
    }
    assert_eq!(
        targets(&db, "workspace.file('src/q/Use.kt').resolve((4, 12))"),
        json!(["q.Side"])
    );
    assert_eq!(
        json(&db, "api(\"TypeAliasDecl\")[\"name\"]"),
        json!("TypeAliasDecl")
    );
    assert_eq!(
        json(&db, "workspace.find('q.Side').items[0].kind"),
        json!("type_alias")
    );
    assert_eq!(
        json(&db, "workspace.find('q.Side').items[0].aliased.name"),
        json!("Int")
    );
    assert!(
        json(&db, "workspace.find('q.Side').items[0].hover()")
            .as_str()
            .is_some_and(|text| text.contains("typealias Side = Int"))
    );
    assert_eq!(
        json(
            &db,
            "[(r.location.line, r.kind) for r in workspace.find('q.Side').items[0].refs().items]"
        ),
        json!([[4, "type"]])
    );
}

#[test]
fn a_nested_type_alias_is_reached_through_its_owner_and_import() {
    let db = workspace(&[
        (
            "src/q/Owner.kt",
            "package q\nclass Owner { typealias Side = Int }\n",
        ),
        (
            "src/r/Use.kt",
            "package r\nimport q.Owner.Side as Edge\nfun use(s: Edge) = s\n",
        ),
    ]);
    assert_eq!(
        targets(
            &db,
            "[d for d in workspace.file('src/q/Owner.kt').declarations() if d.kind == 'type_alias']"
        ),
        json!(["q.Owner.Side"])
    );
    assert_eq!(
        targets(&db, "workspace.find('q.Owner').items[0].nested"),
        json!(["q.Owner.Side"])
    );
    assert_eq!(
        targets(&db, "workspace.file('src/r/Use.kt').resolve((3, 12))"),
        json!(["q.Owner.Side"])
    );
    assert_eq!(
        targets(&db, "workspace.file('src/r/Use.kt').resolve((2, 16))"),
        json!(["q.Owner.Side"])
    );
    assert_eq!(
        json(&db, "workspace.find('q.Owner.Side').items[0].owner.target"),
        json!("q.Owner")
    );
}

#[test]
fn a_library_type_alias_is_a_declaration_with_a_target() {
    let Some(path) = vlie_binary_archives::detect_kotlin_stdlib() else {
        assert!(std::env::var_os("CI").is_none());
        return;
    };
    let mut db = TestDb::new();
    let classpath = ClasspathInput::new(
        db.db(),
        vec![vlie_salsa::JarEntry::new(path, [0; 16])].into(),
    );
    db.db_mut().set_classpath(classpath);
    db.add_file_at(
        &format!("{ROOT}/src/q/Use.kt"),
        "package q\nimport kotlin.collections.ArrayList\nfun use(s: ArrayList<Int>) = s\n",
        Language::Kotlin,
    );
    db.seal_workspace();
    let found = "workspace.find('kotlin.collections.ArrayList').items";
    assert_eq!(targets(&db, found), json!(["kotlin.collections.ArrayList"]));
    assert_eq!(
        targets(&db, "workspace.file('src/q/Use.kt').resolve((2, 27))"),
        json!(["kotlin.collections.ArrayList"])
    );
    assert_eq!(
        json(&db, &format!("[d.kind for d in {found}]")),
        json!(["type_alias"])
    );
    assert_eq!(
        json(&db, &format!("[p.name for p in {found}[0].type_params]")),
        json!(["E"])
    );
}

#[test]
fn a_type_alias_target_distinguishes_a_same_named_function() {
    let db = workspace(&[(
        "src/q/Use.kt",
        "package q\nclass Row\ntypealias Rows = Row\nfun Rows(n: Int) = Row()\n",
    )]);
    let alias = "[d for d in workspace.find('q.Rows').items if d.kind == 'type_alias']";
    assert_eq!(targets(&db, alias), json!(["q.Rows@typealias"]));
    assert_eq!(
        targets(&db, "workspace.find('q.Rows@typealias').items"),
        json!(["q.Rows@typealias"])
    );
}

#[test]
fn a_type_alias_has_expression_and_annotation_references() {
    let db = workspace(&[(
        "src/q/Use.kt",
        "package q\nclass Row(val n: Int) { companion object { val ZERO = Row(0) } }\nannotation class Mark\ntypealias Rows = Row\ntypealias Side = Int\ntypealias M = Mark\nval a = Rows(1)\nval b = Rows.ZERO\nval c = Rows::class\nval d = Side.MAX_VALUE\n@M fun f() {}\n",
    )]);
    for (line, column, alias) in [
        (7, 9, "Rows"),
        (8, 9, "Rows"),
        (9, 9, "Rows"),
        (10, 9, "Side"),
        (11, 2, "M"),
    ] {
        assert_eq!(
            targets(
                &db,
                &format!("workspace.file('src/q/Use.kt').resolve(({line}, {column}))")
            ),
            json!([format!("q.{alias}")]),
            "{line}:{column}"
        );
    }
    for (alias, lines) in [("Rows", vec![7, 8, 9]), ("Side", vec![10]), ("M", vec![11])] {
        assert_eq!(
            json(
                &db,
                &format!(
                    "[r.location.line for r in workspace.find('q.{alias}').items[0].refs().items]"
                )
            ),
            json!(lines),
            "{alias}"
        );
    }
}

#[test]
fn a_type_alias_expression_respects_value_shadowing_and_import_spelling() {
    let db = workspace(&[
        (
            "src/q/Row.kt",
            "package q\nclass Row(val n: Int)\ntypealias Rows = Row\n",
        ),
        (
            "src/r/Use.kt",
            "package r\nimport q.Rows as R\nval a = R(1)\nval b = q.Rows(2)\nfun shadow() { val R = 1; val n = R }\n",
        ),
    ]);
    for (line, column) in [(3, 9), (4, 11)] {
        assert_eq!(
            targets(
                &db,
                &format!("workspace.file('src/r/Use.kt').resolve(({line}, {column}))")
            ),
            json!(["q.Rows"]),
            "{line}:{column}"
        );
    }
    assert_eq!(
        json(
            &db,
            "[d.kind for d in workspace.file('src/r/Use.kt').resolve((5, 35))]"
        ),
        json!(["local"])
    );
    assert_eq!(
        json(
            &db,
            "[r.location.line for r in workspace.find('q.Rows').items[0].refs().items]"
        ),
        json!([2, 3, 4])
    );
}

/// REQ-0653: only admitted files are passed to the diagnostic analysis.
#[test]
fn transform_preconditions_skip_unrelated_java_and_kotlin_files() {
    use vlie_extension_abi::FilePrecondition;
    use vlie_extension_starlark::{Stability, args::ArgSchema};

    let db = workspace(&[
        (
            "src/Caller.java",
            "class Caller { void f() { var c = clock(); c.now(); } }",
        ),
        ("src/Caller.kt", "fun call() = clock().now()"),
        ("src/Unrelated.java", "class Unrelated {}"),
        ("src/Unrelated.kt", "fun unrelated() = 0"),
        ("extra/Selected.kt", "fun selected() = 1"),
    ]);
    // OnePerFile emits exactly one diagnostic per file it is asked to analyze.
    let source = r#"def main(args):
    return {
        "files": [f.path for f in workspace.files().items],
        "diagnostics": [d.file for d in workspace.diagnostics().items],
        "java": [f.path for f in workspace.files("**/*.java").items],
        "excluded": workspace.file("src/Unrelated.java"),
    }
"#;
    let run = |preconditions| {
        let script = Script::packaged(
            "transform",
            source.into(),
            ArgSchema::default(),
            Stability::Stable,
        )
        .with_preconditions(preconditions);
        let result = text(run_with(&db, &script, &[], Limits::default())).unwrap();
        serde_json::from_str::<serde_json::Value>(&result).unwrap()
    };
    let name = FilePrecondition::Name("com.acme.Clock.now".into());
    assert_eq!(
        run(vec![name.clone()]),
        json!({
            "files": ["src/Caller.java", "src/Caller.kt"],
            "diagnostics": ["src/Caller.java", "src/Caller.kt"],
            "java": ["src/Caller.java"], "excluded": null
        })
    );
    assert_eq!(
        run(vec![name, FilePrecondition::Glob("extra/**".into())]),
        json!({
            "files": ["extra/Selected.kt", "src/Caller.java", "src/Caller.kt"],
            "diagnostics": ["extra/Selected.kt", "src/Caller.java", "src/Caller.kt"],
            "java": ["src/Caller.java"], "excluded": null
        })
    );
    assert_eq!(
        run(Vec::new()),
        json!({
            "files": [], "diagnostics": [], "java": [], "excluded": null
        })
    );
}

/// REQ-0653: implicit component calls are candidates even without a written name.
#[test]
fn transform_preconditions_admit_kotlin_destructuring() {
    use vlie_extension_abi::FilePrecondition;
    use vlie_extension_starlark::{Stability, args::ArgSchema};

    let db = workspace(&[
        (
            "Destructure.kt",
            "fun read(p: Pair<Int, Int>) { val (a, b) = p }",
        ),
        (
            "Explicit.kt",
            "fun read(p: Pair<Int, Int>) = p.component1()",
        ),
        ("Unrelated.kt", "val unrelated = 0"),
    ]);
    let script = Script::packaged(
        "transform",
        "def main(args): return [f.path for f in workspace.files().items]".into(),
        ArgSchema::default(),
        Stability::Stable,
    )
    .with_preconditions(vec![FilePrecondition::Name(
        "kotlin.Pair.component1".into(),
    )]);
    assert_eq!(
        text(run_with(&db, &script, &[], Limits::default())).unwrap(),
        r#"["Destructure.kt","Explicit.kt"]"#
    );
}

/// REQ-0653: explicit declaration searches retain access to excluded files.
#[test]
fn transform_preconditions_preserve_declaration_searches() {
    use vlie_extension_abi::FilePrecondition;
    use vlie_extension_starlark::{Stability, args::ArgSchema};

    let db = workspace(&[
        (
            "p/Hidden.java",
            "package p; public class Hidden { public static int value() { return 1; } }",
        ),
        (
            "p/Caller.java",
            "package p; class Caller { int now() { return Hidden.value(); } }",
        ),
    ]);
    let script = Script::packaged(
        "transform",
        r#"def main(args):
    return {
        "files": [f.path for f in workspace.files().items],
        "found": [d.target for d in workspace.find("p.Hidden").items],
        "symbols": [d.target for d in workspace.symbols("Hidden").items],
        "callees": [c.declaration.target for c in workspace.find("p.Caller#now").items[0].callees().items],
    }
"#
        .into(),
        ArgSchema::default(),
        Stability::Stable,
    )
    .with_preconditions(vec![FilePrecondition::Name("p.Caller.now".into())]);
    let result = text(run_with(&db, &script, &[], Limits::default())).unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&result).unwrap(),
        json!({"files": ["p/Caller.java"], "found": ["p.Hidden"], "symbols": ["p.Hidden"], "callees": ["p.Hidden#value"]})
    );
}

/// REQ-0668, REQ-0671: `workspace.diagnostics(overlays = [...])` accepts dicts
/// and structs, filters by `paths` when given, keeps overlay fixes on attached
/// diagnostics, and rejects invalid overlays with `ScriptError::InvalidOverlay`.
#[test]
fn workspace_diagnostics_overlays_preserve_fixes_and_reject_invalid_entries() {
    let db = shapes();
    let script = Script::text(
        "overlay",
        "workspace.diagnostics(overlays = [\
            {'path': 'src/p/Shape.java', 'text': 'class Shape {}'}, \
            struct(path = 'src/q/top.kt', text = 'fun top() {}')\
        ]).items",
    );
    let output = run_with(&db, &script, &[], Limits::default());
    let result = output.result.expect("valid overlay call");
    assert_eq!(result.diagnostics.len(), 2);
    assert_eq!(result.diagnostics[0]["file"], "src/p/Shape.java");
    assert_eq!(result.diagnostics[0]["message"], "overlay: class Shape {}");
    assert_eq!(result.diagnostics[0]["codeActions"][0]["id"], "overlay-fix");
    assert_eq!(result.diagnostics[1]["file"], "src/q/top.kt");
    assert_eq!(
        result.overlay_text_sources,
        vec![
            ("src/p/Shape.java".to_owned(), "overlay".to_owned()),
            ("src/q/top.kt".to_owned(), "overlay".to_owned()),
        ]
    );

    // Overlay diagnostics compare equal to saved diagnostics with the same
    // identity even though overlay diagnostics carry filled `codeActions`, and
    // `file.code_actions` returns the overlay's own fixes without re-analyzing disk.
    assert_eq!(
        json(
            &db,
            "before = workspace.diagnostics(['src/q/top.kt']).items\n\
             after = workspace.diagnostics(['src/q/top.kt'], overlays = [{'path': 'src/q/top.kt', 'text': ''}]).items\n\
             f = workspace.file('src/q/top.kt')\n\
             [before[0] == after[0], [x.title for x in f.code_actions(after[0])]]"
        ),
        json!([true, ["Fix overlay"]])
    );

    let filtered = json(
        &db,
        "workspace.diagnostics(['**/*.kt'], overlays = [\
            {'path': 'src/p/Shape.java', 'text': 'class Shape {}'}, \
            {'path': 'src/q/top.kt', 'text': 'fun top() {}'}\
        ])",
    );
    assert_eq!(filtered["total"], 1);
    assert_eq!(filtered["items"][0]["file"], "src/q/top.kt");

    // Packaged transforms with `applies_to` preconditions refuse overlays.
    let transform = Script::packaged(
        "transform",
        "def main(args):\n    return workspace.diagnostics(overlays = [{'path': 'src/p/Shape.java', 'text': 'class Shape {}'}]).items"
            .into(),
        vlie_extension_starlark::args::ArgSchema::default(),
        vlie_extension_starlark::Stability::Stable,
    )
    .with_preconditions(vec![vlie_extension_abi::FilePrecondition::Glob(
        "src/**/*.java".into(),
    )]);
    assert!(matches!(
        run_with(&db, &transform, &[], Limits::default()).result,
        Err(ScriptError::InvalidOverlay(_))
    ));

    for invalid in [
        "workspace.diagnostics(overlays = [{'path': '../outside.java', 'text': 'class A {}'}])",
        "workspace.diagnostics(overlays = [{'path': 'A.java'}])",
        "workspace.diagnostics(overlays = [{'path': 'A.java', 'text': 1}])",
        "workspace.diagnostics(overlays = [{'path': 'A.java', 'text': '', 'extra': ''}])",
        "workspace.diagnostics(overlays = [123])",
    ] {
        assert!(
            matches!(eval(&db, invalid), Err(ScriptError::InvalidOverlay(_))),
            "expected InvalidOverlay for `{invalid}`"
        );
    }
}

#[test]
fn top_level_main_respects_source_order_and_positions_reject_past_eol() {
    let db = workspace(&[("A.java", "// 😀\r\nclass A {\r\n    int x = 1;\r\n}\r\n")]);
    // Later `def main(args)` overrides earlier `def main(ctx, args)` in source order.
    let source = r#"
def main(ctx, args):
    return 'wrong'
def main(args):
    return 'right'
"#;
    assert_eq!(json(&db, source), json!("right"));

    // Past-EOL character column and past-EOL UTF-16 column on a CRLF line with
    // a surrogate pair (`// 😀` has 5 UTF-16 units) must both be refused.
    assert!(
        eval(&db, "workspace.file('A.java').node_at((2, 50))").is_err(),
        "character column past EOL must fail"
    );
    assert!(
        eval(
            &db,
            "workspace.file('A.java').node_at(struct(line = 0, character = 6))"
        )
        .is_err(),
        "UTF-16 column past EOL must fail"
    );
    // Valid 1-based character column on CRLF line succeeds (`class A {`).
    assert!(
        eval(&db, "workspace.file('A.java').node_at((2, 7)).text").is_ok(),
        "character column within CRLF line must succeed"
    );
    // Valid UTF-16 column inside surrogate pair (4) succeeds.
    assert!(
        eval(
            &db,
            "workspace.file('A.java').node_at(struct(line = 0, character = 4)).text"
        )
        .is_ok(),
        "UTF-16 column inside line must succeed"
    );
    // Non-string `path` in a position struct must be refused.
    assert!(
        eval(
            &db,
            "workspace.file('A.java').node_at(struct(path = 123, line = 2, column = 1))"
        )
        .is_err(),
        "non-string path in Position::unpack must fail"
    );
}
