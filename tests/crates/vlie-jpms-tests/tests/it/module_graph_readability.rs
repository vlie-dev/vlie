// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Readability and graph ownership over module declarations.
use smol_str::SmolStr;
use std::sync::Arc;
use vlie_core::Language;
use vlie_jpms::{JdkModule, ModuleGraph, ModuleNode, RequiresDir, module_graph};
use vlie_salsa::{FileId, SourceFile};

fn node(name: &str, requires: &[(&str, bool)]) -> ModuleNode {
    ModuleNode {
        name: SmolStr::new(name),
        file: FileId::new(0),
        requires: requires
            .iter()
            .map(|(n, transitive)| RequiresDir {
                name: SmolStr::new(n),
                transitive: *transitive,
            })
            .collect(),
        exports: Vec::new(),
        provides: Vec::new(),
        descriptors: Vec::new(),
        packages: Vec::new(),
        deprecation: None,
    }
}

/// `--add-reads a=b` reads as one more plain `requires b` of `a`, as
/// javac appends it to `a`'s directives: `a` reads `b` and what `b`
/// requires transitively, and an `--add-reads` of a module `a` reads
/// gives `a` nothing.
#[test]
fn add_reads_reads_as_a_plain_requires_of_its_module() {
    let graph = ModuleGraph {
        modules: Arc::from([
            node("a", &[("m", false)]),
            node("b", &[("t", true), ("p", false)]),
            node("m", &[]),
            node("t", &[]),
            node("p", &[]),
            node("x", &[]),
        ]),
        has_named_module: true,
        jdk_modules: Arc::default(),
    };
    let options = vlie_salsa::JavacOptions {
        add_reads: vec![
            (SmolStr::new("a"), vec![SmolStr::new("b")]),
            (SmolStr::new("m"), vec![SmolStr::new("x")]),
        ],
        ..Default::default()
    };
    let direct = &graph.modules[0].requires;
    let reads = |to: &str| graph.reads_through("a", direct, to, Some(&options));
    assert!(!graph.reads_through("a", direct, "b", None));
    assert!(reads("b"));
    assert!(reads("t"), "b requires t transitively");
    assert!(!reads("p"), "b's plain requires gives a nothing");
    assert!(!reads("x"), "m's --add-reads gives a nothing");
}

/// `--add-reads a=ALL-UNNAMED` lets `a` read every resolved module, as javac 25
/// accepts `a` using an exported type of a module it doesn't require;
/// another module's `--add-reads` of it gives `a` nothing.
#[test]
fn add_reads_of_all_unnamed_reads_only_resolved_modules() {
    let graph = ModuleGraph {
        modules: Arc::from([node("a", &[]), node("b", &[]), node("c", &[])]),
        has_named_module: true,
        jdk_modules: Arc::from([JdkModule {
            name: "java.sql".into(),
            requires: Vec::new(),
            exports: Vec::new(),
            packages: vec!["java.sql".into()],
            deprecation: None,
            not_resolved_by_default: false,
        }]),
    };
    let direct = &graph.modules[0].requires;
    let mut all_unnamed = vlie_salsa::JavacOptions {
        add_reads: vec![(SmolStr::new("a"), vec![SmolStr::new("ALL-UNNAMED")])],
        ..Default::default()
    };
    assert!(graph.reads_through("a", direct, "b", Some(&all_unnamed)));
    assert!(graph.reads_through("a", direct, "c", Some(&all_unnamed)));
    assert!(!graph.reads_through("a", direct, "java.sql", Some(&all_unnamed)));
    all_unnamed.add_modules.push("java.sql".into());
    assert!(graph.reads_through("a", direct, "java.sql", Some(&all_unnamed)));
    let other = vlie_salsa::JavacOptions {
        add_reads: vec![(SmolStr::new("c"), vec![SmolStr::new("ALL-UNNAMED")])],
        ..Default::default()
    };
    assert!(!graph.reads_through("a", direct, "b", Some(&other)));
}

