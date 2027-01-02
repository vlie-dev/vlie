// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The top-level functions, properties and typealiases of Kotlin source.

use vlie_declaration_index::source_package_members;
use vlie_declaration_types::TypeAliasLoc;
use vlie_item_tree::item_tree::Visibility;
use vlie_item_tree::module_units::symbol_units;
use vlie_salsa::VlieDatabase;
use vlie_workspace_type_index::{
    SourceCallable, SourceTopLevel, source_callables_in, source_callables_named,
    source_callables_without_receiver, source_declares_top_level_under, source_members_in_unit,
    source_package_aliases,
};

use super::{Workspace, origin};

/// A declaration as `file:index`, and `=` after it for a typealias.
fn short(callable: &SourceCallable<'_>) -> String {
    match callable {
        SourceCallable::Member(m) => format!("{}:{}", m.file.index(), m.item_index),
        SourceCallable::TypeAlias(a) => format!("{}:{}=", a.file.index(), a.item_index),
    }
}

fn named(db: &VlieDatabase, name: &str) -> Vec<String> {
    source_callables_named(db, name).iter().map(short).collect()
}

fn aliases(db: &VlieDatabase, package: &str, name: &str) -> Vec<u32> {
    source_package_aliases(db, package, name)
        .map(|alias| alias.file.index())
        .collect()
}

/// The positions of the files whose `package.name` the file at `from` sees.
fn members(workspace: &Workspace, from: usize, package: &str, name: &str) -> Vec<u32> {
    source_package_members(workspace.db.db(), workspace.file(from), package, name)
        .iter()
        .map(|member| member.file.index())
        .collect()
}

/// Each declaration records what it is, its visibility, and its position
/// among all top-level items of its file, classes counted.
#[test]
fn a_declaration_records_its_kind_place_and_visibility() {
    let mut workspace = Workspace::of(&[(
        "",
        "a.kt",
        "package p\nclass C\nfun plain() {}\ninternal fun Int.extended() {}\n\
         private val value = 1\nvar Int.extendedValue: Int\n  get() = 1\n  set(v) {}\n\
         internal typealias Alias = C\n",
    )]);
    workspace.seal();
    let db = workspace.db.db();
    let member = |name: &str| -> SourceTopLevel<'_> {
        match source_callables_named(db, name)[..] {
            [SourceCallable::Member(member)] => member,
            ref other => panic!("{name}: {other:?}"),
        }
    };
    for (name, index, is_function, is_extension, visibility) in [
        ("plain", 1, true, false, Visibility::Public),
        ("extended", 2, true, true, Visibility::Internal),
        ("value", 3, false, false, Visibility::Private),
        ("extendedValue", 4, false, true, Visibility::Public),
    ] {
        let found = member(name);
        let facts = (
            found.item_index,
            found.is_function,
            found.is_extension,
            found.visibility,
        );
        assert_eq!(
            facts,
            (index, is_function, is_extension, visibility),
            "{name}"
        );
        assert_eq!(origin(db, found.facade), (0, "p.AKt".into()));
        assert_eq!(found.package.text(db), "p");
    }
    let [SourceCallable::TypeAlias(alias)] = source_callables_named(db, "Alias")[..] else {
        panic!("one alias");
    };
    assert_eq!(alias.visibility, Visibility::Internal);
    assert_eq!(alias.package.text(db), "p");
    let loc = TypeAliasLoc::Source {
        file: workspace.file(0),
        item_index: 5,
    };
    assert_eq!(alias.loc(), loc);
    for name in ["C", "extende", "extendedValu", "value2", ""] {
        assert!(named(db, name).is_empty(), "{name:?}");
    }
}

