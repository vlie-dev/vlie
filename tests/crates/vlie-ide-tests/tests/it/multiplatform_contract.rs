// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Editor requests on a view of a shared Kotlin multiplatform file, whose
//! declarations the common source set's view names.

use std::collections::BTreeMap;

use rowan::{TextRange, TextSize};
use vlie_core::{Language, TargetPlatform};
use vlie_salsa::{Compilation, CompilationId, FileCompilations, FileId, SourceFile, TestDb};

use vlie_ide_completion::completion::{CompletionItem, completion};
use vlie_ide_decorations::lenses::{LensKind, code_lenses, lens_targets};
use vlie_ide_edit::formatting::FormatOptions;
use vlie_ide_navigation_targets::navigation_ext::declaration;
use vlie_ide_rename::rename::rename;
use vlie_ide_signature::signature_help;
use vlie_ide_symbol_queries::document::SyntaxDocument;
use vlie_ide_symbol_queries::implementation::implementation;
use vlie_ide_symbol_queries::moniker::{MonikerKind, moniker};
use vlie_ide_symbol_queries::references::find_references;
use {
    vlie_ide_code_actions::code_actions::{code_actions, compute_code_action},
    vlie_ide_edit::code_action_api::CodeActionKind,
};
use {
    vlie_ide_declaration_rendering::documentation_targets::document_link_destination,
    vlie_ide_navigation_targets::structure_links::document_links,
    vlie_ide_symbol_queries::structure::highlights,
};
use {
    vlie_ide_navigation_targets::navigation_ext::definition,
    vlie_ide_symbol_queries::navigation::{Destination, symbol_at},
};

const COMMON: &str = "common";
const THREADED: &str = "threaded";
const JVM: &str = "jvm";
const JS: &str = "js";
const UNRELATED: &str = "unrelated";

fn id(name: &str) -> CompilationId {
    CompilationId {
        module: "app".into(),
        name: name.into(),
    }
}

