// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Module declarations (JLS 7.7).

use vlie_item_tree::{Item, ItemTree, ModuleItem, PackageName};

use super::{annotated_by, list, spaced, tree_of, ty, words};

fn module_tree(text: &str) -> ItemTree {
    tree_of(vlie_parse_queries::AstNode::syntax(
        &vlie_parse_queries::parse_java_module(text).tree(),
    ))
}

fn modules(text: &str) -> Vec<ModuleItem> {
    let tree = module_tree(text);
    tree.items
        .iter()
        .map(|item| match item {
            Item::Module(module) => module.clone(),
            other => panic!("only modules in {text:?}: {other:?}"),
        })
        .collect()
}

fn module(text: &str) -> ModuleItem {
    match &modules(text)[..] {
        [module] => module.clone(),
        found => panic!("one module in {text:?}: {found:?}"),
    }
}

fn dotted(name: &PackageName) -> String {
    let names: Vec<&str> = name.segments().iter().map(|n| n.as_str()).collect();
    names.join(".")
}

fn to(targets: &[PackageName]) -> String {
    match targets {
        [] => String::new(),
        targets => {
            let targets: Vec<String> = targets.iter().map(dotted).collect();
            format!("to {}", targets.join(", "))
        }
    }
}

/// Each directive of `module m { written }` as one line, by kind.
fn directives(written: &str) -> Vec<String> {
    let text = format!("module m {{ {written} }}");
    let m = module(&text);
    let mut lines = Vec::new();
    for r in &m.requires {
        let name = dotted(&r.module_name);
        lines.push(spaced(
            ["requires"]
                .into_iter()
                .chain(words(r.modifiers))
                .chain([&name[..]]),
        ));
    }
    for e in &m.exports {
        lines.push(spaced(["exports", &dotted(&e.package), &to(&e.to)]));
    }
    for o in &m.opens {
        lines.push(spaced(["opens", &dotted(&o.package), &to(&o.to)]));
    }
    lines.extend(m.uses.iter().map(|u| format!("uses {}", ty(u))));
    for p in &m.provides {
        let with = match &p.impls[..] {
            [] => String::new(),
            impls => format!("with {}", list(impls)),
        };
        lines.push(spaced(["provides", &ty(&p.service), &with]));
    }
    lines
}

#[track_caller]
fn check(cases: &[(&str, &[&str])]) {
    for (written, expected) in cases {
        assert_eq!(directives(written), *expected, "{written}");
    }
}

#[test]
fn each_directive_keeps_its_names() {
    check(&[
        ("", &[]),
        ("requires a;", &["requires a"]),
        ("requires a.b.c;", &["requires a.b.c"]),
        ("exports p;", &["exports p"]),
        ("exports p.q to a, b.c;", &["exports p.q to a, b.c"]),
        ("opens p.q;", &["opens p.q"]),
        ("opens p to a.b;", &["opens p to a.b"]),
        ("uses S;", &["uses S"]),
        ("uses a.b.S;", &["uses a.b.S"]),
        ("provides a.S with b.T;", &["provides a.S with b.T"]),
        ("provides S with T, b.c.U;", &["provides S with T, b.c.U"]),
    ]);
}

#[test]
fn directives_of_one_kind_keep_their_order() {
    check(&[(
        "provides S with T; requires b; exports q; requires a; exports p; uses V; uses U;",
        &[
            "requires b",
            "requires a",
            "exports q",
            "exports p",
            "uses V",
            "uses U",
            "provides S with T",
        ],
    )]);
}

#[test]
fn a_requires_keeps_its_modifiers() {
    check(&[
        ("requires static a;", &["requires static a"]),
        ("requires transitive a;", &["requires transitive a"]),
        (
            "requires static transitive a;",
            &["requires static transitive a"],
        ),
        (
            "requires transitive static a;",
            &["requires static transitive a"],
        ),
        (
            "requires transitive transitive a;",
            &["requires transitive a"],
        ),
    ]);
}