/// The modules come as the workspace lists them, and a module's functions
/// and properties, by facade class, before its typealiases.
#[test]
fn a_name_is_found_module_by_module() {
    let mut workspace = Workspace::of(&[
        ("z", "z/M.kt", "package p\ntypealias x = Int\nfun x() {}"),
        ("a", "a/A.kt", "package q\nval x = 1"),
        (
            "z",
            "z/B.kt",
            "package p\nfun x(a: Int) {}\nfun x(a: Long) {}",
        ),
        ("a", "a/J.java", "package p; class J { void x() {} }"),
    ]);
    workspace.seal();
    let db = workspace.db.db();
    assert_eq!(named(db, "x"), ["2:0", "2:1", "0:1", "0:0=", "1:0"]);
    assert!(source_callables_named(Workspace::default().db.db(), "x").is_empty());
}

/// Nothing outside a script sees what it declares, so only the lookup that
/// resolves its own names finds its typealias, and none its functions.
#[test]
fn a_scripts_declarations_are_its_own() {
    let mut workspace = Workspace::of(&[
        ("", "S.kts", "typealias Row = Int\nfun run() {}"),
        ("", "K.kt", "typealias Row = Long"),
    ]);
    workspace.seal();
    let db = workspace.db.db();
    assert_eq!(aliases(db, "", "Row"), [0, 1]);
    assert_eq!(named(db, "Row"), ["1:0="]);
    assert!(named(db, "run").is_empty());
    let all = source_callables_without_receiver(db, &|_| true);
    assert_eq!(all.len(), 1);
}

/// A shared file's members are its declaring view's. Each view keeps the
/// typealias, which a lookup picks by the reader's compilation, while a list
/// of everything importable shows it once.
#[test]
fn a_shared_file_declares_its_members_once() {
    let text = "package p\nfun f() {}\ntypealias T = Int";
    let mut workspace = Workspace::of(&[
        ("m/jvmMain", "common/S.kt", text),
        ("m/commonMain", "common/S.kt", text),
    ]);
    workspace.refine("m/jvmMain", "m/commonMain");
    workspace.seal();
    let db = workspace.db.db();
    assert_eq!(named(db, "f"), ["1:0"]);
    assert_eq!(named(db, "T"), ["1:1="]);
    assert_eq!(aliases(db, "p", "T"), [0, 1]);
    assert_eq!(source_callables_in(db, "p").len(), 1);
}

/// A reader gets the declarations of the exact package its compilation
/// sees, by facade class and then by file.
#[test]
fn package_members_are_those_the_reader_sees() {
    let mut workspace = Workspace::of(&[
        ("m/main", "main/Z.kt", "package p\nfun f() {}"),
        (
            "m/test",
            "test/A.kt",
            "package p\nfun f(a: Int) {}\nfun only() {}",
        ),
        ("lib/main", "lib/M.kt", "package p\nfun f(a: Long) {}"),
        ("far/main", "far/A.kt", "package p\nfun f(a: Char) {}"),
        ("m/main", "main/Q.kt", "package p.q\nfun f(a: Byte) {}"),
    ]);
    let test = workspace.table.get_mut(&super::id("m/test")).unwrap();
    test.depends_on = vec![super::id("m/main")];
    for (module, on) in [("m", &["lib"][..]), ("lib", &[]), ("far", &[])] {
        let on = on.iter().copied().map(Into::into).collect();
        workspace.edges.insert(module.into(), on);
    }
    for module in ["m/main", "m/test"] {
        let compilation = workspace.table.get_mut(&super::id(module)).unwrap();
        compilation.depends_on.push(super::id("lib/main"));
    }
    workspace.seal();
    assert_eq!(members(&workspace, 0, "p", "f"), [2, 0]);
    assert_eq!(members(&workspace, 1, "p", "f"), [1, 2, 0]);
    assert_eq!(members(&workspace, 3, "p", "f"), [3]);
    assert_eq!(members(&workspace, 0, "p.q", "f"), [4]);
    for (package, name) in [("p", "only"), ("p", "g"), ("", "f"), ("gone", "f")] {
        assert!(members(&workspace, 0, package, name).is_empty());
    }
}

