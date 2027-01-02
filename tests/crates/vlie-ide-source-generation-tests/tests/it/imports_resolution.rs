// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Direct unit tests of `vlie_ide_source_generation::imports::resolution`.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_ide_source_generation::imports::resolution::{
    Decl, Supplier, declarations, looked_up_names, map_of, root_of, same_meaning,
    unqualified_identifiers, used_names,
};
use vlie_ide_source_generation::imports::{ImportBlock, ImportGroup};
use vlie_name_resolution::Namespace;
use vlie_salsa::{SourceFile, TestDb};

fn java_workspace(others: &[&str], main: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    for text in others {
        db.add_java(text);
    }
    let file = db.add_java(main).0;
    db.seal_workspace();
    (db, file)
}

fn names_set(items: &[&str]) -> FxHashSet<SmolStr> {
    items.iter().copied().map(SmolStr::new).collect()
}

const LIB_FILES: &[&str] = &[
    "package lib; public class Alpha {}",
    "package lib; public class Beta {}",
    "package lib; public class MathOps { public static final int PI = 3; public static int add(int a, int b) { return a + b; } public static class Nested {} }",
    "package other; public class Alpha {}",
    "package other; public class MathOps { public static final int PI = 4; }",
];

#[test]
fn decl_qualifier_simple_and_is_on_demand_cover_all_groups() {
    let single = Decl::new(ImportGroup::Type, "java.util.List");
    assert_eq!(single.group, ImportGroup::Type);
    assert_eq!(single.qualifier(), "java.util");
    assert_eq!(single.simple(), "List");
    assert!(!single.is_on_demand());

    let star = Decl::new(ImportGroup::Type, "java.util.*");
    assert_eq!(star.qualifier(), "java.util");
    assert_eq!(star.simple(), "*");
    assert!(star.is_on_demand());

    let static_single = Decl::new(ImportGroup::Static, "java.lang.Math.max");
    assert_eq!(static_single.group, ImportGroup::Static);
    assert_eq!(static_single.qualifier(), "java.lang.Math");
    assert_eq!(static_single.simple(), "max");
    assert!(!static_single.is_on_demand());

    let static_star = Decl::new(ImportGroup::Static, "java.lang.Math.*");
    assert_eq!(static_star.qualifier(), "java.lang.Math");
    assert_eq!(static_star.simple(), "*");
    assert!(static_star.is_on_demand());

    let module = Decl::new(ImportGroup::Module, "java.base");
    assert_eq!(module.group, ImportGroup::Module);
    assert_eq!(module.qualifier(), "java");
    assert_eq!(module.simple(), "base");
    assert!(!module.is_on_demand());

    let bare = Decl::new(ImportGroup::Type, "TopLevel");
    assert_eq!(bare.qualifier(), "");
    assert_eq!(bare.simple(), "TopLevel");
    assert!(!bare.is_on_demand());
}

#[test]
fn declarations_extracts_every_import_in_source_order() {
    let main = "package p;\n\
                import module java.base;\n\
                import lib.Alpha;\n\
                import lib.*;\n\
                import static lib.MathOps.PI;\n\
                import static lib.MathOps.*;\n\
                class C {}\n";
    let (db, file) = java_workspace(LIB_FILES, main);
    let block = ImportBlock::of(db.db(), file);
    assert_eq!(
        declarations(&block),
        vec![
            Decl::new(ImportGroup::Module, "java.base"),
            Decl::new(ImportGroup::Type, "lib.Alpha"),
            Decl::new(ImportGroup::Type, "lib.*"),
            Decl::new(ImportGroup::Static, "lib.MathOps.PI"),
            Decl::new(ImportGroup::Static, "lib.MathOps.*"),
        ]
    );
}

#[test]
fn map_of_and_same_meaning_compare_type_and_value_namespaces() {
    let main = "package p;\nclass C { Alpha a; int x = PI; }\n";
    let (db, file) = java_workspace(LIB_FILES, main);

    let single_lib = map_of(db.db(), file, &[Decl::new(ImportGroup::Type, "lib.Alpha")]);
    let star_lib = map_of(db.db(), file, &[Decl::new(ImportGroup::Type, "lib.*")]);
    let single_other = map_of(
        db.db(),
        file,
        &[Decl::new(ImportGroup::Type, "other.Alpha")],
    );
    let empty_map = map_of(db.db(), file, &[]);

    // `Alpha` means the same under `lib.Alpha` and `lib.*`.
    assert!(same_meaning(
        db.db(),
        &names_set(&["Alpha"]),
        &single_lib,
        &star_lib
    ));
    // `Alpha` changes meaning between `lib.Alpha` and `other.Alpha`.
    assert!(!same_meaning(
        db.db(),
        &names_set(&["Alpha"]),
        &single_lib,
        &single_other
    ));
    // Empty name set always has the same meaning.
    assert!(same_meaning(
        db.db(),
        &names_set(&[]),
        &single_lib,
        &empty_map
    ));

    // Value namespace: static `PI` from `lib.MathOps` vs `other.MathOps`.
    let static_lib_single = map_of(
        db.db(),
        file,
        &[Decl::new(ImportGroup::Static, "lib.MathOps.PI")],
    );
    let static_lib_star = map_of(
        db.db(),
        file,
        &[Decl::new(ImportGroup::Static, "lib.MathOps.*")],
    );
    let static_other_single = map_of(
        db.db(),
        file,
        &[Decl::new(ImportGroup::Static, "other.MathOps.PI")],
    );
    assert!(same_meaning(
        db.db(),
        &names_set(&["PI"]),
        &static_lib_single,
        &static_lib_star
    ));
    assert!(!same_meaning(
        db.db(),
        &names_set(&["PI"]),
        &static_lib_single,
        &static_other_single
    ));
    assert!(!same_meaning(
        db.db(),
        &names_set(&["PI"]),
        &static_lib_single,
        &empty_map
    ));
}