#[test]
fn a_restricted_keyword_can_be_a_name() {
    // JLS 3.9: each is a keyword only where the grammar expects it.
    check(&[
        ("requires transitive;", &["requires transitive"]),
        (
            "requires transitive transitive;",
            &["requires transitive transitive"],
        ),
        ("requires transitive.a;", &["requires transitive.a"]),
        (
            "requires static transitive;",
            &["requires static transitive"],
        ),
        ("exports to.with to module;", &["exports to.with to module"]),
        (
            "provides uses.S with opens.T;",
            &["provides uses.S with opens.T"],
        ),
    ]);
    // The two readings of the same words differ in the module named.
    let named = module("module m { requires transitive; }");
    assert!(named.requires[0].modifiers.is_empty());
    assert_eq!(dotted(&named.requires[0].module_name), "transitive");
    let modified = module("module m { requires transitive a; }");
    assert_eq!(dotted(&modified.requires[0].module_name), "a");
}

#[test]
fn a_directive_without_a_name_declares_nothing() {
    check(&[
        ("requires;", &[]),
        ("requires static;", &[]),
        ("exports;", &[]),
        ("opens;", &[]),
        ("provides;", &[]),
        ("requires; requires a;", &["requires a"]),
        // A `uses` keeps its place, which a check reports at.
        ("uses; uses S;", &["uses !", "uses S"]),
    ]);
}

#[test]
fn a_missing_target_leaves_the_directive_and_the_others() {
    check(&[
        ("exports p to ;", &["exports p"]),
        ("exports p to a, ;", &["exports p to a"]),
        ("opens p to , a;", &["opens p to a"]),
        ("provides S;", &["provides S"]),
        ("provides S with ;", &["provides S"]),
        ("provides S with T, , b.U;", &["provides S with T, b.U"]),
    ]);
}

#[test]
fn a_fault_keeps_the_directives_before_it() {
    check(&[
        ("requires a; foo b; requires c;", &["requires a"]),
        ("requires a exports p;", &["requires a", "exports p"]),
    ]);
    let open = module("module m { requires a; exports p");
    assert_eq!(open.requires.len(), 1);
    assert_eq!(open.exports.len(), 1);
}

#[test]
fn a_module_keeps_its_dotted_name() {
    for (text, expected) in [
        ("module m {}", "m"),
        ("module a.b.c {}", "a.b.c"),
        ("open module a.b {}", "a.b"),
        ("module open {}", "open"),
        ("module module {}", "module"),
        ("module {}", ""),
        ("open {}", ""),
        // `module` missing or misspelled before the name.
        ("open a.b {}", "a.b"),
        ("open modul a.b {}", "a.b"),
    ] {
        assert_eq!(module(text).name.as_str(), expected, "{text}");
    }
}

#[test]
fn the_annotations_and_imports_of_a_module_belong_to_the_file() {
    let tree = module_tree("import a.B; @Deprecated @p.A module m {}");
    assert_eq!(annotated_by(&tree.file_annotations), "@Deprecated @p.A");
    assert_eq!(tree.imports.len(), 1);
    assert_eq!(tree.items.len(), 1);
}

#[test]
fn each_declaration_in_one_file_has_its_own_id() {
    let found = modules("module a { requires x; } module b { requires y; }");
    let named: Vec<(&str, u32)> = found
        .iter()
        .map(|m| (m.name.as_str(), m.ast_id.0))
        .collect();
    assert_eq!(named, [("a", 0), ("b", 1)]);
    assert_eq!(dotted(&found[1].requires[0].module_name), "y");
}

#[test]
fn every_prefix_of_a_descriptor_gives_only_written_names() {
    let text = "@A open module a.b { requires static transitive c.d; exports e.f to g, h.i; \
                opens j to k; uses l.M; provides n.O with p.Q, R; }";
    for (end, _) in text.char_indices() {
        let prefix = &text[..end];
        let tree = module_tree(prefix);
        for item in &tree.items {
            let Item::Module(m) = item else {
                continue; // the words before `module` open an ordinary unit
            };
            let exported = m
                .exports
                .iter()
                .flat_map(|e| e.to.iter().chain([&e.package]));
            let opened = m.opens.iter().flat_map(|o| o.to.iter().chain([&o.package]));
            let required = m.requires.iter().map(|r| &r.module_name);
            for name in exported.chain(opened).chain(required) {
                assert!(!name.segments().is_empty(), "{prefix:?}: {m:?}");
                let written = dotted(name);
                assert!(prefix.contains(&written), "{written} in {prefix:?}");
            }
            for provided in &m.provides {
                let types = provided.impls.iter().chain([&provided.service]);
                for written in types.map(ty) {
                    assert!(prefix.contains(&written), "{written} in {prefix:?}");
                }
            }
        }
    }
}