/// The parts of one multi-file class come in path order, whatever order the
/// workspace lists them in.
#[test]
fn the_parts_of_a_class_give_their_members_in_path_order() {
    let part = |n: u32| {
        format!("@file:JvmMultifileClass\n@file:JvmName(\"Api\")\npackage p\nfun f(a: T{n}) {{}}")
    };
    let texts = [0, 1, 2].map(part);
    for order in [[0, 1, 2], [2, 0, 1], [1, 2, 0]] {
        let paths = order.map(|n| format!("src/part{n}.kt"));
        let files: Vec<_> = order
            .iter()
            .zip(&paths)
            .map(|(&n, path)| ("", path.as_str(), texts[n].as_str()))
            .collect();
        let mut workspace = Workspace::of(&files);
        workspace.seal();
        let found: Vec<usize> = members(&workspace, 0, "p", "f")
            .into_iter()
            .map(|file| order[file as usize])
            .collect();
        assert_eq!(found, [0, 1, 2], "{order:?}");
    }
}

/// A package's whole list names each function and property by name, and not
/// those of a subpackage or the typealiases.
#[test]
fn a_package_lists_its_functions_and_properties() {
    let mut workspace = Workspace::of(&[
        (
            "a",
            "a/A.kt",
            "package p\nfun z() {}\nval b = 1\ntypealias T = Int",
        ),
        ("a", "a/B.kt", "package p.q\nfun c() {}"),
        ("b", "b/A.kt", "package p\nfun Int.a() {}"),
    ]);
    workspace.seal();
    let db = workspace.db.db();
    let names = |package| -> Vec<&str> {
        source_callables_in(db, package)
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    };
    assert_eq!(names("p"), ["b", "z", "a"]);
    assert_eq!(names("p.q"), ["c"]);
    assert!(names("").is_empty());

    let units = symbol_units(db);
    let held = units.iter().map(|unit| {
        let members = source_members_in_unit(db, *unit);
        members.iter().map(|(name, _)| &**name).collect()
    });
    let held: Vec<Vec<&str>> = held.collect();
    assert_eq!(held, [vec!["b", "c", "z"], vec!["a"]]);
}

/// Completion asks for what a name alone can call: no extension, and only
/// what its filter accepts.
#[test]
fn declarations_without_a_receiver_are_filtered_by_name() {
    let mut workspace = Workspace::of(&[
        (
            "a",
            "a/A.kt",
            "package p\nfun size() {}\nval side = 1\nfun Int.sized() {}\n\
             val Int.sides: Int get() = 1\ntypealias Sizes = Int\nfun other() {}",
        ),
        ("b", "b/A.kt", "package q\ntypealias sizes = Int"),
    ]);
    workspace.seal();
    let db = workspace.db.db();
    let found = |keep: &dyn Fn(&str) -> bool| -> Vec<(&str, String)> {
        source_callables_without_receiver(db, keep)
            .iter()
            .map(|(name, callable)| (*name, short(callable)))
            .collect()
    };
    let expected = [
        ("side", "0:1"),
        ("size", "0:0"),
        ("Sizes", "0:4="),
        ("sizes", "1:0="),
    ];
    let expected = expected.map(|(name, at)| (name, at.to_owned()));
    assert_eq!(
        found(&|name| name.to_lowercase().starts_with("si")),
        expected
    );
    assert!(found(&|_| false).is_empty());
}

/// A package exists for Kotlin when something at the top level of it or of
/// a subpackage is declared, by whole segments.
#[test]
fn a_top_level_declaration_makes_its_packages() {
    let mut workspace = Workspace::of(&[
        ("", "A.kt", "package one.two.three\nfun f() {}"),
        ("", "B.kt", "package alias.only\ntypealias T = Int"),
        ("", "C.kt", "package classes\nclass C"),
    ]);
    workspace.seal();
    let db = workspace.db.db();
    for (package, declares) in [
        ("one", true),
        ("one.two", true),
        ("one.two.three", true),
        ("one.two.three.f", false),
        ("one.tw", false),
        ("on", false),
        ("two", false),
        ("alias", true),
        ("alias.only", true),
        ("classes", false),
        ("zzz", false),
    ] {
        assert_eq!(
            source_declares_top_level_under(db, package),
            declares,
            "{package}"
        );
    }
}