#[test]
fn map_of_handles_module_declarations_without_error() {
    let main = "package p;\nclass C {}\n";
    let (db, file) = java_workspace(LIB_FILES, main);
    let with_mod = map_of(
        db.db(),
        file,
        &[
            Decl::new(ImportGroup::Module, "java.base"),
            Decl::new(ImportGroup::Type, "lib.Alpha"),
        ],
    );
    let without_mod = map_of(db.db(), file, &[Decl::new(ImportGroup::Type, "lib.Alpha")]);
    assert!(same_meaning(
        db.db(),
        &names_set(&["Alpha"]),
        &with_mod,
        &without_mod
    ));
}

#[test]
fn supplier_package_star_checks_existence_candidates_and_supplies() {
    let main = "package p;\nimport lib.*;\nclass C { Alpha a; Beta b; }\n";
    let (db, file) = java_workspace(LIB_FILES, main);

    // Existing package star import returns Some.
    let lib_star = Decl::new(ImportGroup::Type, "lib.*");
    let supplier = Supplier::new(db.db(), file, &lib_star).expect("lib.* supplier");
    assert!(
        !supplier
            .candidates(db.db(), "Alpha", Namespace::Type)
            .is_empty()
    );
    assert!(
        supplier
            .candidates(db.db(), "Missing", Namespace::Type)
            .is_empty()
    );
    assert!(
        supplier
            .candidates(db.db(), "Alpha", Namespace::Value)
            .is_empty()
    );

    let full = map_of(db.db(), file, std::slice::from_ref(&lib_star));
    assert!(supplier.supplies(db.db(), &full, "Alpha"));
    assert!(supplier.supplies(db.db(), &full, "Beta"));
    assert!(!supplier.supplies(db.db(), &full, "Missing"));

    // Explicit import of `other.Alpha` overrides `lib.*` for `Alpha`.
    let overridden = map_of(
        db.db(),
        file,
        &[lib_star, Decl::new(ImportGroup::Type, "other.Alpha")],
    );
    assert!(!supplier.supplies(db.db(), &overridden, "Alpha"));
    assert!(supplier.supplies(db.db(), &overridden, "Beta"));

    // Nonexistent package star returns None.
    let missing_star = Decl::new(ImportGroup::Type, "nonexistent.*");
    assert!(Supplier::new(db.db(), file, &missing_star).is_none());

    // Non-on-demand single import has no star entry -> None.
    let single = Decl::new(ImportGroup::Type, "lib.Alpha");
    assert!(Supplier::new(db.db(), file, &single).is_none());
}

#[test]
fn supplier_does_not_claim_names_already_in_same_package() {
    let others = [
        "package lib; public class Shared {}",
        "package p; public class Shared {}",
    ];
    let main = "package p;\nimport lib.*;\nclass C { Shared s; }\n";
    let (db, file) = java_workspace(&others, main);
    let decl = Decl::new(ImportGroup::Type, "lib.*");
    let supplier = Supplier::new(db.db(), file, &decl).expect("lib.* supplier");
    let full = map_of(db.db(), file, &[decl]);
    // Same-package `p.Shared` answers without any import, so `lib.*` does not
    // supply `Shared`.
    assert!(!supplier.supplies(db.db(), &full, "Shared"));
}

