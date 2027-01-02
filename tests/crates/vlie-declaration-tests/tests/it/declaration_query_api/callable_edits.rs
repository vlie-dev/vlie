// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What an edit costs the receiver tables, and that a warm table gives what
//! a new one gives.

use std::collections::BTreeMap;

use proptest::prelude::*;
use smol_str::SmolStr;
use vlie_declaration_index::{source_callables_named, source_extensions_on};
use vlie_salsa::{Db, FileId, ModuleAssignments, SourceFile, TestDb};

use super::{Archives, ClassFile, Log, cancel_at_each_query};

const DECLARING: &str = "package p\nclass C\nclass D";
const USING: &str = "package q\nimport p.C as Use\nfun Use.call() {}";

fn on(db: &dyn Db, receiver: &str) -> Vec<String> {
    source_extensions_on(db, receiver, None)
        .into_iter()
        .map(|(name, member)| format!("{}.{name}", member.file.index()))
        .collect()
}

/// Files that are each a module of their own.
fn add_modules(fixture: &mut TestDb, texts: &[&str]) -> Vec<SourceFile> {
    let (sources, files): (Vec<SourceFile>, Vec<FileId>) =
        texts.iter().map(|text| fixture.add_kotlin(text)).unzip();
    fixture.seal_workspace();
    let modules: BTreeMap<FileId, SmolStr> = files
        .into_iter()
        .map(|file| (file, smol_str::format_smolstr!("m{}", file.index())))
        .collect();
    let input = ModuleAssignments::new(fixture.db(), modules, BTreeMap::new());
    fixture.db_mut().set_module_assignments(input);
    sources
}

/// An import or an alias decides the receiver without touching a declared
/// name. Only the table of receivers is made again then.
#[test]
fn a_receiver_that_resolves_differently_leaves_the_names_alone() {
    let (mut fixture, log) = Log::of_new_db();
    let sources = add_modules(&mut fixture, &[DECLARING, USING]);
    let read = |fixture: &TestDb| {
        let db = fixture.db();
        (
            on(db, "p.C"),
            on(db, "p.D"),
            source_callables_named(db, "call").len(),
        )
    };
    let call = || vec!["1.call".to_owned()];
    assert_eq!(read(&fixture), (call(), vec![], 1));
    for (edited, text, expected, tables) in [
        // The import names another class.
        (
            1,
            "package q\nimport p.D as Use\nfun Use.call() {}",
            (vec![], call(), 1),
            [0, 1],
        ),
        // Nothing declares the class any more, and then an alias does.
        (
            1,
            "package q\nimport p.E as Use\nfun Use.call() {}",
            (vec![], vec![], 1),
            [0, 1],
        ),
        (
            0,
            "package p\nclass C\nclass D\ntypealias E = D",
            (vec![], call(), 1),
            [1, 1],
        ),
        (
            0,
            "package p\nclass C\nclass D\ntypealias E = C",
            (call(), vec![], 1),
            [0, 1],
        ),
        // The class goes, and comes back.
        (
            0,
            "package p\nclass D\ntypealias E = C",
            (vec![], vec![], 1),
            [1, 1],
        ),
        (
            0,
            "package p\nclass C\nclass D\ntypealias E = C",
            (call(), vec![], 1),
            [1, 1],
        ),
    ] {
        fixture.set_file_text(sources[edited], text);
        let mut found = None;
        let runs = log.runs_of(["unit_top_levels", "unit_extensions"], || {
            found = Some(read(&fixture));
        });
        assert_eq!(found.unwrap(), expected, "{text}");
        assert!(runs[0] <= tables[0], "{text}: {runs:?}");
        assert!(runs[1] >= tables[1], "{text}: {runs:?}");
    }
}