/// A workspace of source sets. Each of `files` is a path, its text and the
/// source set that owns it, and has a view in that set and in each one that
/// refines it.
struct Views {
    fixture: TestDb,
    views: BTreeMap<(String, &'static str), (SourceFile, FileId)>,
}

/// A source set and every source set it refines, which come before it.
type SourceSets = [(&'static str, &'static [&'static str])];

impl Views {
    /// A workspace where `jvm` refines `threaded`, which refines `common`.
    fn new(files: &[(&str, &str, &str)]) -> Self {
        let sets: &SourceSets = &[
            (COMMON, &[]),
            (THREADED, &[COMMON]),
            (JVM, &[COMMON, THREADED]),
        ];
        Self::with_sets(sets, files)
    }

    fn with_sets(sets: &SourceSets, files: &[(&str, &str, &str)]) -> Self {
        let mut fixture = TestDb::new();
        let mut views = BTreeMap::new();
        let mut by_file = BTreeMap::new();
        for (path, text, owner) in files {
            // The owner's view comes first, so it declares the file.
            for (set, refined) in sets {
                if set != owner && !refined.contains(owner) {
                    continue;
                }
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
        let compilations = sets.iter().map(|(set, refined)| {
            let target_platform = match *set {
                COMMON => TargetPlatform::Common,
                JS => TargetPlatform::Js,
                _ => TargetPlatform::Jvm,
            };
            let compilation = Compilation {
                target_platform,
                kmp_depends_on: refined.iter().map(|set| id(set)).collect(),
                ..Compilation::default()
            };
            (id(set), compilation)
        });
        let table = FileCompilations::new(fixture.db(), by_file, compilations.collect());
        fixture.db_mut().set_file_compilations(table);
        Self { fixture, views }
    }

    /// Where go to implementation leads from the first `marker` in `set`'s
    /// view of `path`: each target's file, the source set whose view it is,
    /// which for a declaration is the one that owns the file, and its name,
    /// sorted.
    fn implementations(&self, path: &str, set: &'static str, marker: &str) -> Vec<String> {
        let db = self.fixture.db();
        let file = self.view(path, set).0;
        let at = TextSize::try_from(file.content(db).find(marker).unwrap()).unwrap();
        let mut found: Vec<String> = implementation(db, file, at)
            .into_iter()
            .map(|target| {
                let source = db.lookup_file(target.file).unwrap();
                let name = &source.content(db)[target.focus_range];
                let path = self.views.iter().find(|(_, view)| view.1 == target.file);
                let (path, owner) = path.unwrap().0;
                format!("{path}@{owner}:{name}")
            })
            .collect();
        found.sort();
        found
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
            "package p\n\ntypealias Ticks = Long\nactual fun now(): Ticks = 0L\n",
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
        assert_eq!(
            views.implementations("Time.kt", set, "now"),
            ["Time.threaded.kt@threaded:now"],
            "{set}"
        );
    }
}

/// A callable signature uses the target of an actual typealias in both
/// navigation directions, including a view that further refines the actual.
#[test]
fn actual_typealias_callable_navigation() {
    let views = Views::new(&[
        (
            "Token.kt",
            "package p\nexpect class Token\nexpect fun use(x: Token): Token\n",
            COMMON,
        ),
        (
            "Token.threaded.kt",
            "package p\nclass Impl\nactual typealias Token = Impl\nactual fun use(x: Impl): Impl = x\n",
            THREADED,
        ),
    ]);
    let db = views.fixture.db();
    for set in [THREADED, JVM] {
        let file = views.view("Token.threaded.kt", set).0;
        let at = TextSize::try_from(file.content(db).find("use").unwrap()).unwrap();
        let [Destination::Workspace(target)] = &declaration(db, file, at)[..] else {
            panic!("expected one callable declaration");
        };
        assert_eq!(target.file, views.view("Token.kt", COMMON).1);
        assert_eq!(
            views.implementations("Token.kt", set, "use"),
            ["Token.threaded.kt@threaded:use"]
        );
    }
}

/// Go to declaration on an `actual val` of a primary constructor finds the
/// property of the `expect` class.
#[test]
fn an_actual_constructor_property_leads_to_its_expect() {
    let views = clock();
    let db = views.fixture.db();
    let file = views.view("Clock.js.kt", JS).0;
    let at = TextSize::try_from(file.content(db).find("zone").unwrap()).unwrap();
    let [Destination::Workspace(target)] = &declaration(db, file, at)[..] else {
        panic!("the property has one declaration");
    };
    let (common, common_id) = views.view("Clock.kt", COMMON);
    assert_eq!(target.file, common_id);
    assert_eq!(&common.content(db)[target.focus_range], "zone");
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
        let rewrites = |kind| kind == CodeActionKind::Rewrite;
        let actions: Vec<_> = code_actions(
            db,
            file,
            Some(TextRange::empty(at)),
            &[],
            &[],
            &rewrites,
            &vlie_formatter::imports::ImportLayout::default,
        )
        .into_iter()
        .filter(|action| action.id == "add-override")
        .collect();
        assert_eq!(actions.len(), 1, "{set}");
        let fix =
            compute_code_action(db, file, &actions[0].data, &FormatOptions::default()).unwrap();
        let fixed = vlie_ide_edit::transaction::apply(text, &fix.file_edits[0].edits);
        assert!(
            fixed.contains("@Override\npublic void run() {}"),
            "{set}: {fixed}"
        );
    }
}

/// `jvm` and `js` each refine `common`, and `unrelated` refines nothing.
const TARGETS: &SourceSets = &[
    (COMMON, &[]),
    (JVM, &[COMMON]),
    (JS, &[COMMON]),
    (UNRELATED, &[]),
];

/// A common `expect` function, class, property and members, with their
/// `actual`s on two targets, and the JVM's `actual`s again in a source set
/// that doesn't refine the common one.
fn clock() -> Views {
    let common = "package p\n\nexpect fun now(): Long\n\n\
                  expect fun now(offset: Int): Long\n\n\
                  expect val host: String\n\n\
                  expect class Clock {\n    val zone: String\n    fun tick(): Long\n}\n\n\
                  fun read(c: Clock): Long = now() + c.tick()\n";
    let jvm = "package p\n\nactual fun now(): Long = 1L\n\n\
               actual val host: String = \"jvm\"\n\n\
               actual class Clock {\n    actual val zone: String = \"\"\n    \
               actual fun tick(): Long = 1L\n}\n";
    let js = "package p\n\nactual fun now(): Long = 2L\n\n\
              actual val host: String = \"js\"\n\n\
              actual class Clock(actual val zone: String) {\n    \
              actual fun tick(): Long = 2L\n}\n";
    Views::with_sets(
        TARGETS,
        &[
            ("Clock.kt", common, COMMON),
            ("Clock.jvm.kt", jvm, JVM),
            ("Clock.js.kt", js, JS),
            ("Clock.unrelated.kt", jvm, UNRELATED),
        ],
    )
}

/// Go to implementation on an `expect` function, class, property or member
/// finds the `actual` of each target, from every view of the common file,
/// while go to definition stays on the `expect`.
#[test]
fn an_expect_leads_to_its_actual_on_every_target() {
    let views = clock();
    for set in [COMMON, JVM, JS] {
        for (marker, name) in [
            ("now", "now"),
            ("host", "host"),
            ("Clock", "Clock"),
            ("zone", "zone"),
            ("tick", "tick"),
        ] {
            assert_eq!(
                views.implementations("Clock.kt", set, marker),
                [
                    format!("Clock.js.kt@js:{name}"),
                    format!("Clock.jvm.kt@jvm:{name}")
                ],
                "{set}: {marker}"
            );
            let db = views.fixture.db();
            let file = views.view("Clock.kt", set).0;
            let at = TextSize::try_from(file.content(db).find(marker).unwrap()).unwrap();
            let [Destination::Workspace(target)] = &definition(db, file, at)[..] else {
                panic!("{set}: {marker} has one definition");
            };
            let common = views.view("Clock.kt", COMMON).1;
            assert_eq!(target.file, common, "{set}: {marker}");
        }
    }
}

/// An `expect` overload no `actual` matches leads nowhere, as an `actual`
/// does, and a reference in common code leads where the declaration does.
#[test]
fn only_a_matching_actual_implements_an_expect() {
    let views = clock();
    let none: [&str; 0] = [];
    assert_eq!(
        views.implementations("Clock.kt", COMMON, "now(offset"),
        none
    );
    assert_eq!(views.implementations("Clock.jvm.kt", JVM, "now"), none);
    for (marker, name) in [("now() +", "now"), ("tick()\n", "tick")] {
        assert_eq!(
            views.implementations("Clock.kt", COMMON, marker),
            [
                format!("Clock.js.kt@js:{name}"),
                format!("Clock.jvm.kt@jvm:{name}")
            ],
        );
    }
}

/// An `actual` of an intermediate source set and an `actual typealias`
/// implement an `expect`, beside the subtypes of an `expect` interface.
#[test]
fn an_expect_type_leads_to_its_actuals_and_subtypes() {
    let views = Views::new(&[
        (
            "Shape.kt",
            "package p\n\nexpect interface Shape\n\nexpect class Text\n\n\
             class Square : Shape\n",
            COMMON,
        ),
        (
            "Shape.threaded.kt",
            "package p\n\nactual interface Shape\n\nactual typealias Text = String\n",
            THREADED,
        ),
    ]);
    assert_eq!(
        views.implementations("Shape.kt", COMMON, "Shape"),
        ["Shape.kt@common:Square", "Shape.threaded.kt@threaded:Shape"],
    );
    assert_eq!(
        views.implementations("Shape.kt", COMMON, "Text"),
        ["Shape.threaded.kt@threaded:Text"],
    );
}

/// An `expect` that may be overridden shows an implementations lens that
/// counts its `actual`s.
#[test]
fn an_open_expects_lens_counts_its_actuals() {
    let views = Views::with_sets(
        TARGETS,
        &[
            ("Base.kt", "package p\n\nexpect open class Base\n", COMMON),
            ("Base.jvm.kt", "package p\n\nactual open class Base\n", JVM),
            ("Base.js.kt", "package p\n\nactual open class Base\n", JS),
        ],
    );
    let db = views.fixture.db();
    let counts: Vec<usize> = code_lenses(db, views.view("Base.kt", COMMON).0)
        .into_iter()
        .filter(|lens| lens.kind == LensKind::Implementations)
        .map(|lens| lens_targets(db, &lens.symbol, lens.kind).len())
        .collect();
    assert_eq!(counts, [2]);
}

#[test]
fn a_type_alias_has_one_identity_in_refining_views() {
    let views = Views::with_sets(
        &[(JVM, &[COMMON]), (COMMON, &[])],
        &[
            (
                "Shared.kt",
                "package p\nprivate typealias Hidden = Int\ntypealias Side = Int\nval n: Hidden = 1\n",
                COMMON,
            ),
            ("Use.kt", "package p\nval side: Side = 1\n", JVM),
        ],
    );
    let db = views.fixture.db();
    for (path, name) in [("Shared.kt", "Hidden"), ("Use.kt", "Side")] {
        let file = views.view(path, JVM).0;
        let at = TextSize::try_from(file.content(db).rfind(name).unwrap()).unwrap();
        let symbol = symbol_at(db, file, at).unwrap();
        let vlie_hir_queries::DefKind::TypeAlias(vlie_declaration_index::TypeAliasLoc::Source {
            file,
            ..
        }) = symbol
        else {
            panic!("expected source alias");
        };
        assert_eq!(file, views.view("Shared.kt", COMMON).1);
        let target = vlie_ide_navigation_targets::target::canonical_target(db, symbol).unwrap();
        assert!(
            vlie_ide_navigation_targets::target::resolve_target(db, &target).ok() == Some(symbol)
        );
    }
}

#[test]
fn expect_actual_navigation_deduplicates_shared_source_set_views() {
    // `Time.threaded.kt` is shared across `threaded` and `jvm` compilations,
    // and `Time.kt` across `common`, `threaded`, and `jvm`; both `implementation`
    // and `declaration` must emit each physical target once.
    let views = Views::new(&[
        ("Time.kt", "package p\n\nexpect fun now(): Long\n", COMMON),
        (
            "Time.threaded.kt",
            "package p\n\nactual fun now(): Long = 0L\n",
            THREADED,
        ),
    ]);
    let db = views.fixture.db();
    let expect_file = views.view("Time.kt", COMMON).0;
    let expect_at = TextSize::try_from(expect_file.content(db).find("now").unwrap()).unwrap();
    let impls = vlie_ide_symbol_queries::implementation::implementation(db, expect_file, expect_at);
    assert_eq!(impls.len(), 1, "{impls:?}");

    let actual_file = views.view("Time.threaded.kt", JVM).0;
    let actual_at = TextSize::try_from(actual_file.content(db).find("now").unwrap()).unwrap();
    let decls = declaration(db, actual_file, actual_at);
    assert_eq!(decls.len(), 1, "{decls:?}");
}