/// ADR-0410 outcome 1: JLS 7.7.1 readability over a cycle, a transitive
/// chain and a plain two-step chain.
#[test]
fn reads_follows_only_requires_transitive_past_the_first_edge() {
    let graph = ModuleGraph {
        modules: Arc::from([
            node("a", &[("b", false), ("t", false)]),
            node("b", &[("c", false)]),
            node("c", &[]),
            node("t", &[("u", true)]),
            node("u", &[("v", true)]),
            node("v", &[]),
            node("x", &[("y", false)]),
            node("y", &[("x", true)]),
        ]),
        has_named_module: true,
        jdk_modules: Arc::default(),
    };
    assert!(graph.reads("a", "a"));
    assert!(graph.reads("a", "java.base"));
    assert!(graph.reads("a", "b"));
    assert!(
        !graph.reads("a", "c"),
        "a plain requires doesn't carry b's reads"
    );
    assert!(graph.reads("a", "u"));
    assert!(graph.reads("a", "v"), "requires transitive chains");
    assert!(graph.reads("x", "x"));
    assert!(graph.reads("x", "y"));
    assert!(
        graph.reads("a", "unknown"),
        "a module with no descriptor is a missing fact"
    );
}

/// REQ-2805: a cycle of `requires transitive` edges past the first edge
/// ends the walk, which still finds every module the cycle carries and
/// none it doesn't reach.
#[test]
fn reads_terminates_on_a_transitive_cycle() {
    let graph = ModuleGraph {
        modules: Arc::from([
            node("a", &[("b", false)]),
            node("b", &[("c", true)]),
            node("c", &[("b", true)]),
            node("d", &[]),
        ]),
        has_named_module: true,
        jdk_modules: Arc::default(),
    };
    assert!(graph.reads("a", "b"));
    assert!(graph.reads("a", "c"), "b's transitive c is read through b");
    assert!(
        !graph.reads("a", "d"),
        "a module no edge reaches stays unread"
    );
    assert!(graph.reads("c", "b") && graph.reads("b", "c"));
}

/// REQ-2820: a file the change pipeline creates after the workspace
/// bootstrap belongs to the module a file of its logical path does when
/// the bootstrap interns it.
#[test]
fn a_file_created_later_belongs_to_the_module_a_bootstrap_file_does() {
    const DESCRIPTOR: &str = "m/module-info.java";
    const PATH: &str = "m/p/A.java";
    const TEXT: &str = "package p;\npublic class A {}\n";
    let owner_name = |db: &vlie_salsa::TestDb, file: SourceFile| {
        let graph = module_graph(db.db());
        graph
            .owning_module(db.db(), file)
            .map(|module| module.name.clone())
    };

    let mut bootstrap = vlie_salsa::TestDb::new();
    bootstrap.add_file_at(DESCRIPTOR, "module m {}\n", Language::Java);
    let (at_bootstrap, _) = bootstrap.add_file_at(PATH, TEXT, Language::Java);
    bootstrap.seal_workspace();

    let mut later = vlie_salsa::TestDb::new();
    later.add_file_at(DESCRIPTOR, "module m {}\n", Language::Java);
    later.seal_workspace();
    let file_id = FileId::new(1);
    later.apply_vfs_changes(&[vlie_salsa::VfsChange::Create {
        file_id,
        content: Arc::from(TEXT),
        language: Language::Java,
        path: SmolStr::new(PATH),
        durability: salsa::Durability::LOW,
        undecodable: None,
    }]);
    let created = later.db().lookup_file(file_id).unwrap();

    assert_eq!(
        owner_name(&bootstrap, at_bootstrap),
        Some(SmolStr::new("m"))
    );
    assert_eq!(
        owner_name(&later, created),
        owner_name(&bootstrap, at_bootstrap)
    );
}