/// A body, a comment and a new member change no receiver, so no table is
/// made again.
#[test]
fn an_edit_within_a_declaration_makes_no_table_again() {
    let (mut fixture, log) = Log::of_new_db();
    let sources = add_modules(&mut fixture, &[DECLARING, USING]);
    assert_eq!(on(fixture.db(), "p.C"), ["1.call"]);
    for (edited, text) in [
        (
            1,
            "package q\nimport p.C as Use\nfun Use.call() { val a = 1 }",
        ),
        (
            1,
            "// note\npackage q\nimport p.C as Use\n\nfun Use.call() {}",
        ),
        (0, "package p\nclass C {}\nclass D { fun member() {} }"),
    ] {
        fixture.set_file_text(sources[edited], text);
        let runs = log.runs_of(["unit_top_levels", "unit_extensions"], || {
            assert_eq!(on(fixture.db(), "p.C"), ["1.call"]);
        });
        assert_eq!(runs, [0, 0], "{text}");
    }
}

/// A class that the classpath gains or loses is a receiver, or is none.
#[test]
fn a_classpath_change_resolves_the_receivers_again() {
    let mut fixture = TestDb::new();
    add_modules(
        &mut fixture,
        &["fun lib.Box.a() {}", "import lib.*\nfun Box.b() {}"],
    );
    let mut archives = Archives::new();
    archives.add("library.jar", &[ClassFile::new("lib/Box")]);
    for entries in [&[][..], &archives.entries, &[], &archives.entries] {
        super::set_classpath(&mut fixture, entries);
        let expected: &[&str] = if entries.is_empty() {
            &[]
        } else {
            &["0.a", "1.b"]
        };
        assert_eq!(on(fixture.db(), "lib.Box"), expected);
    }
}

/// The table of receivers is whole again after a read that was stopped at
/// any of its queries.
#[test]
fn a_cancelled_table_is_made_again() {
    let queries = cancel_at_each_query(
        |fixture| {
            add_modules(fixture, &[DECLARING, USING, "package p\nfun C.own() {}"]);
        },
        |db| {
            let found = on(db, "p.C");
            assert_eq!(found, ["1.call", "2.own"]);
            found
        },
    );
    assert!(queries > 5, "{queries}");
}

const HEADS: [&str; 5] = [
    "package p\n",
    "package q\nimport p.*\n",
    "package q\nimport p.C\n",
    "package q\nimport p.D as C\n",
    "package q\n",
];
const ITEMS: [&str; 6] = [
    "class C\n",
    "class D\n",
    "fun C.one() {}\n",
    "fun D.one() {}\n",
    "val C.two: Int get() = 1\n",
    "fun <C> C.three() {}\n",
];

/// A file of a head and some of the declarations, each at most once.
fn text() -> impl Strategy<Value = String> {
    (0..HEADS.len(), 0..1usize << ITEMS.len()).prop_map(|(head, items)| {
        let chosen = (0..ITEMS.len()).filter(|at| items & (1 << at) != 0);
        chosen.fold(HEADS[head].to_owned(), |text, at| text + ITEMS[at])
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 32, ..ProptestConfig::default() })]

    /// Edits of a warm workspace give what a new workspace of the same
    /// texts gives.
    #[test]
    fn a_warm_table_is_as_a_new_one(
        start in prop::array::uniform3(text()),
        edits in prop::collection::vec((0..3usize, text()), 1..5),
    ) {
        let mut texts = start;
        let build = |texts: &[String; 3]| {
            let mut fixture = TestDb::new();
            let sources = add_modules(&mut fixture, &texts.each_ref().map(String::as_str));
            (fixture, sources)
        };
        let read = |fixture: &TestDb| {
            ["p.C", "p.D", "q.C", "q.D", "kotlin.Any"].map(|key| on(fixture.db(), key))
        };
        let (mut warm, sources) = build(&texts);
        prop_assert_eq!(read(&warm), read(&build(&texts).0));
        for (file, text) in edits {
            warm.set_file_text(sources[file], &text);
            texts[file] = text;
            prop_assert_eq!(read(&warm), read(&build(&texts).0), "{:?}", &texts);
        }
    }
}
