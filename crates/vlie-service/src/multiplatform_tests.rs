// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Editor requests on a view of a shared Kotlin multiplatform file, whose
//! declarations the common source set's view names.

use std::collections::BTreeMap;

use rowan::{TextRange, TextSize};
use vlie_common::Language;
use vlie_salsa::{Compilation, CompilationId, FileCompilations, FileId, SourceFile, TestDb};

use crate::completion::{CompletionItem, completion};
use crate::document::SyntaxDocument;
use crate::fixes::{ActionKind, code_actions, compute_fix};
use crate::formatting::FormatOptions;
use crate::hierarchy::declaration;
use crate::moniker::{MonikerKind, moniker};
use crate::navigation::{Destination, symbol_at};
use crate::references::find_references;
use crate::rename::rename;
use crate::signature::signature_help;
use crate::structure::{document_link_destination, document_links, highlights};

const COMMON: &str = "common";
const THREADED: &str = "threaded";
const JVM: &str = "jvm";

fn id(name: &str) -> CompilationId {
    CompilationId {
        module: "app".into(),
        name: name.into(),
    }
}

/// A workspace where `jvm` refines `threaded`, which refines `common`. Each
/// of `files` is a path, its text and the source set that owns it, and has a
/// view in that set and in each one that refines it.
struct Views {
    fixture: TestDb,
    views: BTreeMap<(String, &'static str), (SourceFile, FileId)>,
}

impl Views {
    fn new(files: &[(&str, &str, &str)]) -> Self {
        let sets = [COMMON, THREADED, JVM];
        let mut fixture = TestDb::new();
        let mut views = BTreeMap::new();
        let mut by_file = BTreeMap::new();
        for (path, text, owner) in files {
            let first = sets.iter().position(|set| set == owner).unwrap();
            for set in &sets[first..] {
                let java = path.ends_with(".java");
                let language = if java {
                    Language::Java
                } else {
                    Language::Kotlin
                };
                let view = fixture.add_file_at(path, text, language);
                by_file.insert(view.1, id(set));
                views.insert(((*path).to_owned(), *set), view);
            }
        }
        fixture.seal_workspace();
        let compilations = sets.iter().enumerate().map(|(i, set)| {
            let compilation = Compilation {
                kmp_depends_on: sets[..i].iter().map(|set| id(set)).collect(),
                ..Compilation::default()
            };
            (id(set), compilation)
        });
        let table = FileCompilations::new(fixture.db(), by_file, compilations.collect());
        fixture.db_mut().set_file_compilations(table);
        Self { fixture, views }
    }

    fn view(&self, path: &str, set: &'static str) -> (SourceFile, FileId) {
        self.views[&(path.to_owned(), set)]
    }