/// A body or an import is no part of the tables: an edit to one reads the
/// file again and builds no table. A declaration builds only its own
/// module's, and the list of packages where the table changed.
#[test]
fn an_edit_rebuilds_the_tables_its_declarations_are_in() {
    let mut workspace = Workspace::of(&[
        ("a", "a/A.kt", "package p\nfun f() = 1"),
        ("b", "b/B.kt", "package p\nfun f(a: Int) = 1"),
    ]);
    workspace.seal();
    assert_eq!(members(&workspace, 0, "p", "f"), [0, 1]);
    let queries = ["file_top_levels", "unit_top_levels", "package_units"];
    for (text, runs, count) in [
        ("package p\nimport q.*\nfun f() = 2", [1, 0, 0], 2),
        ("package p\nfun f(): Long = 3\nclass C", [1, 1, 0], 2),
        ("package p\nfun f() = 2\nfun g() = 2", [1, 1, 1], 2),
        ("package q\nfun f() = 2", [1, 1, 1], 1),
        ("package p\nfun f() = 2\ntypealias T = Int", [1, 1, 1], 2),
        // What the alias stands for is for its readers to resolve.
        ("package p\nfun f() = 2\ntypealias T = Long", [1, 0, 0], 2),
    ] {
        workspace.edit(0, text);
        let found = workspace.executed(queries, |db| {
            let members = source_package_members(db, workspace.file(1), "p", "f");
            assert_eq!(members.len(), count, "{text}");
        });
        assert_eq!(found, runs, "{text}");
    }
}

/// A fulfilled function keeps its expect signature and default arguments,
/// and a property keeps the actual implementation in a platform scope.
/// A separate overload and a nonmatching actual are independent declarations.
#[test]
fn actual_top_level_members_share_their_expect_identity() {
    let mut workspace = Workspace::of(&[
        (
            "lib/commonMain",
            "common/Builder.kt",
            "package p\nclass Builder\nexpect fun launch(build: Builder.() -> Unit)\n\
             expect fun launch(times: Int = 1): Int\nexpect var current: Int\n\
             expect fun Builder.move(distance: Int): Int\nexpect fun mismatch(n: Int): Int",
        ),
        (
            "lib/jvmMain",
            "jvm/Builder.kt",
            "package p\nactual fun launch(build: Builder.() -> Unit) {}\n\
             actual fun launch(times: Int): Int = times\nfun launch(name: String) {}\n\
             actual var current: Int = 1\nactual fun Builder.move(distance: Int): Int = distance\n\
             actual fun mismatch(n: String): Int = n.length",
        ),
        (
            "lib/nativeMain",
            "native/Builder.kt",
            "package p\nactual fun launch(build: Builder.() -> Unit) {}",
        ),
        ("client/main", "client/Use.kt", "package client"),
    ]);
    workspace.refine("lib/jvmMain", "lib/commonMain");
    workspace.refine("lib/nativeMain", "lib/commonMain");
    workspace
        .table
        .get_mut(&super::id("client/main"))
        .unwrap()
        .depends_on = vec![super::id("lib/jvmMain")];
    workspace.edges.insert("client".into(), vec!["lib".into()]);
    workspace.edges.insert("lib".into(), vec![]);
    workspace.seal();
    assert_eq!(members(&workspace, 0, "p", "launch"), [0, 0]);
    assert_eq!(members(&workspace, 0, "p", "current"), [0]);
    for from in [1, 3] {
        assert_eq!(members(&workspace, from, "p", "launch"), [0, 0, 1]);
        assert_eq!(members(&workspace, from, "p", "current"), [1]);
        assert_eq!(members(&workspace, from, "p", "move"), [0]);
        assert_eq!(members(&workspace, from, "p", "mismatch"), [0, 1]);
    }
}