#[test]
fn supplier_static_star_supplies_static_members_and_nested_types() {
    let main =
        "package p;\nimport static lib.MathOps.*;\nclass C { int x = PI + add(1, 2); Nested n; }\n";
    let (db, file) = java_workspace(LIB_FILES, main);
    let decl = Decl::new(ImportGroup::Static, "lib.MathOps.*");
    let supplier = Supplier::new(db.db(), file, &decl).expect("static star supplier");

    assert!(
        !supplier
            .candidates(db.db(), "PI", Namespace::Value)
            .is_empty()
    );
    assert!(
        !supplier
            .candidates(db.db(), "add", Namespace::Value)
            .is_empty()
    );
    assert!(
        !supplier
            .candidates(db.db(), "Nested", Namespace::Type)
            .is_empty()
    );
    assert!(
        supplier
            .candidates(db.db(), "absent", Namespace::Value)
            .is_empty()
    );

    let full = map_of(db.db(), file, &[decl]);
    assert!(supplier.supplies(db.db(), &full, "PI"));
    assert!(supplier.supplies(db.db(), &full, "add"));
    assert!(supplier.supplies(db.db(), &full, "Nested"));
    assert!(!supplier.supplies(db.db(), &full, "absent"));

    // Static star of a nonexistent type returns None.
    let missing_static = Decl::new(ImportGroup::Static, "nope.Missing.*");
    assert!(Supplier::new(db.db(), file, &missing_static).is_none());
}

#[test]
fn unqualified_identifiers_skips_package_imports_and_qualified_names_but_keeps_package_annotations()
{
    let main = "@PkgAnno(Val.CONST)\n\
                package com.example;\n\
                import lib.Alpha;\n\
                import module java.base;\n\
                class C {\n\
                    void run() {\n\
                        Alpha a = qual.Target.make();\n\
                        Runnable r = RefOwner::methodRef;\n\
                    }\n\
                }\n";
    let (db, file) = java_workspace(LIB_FILES, main);
    let root = root_of(db.db(), file);
    let idents: Vec<String> = unqualified_identifiers(&root)
        .map(|tok| tok.text().to_owned())
        .collect();

    // Included: package annotation, class/method/local names, qualifier heads,
    // and LHS of `::`.
    for expected in [
        "PkgAnno", "Val", "C", "run", "Alpha", "a", "qual", "Runnable", "r", "RefOwner",
    ] {
        assert!(
            idents.iter().any(|id| id == expected),
            "missing {expected} in {idents:?}"
        );
    }
    // Excluded: package name segments, import paths, RHS of `.`, RHS of `::`.
    for excluded in [
        "com",
        "example",
        "lib",
        "java",
        "base",
        "CONST",
        "Target",
        "make",
        "methodRef",
    ] {
        assert!(
            !idents.iter().any(|id| id == excluded),
            "unexpected {excluded} in {idents:?}"
        );
    }
}

#[test]
fn looked_up_names_extracts_javadoc_and_markdown_doc_references() {
    let main = "package p;\n\
                /**\n\
                 * Links {@link LinkType#method(ArgType)} and {@value ConstHolder#VAL}.\n\
                 * @see SeeTarget#go\n\
                 * @throws CheckedEx on failure\n\
                 * @exception LegacyEx on legacy failure\n\
                 * [IgnoredBracket]\n\
                 */\n\
                class DocClass {\n\
                    /// Markdown doc referencing [MdTarget] and [MdOwner#member].\n\
                    void f() {}\n\
                }\n";
    let (db, file) = java_workspace(&[], main);
    let root = root_of(db.db(), file);
    let names = looked_up_names(&root);

    for expected in [
        "DocClass",
        "f",
        "LinkType",
        "method",
        "ArgType",
        "ConstHolder",
        "VAL",
        "SeeTarget",
        "go",
        "CheckedEx",
        "LegacyEx",
        "MdTarget",
        "MdOwner",
        "member",
    ] {
        assert!(
            names.contains(expected),
            "expected doc/code name {expected} in {names:?}"
        );
    }
    // `[IgnoredBracket]` inside `/** ... */` (non-Markdown doc comment) must
    // NOT be extracted.
    assert!(
        !names.contains("IgnoredBracket"),
        "non-markdown bracket should be ignored: {names:?}"
    );
}

#[test]
fn used_names_keeps_resolved_identifiers_and_doc_links_only() {
    let main = "package p;\n\
                import lib.Alpha;\n\
                import lib.Beta;\n\
                /** See {@link Beta}. */\n\
                class C {\n\
                    Alpha field;\n\
                    void unusedMethodName() {}\n\
                }\n";
    let (db, file) = java_workspace(LIB_FILES, main);
    let root = root_of(db.db(), file);
    let used = used_names(db.db(), file, &root);

    assert!(used.contains("Alpha"), "resolved type ref: {used:?}");
    assert!(used.contains("Beta"), "doc-comment ref: {used:?}");
    assert!(
        !used.contains("unusedMethodName"),
        "unreferenced declaration name should not be in used_names: {used:?}"
    );
    assert!(
        !used.contains("lib"),
        "import qualifier should not be in used_names: {used:?}"
    );
}

#[test]
fn used_names_includes_markdown_doc_comment_links_in_java() {
    let main = "package p;\n\
                import lib.Alpha;\n\
                /// Uses [Alpha] in markdown doc.\n\
                class C {}\n";
    let (db, file) = java_workspace(LIB_FILES, main);
    let root = root_of(db.db(), file);
    let used = used_names(db.db(), file, &root);
    assert!(used.contains("Alpha"), "{used:?}");
}