    /// The completions after `marker` in `set`'s view of `path`.
    fn complete(&self, path: &str, set: &'static str, marker: &str) -> Vec<CompletionItem> {
        let db = self.fixture.db();
        let file = self.view(path, set).0;
        let text = file.content(db);
        let end = text.find(marker).unwrap() + marker.len();
        completion(db, file, TextSize::try_from(end).unwrap()).items
    }
}

fn labels(items: &[CompletionItem]) -> Vec<&str> {
    items.iter().map(|item| item.label.as_str()).collect()
}

/// The class around the cursor owns its private members in every view of the
/// file, and a class of another file keeps its own hidden.
#[test]
fn a_platform_view_completes_its_files_private_members() {
    let views = Views::new(&[
        (
            "Vault.kt",
            "package p\n\nclass Vault {\n    private val secretCode: Int = 1\n    \
             fun open(other: Vault) {\n        other.sec\n    }\n}\n",
            COMMON,
        ),
        (
            "Thief.kt",
            "package p\n\nfun steal(vault: Vault) {\n    vault.sec\n}\n",
            COMMON,
        ),
    ]);
    for set in [COMMON, THREADED, JVM] {
        let own = views.complete("Vault.kt", set, "other.sec");
        assert_eq!(labels(&own), ["secretCode"], "{set}");
        let other = views.complete("Thief.kt", set, "vault.sec");
        assert_eq!(labels(&other), [] as [&str; 0], "{set}");
    }
}

/// Signature help shows a private function of the class around the call in
/// every view of its file.
#[test]
fn a_platform_view_shows_a_private_functions_signature() {
    let text = "package p\n\nclass Vault {\n    private fun turn(times: Int) {}\n    \
                fun open() {\n        turn()\n    }\n}\n";
    let views = Views::new(&[("Vault.kt", text, COMMON)]);
    let at = TextSize::try_from(text.find("turn()").unwrap() + "turn(".len()).unwrap();
    for set in [COMMON, THREADED, JVM] {
        let file = views.view("Vault.kt", set).0;
        let help = signature_help(views.fixture.db(), file, at);
        let shown: Vec<String> = help
            .into_iter()
            .flat_map(|help| help.signatures)
            .map(|signature| signature.label)
            .collect();
        assert_eq!(shown.len(), 1, "{set}: {shown:?}");
        assert!(shown[0].contains("turn"), "{set}: {shown:?}");
    }
}

/// An anonymous object's private member is reachable inside it in every view.
#[test]
fn a_platform_view_completes_an_anonymous_objects_private_members() {
    let views = Views::new(&[(
        "Shape.kt",
        "package p\n\ninterface Shape\n\nfun shape(): Shape = object : Shape {\n    \
         private val sideLength: Int = 1\n    fun area(): Int = this.side\n}\n",
        COMMON,
    )]);
    for set in [COMMON, JVM] {
        let items = views.complete("Shape.kt", set, "this.side");
        assert_eq!(labels(&items), ["sideLength"], "{set}");
    }
}

/// A type the open file declares ranks above one of another file of the
/// package, and each is offered once, whichever view is open.
#[test]
fn a_platform_view_ranks_its_files_types_first() {
    let views = Views::new(&[
        ("Else.kt", "package p\n\nclass GadgetA\n", COMMON),
        (
            "Here.kt",
            "package p\n\nclass GadgetB\n\nfun use(g: Gadget) {}\n",
            COMMON,
        ),
    ]);
    for set in [COMMON, THREADED, JVM] {
        let items = views.complete("Here.kt", set, "g: Gadget");
        assert_eq!(labels(&items), ["GadgetB", "GadgetA"], "{set}");
    }
}

/// A platform file is offered the import of a common class, and a common
/// file isn't offered a platform class.
#[test]
fn a_types_import_is_offered_where_its_source_set_is_read() {
    let views = Views::new(&[
        (
            "Lib.kt",
            "package lib\n\nclass Outer {\n    class WidgetShared\n}\n",
            COMMON,
        ),
        (
            "Jvm.kt",
            "package lib\n\nclass Host {\n    class WidgetNative\n}\n",
            JVM,
        ),
        ("Use.kt", "package q\n\nfun use(w: Widget) {}\n", COMMON),
    ]);
    let imports = |set| {
        let mut found: Vec<String> = views
            .complete("Use.kt", set, "w: Widget")
            .into_iter()
            .filter_map(|item| Some(item.import?.to_string()))
            .collect();
        found.sort();
        found
    };
    assert_eq!(imports(COMMON), ["lib.Outer.WidgetShared"]);
    assert_eq!(
        imports(JVM),
        ["lib.Host.WidgetNative", "lib.Outer.WidgetShared"]
    );
}

/// Go to declaration on an `actual` finds its `expect` from the view of the
/// source set that declares the `actual` and from one that refines it.
#[test]
fn an_actual_leads_to_its_expect_from_every_view() {
    let views = Views::new(&[
        ("Time.kt", "package p\n\nexpect fun now(): Long\n", COMMON),
        (
            "Time.threaded.kt",
            "package p\n\nactual fun now(): Long = 0L\n",
            THREADED,
        ),
    ]);
    let db = views.fixture.db();
    for set in [THREADED, JVM] {
        let file = views.view("Time.threaded.kt", set).0;
        let at = TextSize::try_from(file.content(db).find("now").unwrap()).unwrap();
        let found: Vec<FileId> = declaration(db, file, at)
            .iter()
            .map(|destination| match destination {
                Destination::Workspace(target) => target.file,
                Destination::Library(location) => panic!("{location:?}"),
            })
            .collect();
        assert_eq!(found, [views.view("Time.kt", COMMON).1], "{set}");
    }
}

/// A KDoc link leads to a declaration its file's source set sees: from a common
/// file the `expect`, not the `actual` of a target, though the file of the
/// `actual` comes first by name.
#[test]
fn a_common_kdoc_link_leads_to_the_expect() {
    let views = Views::new(&[
        (
            "Desktop.kt",
            "package p\n\nactual fun host(): String = \"jvm\"\n",
            JVM,
        ),
        (
            "Host.kt",
            "package p\n\nexpect fun host(): String\n",
            COMMON,
        ),
        (
            "Ask.kt",
            "package p\n\n/** Asks [host]. */\nfun ask(): String = host()\n",
            COMMON,
        ),
    ]);
    let db = views.fixture.db();
    let file = views.view("Ask.kt", COMMON).0;
    let (link, _) = document_links(db, &SyntaxDocument::File(file))[0];
    let Some(Destination::Workspace(target)) = document_link_destination(db, file, link) else {
        panic!("the link leads nowhere");
    };
    assert_eq!(target.file, views.view("Host.kt", COMMON).1);
}

/// Every view of a file holds the file's declarations: the name of one is the
/// same symbol in each, with the same references, highlights and rename, and
/// its moniker exports it.
#[test]
fn a_platform_view_finds_a_declaration_in_its_own_file() {
    let text = "package p\n\nclass Wheel {\n    val size: Int = 1\n    \
                fun spin(): Int = size\n}\n\n\
                fun turn(w: Wheel): Int = w.spin()\n";
    let user = "package p\n\nfun use(w: Wheel): Int = w.spin() + w.size + turn(w)\n";
    let views = Views::new(&[("Wheel.kt", text, COMMON), ("Use.kt", user, JVM)]);
    let db = views.fixture.db();
    for (name, own, all) in [
        ("Wheel", 2, 3),
        ("size", 2, 3),
        ("spin", 2, 3),
        ("turn", 1, 2),
    ] {
        let at = TextSize::try_from(text.find(name).unwrap()).unwrap();
        for set in [COMMON, THREADED, JVM] {
            let file = views.view("Wheel.kt", set).0;
            let symbol = symbol_at(db, file, at);
            let declared = symbol_at(db, views.view("Wheel.kt", COMMON).0, at);
            assert!(symbol.is_some() && symbol == declared, "{set}: {name}");
            let references = find_references(db, &symbol.unwrap(), true);
            assert_eq!(references.len(), all, "{set}: {name} {references:?}");
            let marked = highlights(db, &SyntaxDocument::File(file), at);
            assert_eq!(marked.len(), own, "{set}: {name} {marked:?}");
            let kind = moniker(db, file, at).map(|moniker| moniker.kind);
            assert_eq!(kind, Some(MonikerKind::Export), "{set}: {name}");
            let renamed = rename(db, file, at, "renamed").unwrap();
            let edits: usize = renamed.file_edits.iter().map(|f| f.edits.len()).sum();
            assert_eq!(edits, all, "{set}: {name} {renamed:?}");
        }
    }
}

/// A Java method is offered `@Override` in every view of its file, and the
/// edit is the same.
#[test]
fn a_shared_java_method_is_offered_override_in_every_view() {
    let text =
        "package p; interface I { void run(); } class A implements I { public void run() {} }";
    let views = Views::new(&[("A.java", text, COMMON)]);
    let db = views.fixture.db();
    let at = TextSize::try_from(text.rfind("run").unwrap()).unwrap();
    for set in [COMMON, THREADED, JVM] {
        let file = views.view("A.java", set).0;
        let rewrites = |kind| kind == ActionKind::Rewrite;
        let actions = code_actions(
            db,
            file,
            Some(TextRange::empty(at)),
            &[],
            &[],
            &rewrites,
            &vlie_formatter::imports::ImportLayout::default,
        );
        assert_eq!(actions.len(), 1, "{set}");
        let fix = compute_fix(db, file, &actions[0].data, &FormatOptions::default()).unwrap();
        let fixed = crate::transaction::apply(text, &fix.file_edits[0].edits);
        assert!(
            fixed.contains("@Override\npublic void run() {}"),
            "{set}: {fixed}"
        );
    }
}