#[test]
fn actual_top_level_aliases_share_expect_identity() {
    let mut workspace = Workspace::of(&[
        (
            "lib/commonMain",
            "common/Calls.kt",
            "package p\nimport p.CommonCount as Shared\n\
             typealias CommonCount = Int\nexpect fun launch(n: Int): Int\n\
             expect fun String.move(): Int\nexpect fun result(): List<Int>\n\
             expect fun <T> wrap(n: List<T>): List<T>\nexpect var quantity: Int\n\
             expect fun mismatch(n: Shared): Int",
        ),
        (
            "lib/jvmMain",
            "jvm/Calls.kt",
            "package p\nimport p.MismatchedText as Shared\n\
             typealias Count = Int\ntypealias Text = String\ntypealias MismatchedText = String\ntypealias Items<T> = List<T>\n\
             actual fun launch(n: Count): Int = n\nfun launch(n: String): String = n\n\
             actual fun Text.move(): Int = length\nactual fun result(): Items<Count> = emptyList()\n\
             actual fun <T> wrap(n: Items<T>): Items<T> = n\nactual var quantity: Count = 1\n\
             actual fun mismatch(n: Shared): Int = n.length",
        ),
        ("client/main", "client/Use.kt", "package client"),
    ]);
    workspace.refine("lib/jvmMain", "lib/commonMain");
    workspace
        .table
        .get_mut(&super::id("client/main"))
        .unwrap()
        .depends_on = vec![super::id("lib/jvmMain")];
    workspace.edges.insert("client".into(), vec!["lib".into()]);
    workspace.edges.insert("lib".into(), vec![]);
    workspace.seal();
    for from in [1, 2] {
        assert_eq!(members(&workspace, from, "p", "launch"), [0, 1]);
        for name in ["move", "result", "wrap"] {
            assert_eq!(members(&workspace, from, "p", name), [0], "{name}");
        }
        assert_eq!(members(&workspace, from, "p", "quantity"), [1]);
        assert_eq!(members(&workspace, from, "p", "mismatch"), [0, 1]);
    }
}

#[test]
fn actual_typealias_classifiers_share_callable_identity() {
    let mut workspace = Workspace::of(&[
        (
            "lib/commonMain",
            "common/Calls.kt",
            "package p\nexpect class Token\nexpect class Box<T>\n\
             expect fun use(x: Token): Unit\nexpect fun create(x: Token): Token\n\
             expect fun <T> Box<T>.wrap(x: List<Token>): Box<T>\n\
             expect var current: Token",
        ),
        (
            "lib/jvmMain",
            "jvm/Calls.kt",
            "package p\nclass Impl\nclass BoxImpl<T>\n\
             actual typealias Token = Impl\nactual typealias Box<T> = BoxImpl<T>\n\
             actual fun use(x: Impl): Unit {}\nfun use(x: String): Unit {}\n\
             actual fun create(x: Impl): Impl = x\n\
             actual fun <T> BoxImpl<T>.wrap(x: List<Impl>): BoxImpl<T> = this\n\
             actual var current: Impl = Impl()",
        ),
        ("client/main", "client/Use.kt", "package client"),
    ]);
    workspace.refine("lib/jvmMain", "lib/commonMain");
    workspace
        .table
        .get_mut(&super::id("client/main"))
        .unwrap()
        .depends_on = vec![super::id("lib/jvmMain")];
    workspace.edges.insert("client".into(), vec!["lib".into()]);
    workspace.edges.insert("lib".into(), vec![]);
    workspace.seal();
    assert_eq!(members(&workspace, 0, "p", "use"), [0]);
    for from in [1, 2] {
        assert_eq!(members(&workspace, from, "p", "use"), [0, 1]);
        assert_eq!(members(&workspace, from, "p", "create"), [0]);
        assert_eq!(members(&workspace, from, "p", "wrap"), [0]);
        assert_eq!(members(&workspace, from, "p", "current"), [1]);
    }
}
