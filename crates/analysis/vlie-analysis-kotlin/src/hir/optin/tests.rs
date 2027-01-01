// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Opt-in configuration, marker levels and incremental invalidation.

use super::*;

#[test]
fn marker_level_is_shared_across_calls_and_follows_edits() {
    let mut db = vlie_salsa::TestDb::new();
    db.add_kotlin("package kotlin\nannotation class RequiresOptIn(val message: String = \"\", val level: Level = Level.ERROR) { enum class Level { WARNING, ERROR } }");
    let marker =
        "package api\n@RequiresOptIn(level = RequiresOptIn.Level.ERROR) annotation class Marker";
    let (source, _) = db.add_kotlin(marker);
    let (uses, _) = db.add_kotlin(
        "package api\n@Marker fun call() {}\nfun f() { call(); call() }\nfun g() { call() }\n@Marker fun accepted() { call(); call() }",
    );
    db.seal_workspace();
    let check = |db: &vlie_salsa::TestDb, expected| {
        LEVEL_READS.with(|count| count.set(0));
        let diagnostics = crate::hir::hir_diagnostics(db.db(), uses);
        assert_eq!(
            diagnostics
                .iter()
                .filter(|d| d.kind == DiagnosticKind::KOptInUsageError)
                .count(),
            expected
        );
        assert_eq!(LEVEL_READS.with(std::cell::Cell::get), 1);
    };
    check(&db, 3);
    db.set_file_text(source, &marker.replace("ERROR", "WARNING"));
    check(&db, 0);
    db.set_file_text(source, marker);
    check(&db, 3);
}

#[test]
fn unresolved_enum_entry_does_not_establish_an_error_level() {
    let (mut db, _) = vlie_salsa::TestDb::single_kotlin(
        "enum class Other { WARNING }\n@RequiresOptIn(level = Other.ERROR) annotation class Marker",
    );
    db.seal_workspace();
    let db = db.db();
    let marker = vlie_declaration_index::resolve_type_id(db, "", "Marker").expect("source marker");
    let decl = vlie_declaration_index::type_decl(db, marker);
    let annotations = decl.annotations(db);
    assert_eq!(
        annotations[0].arguments[0]
            .enum_constant
            .as_ref()
            .map(|name| name.as_str()),
        Some("ERROR")
    );
    assert!(!optin_level_is_error(db, &decl, 0, &annotations[0], 1));
}

#[test]
fn compilation_opt_in_controls_k15001_and_invalidates_on_change() {
    use salsa::Setter;
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};

    let source_a = "\
package p
@RequiresOptIn(level = RequiresOptIn.Level.ERROR)
annotation class Exp
@Exp
fun callExp(): Int = 1
fun useA(): Int = callExp()
";
    let source_b = "\
package p
fun useB(): Int = callExp()
";
    let mut db = vlie_salsa::TestDb::new();
    db.add_kotlin(
        "package kotlin\nannotation class RequiresOptIn(val message: String = \"\", val level: Level = Level.ERROR) { enum class Level { WARNING, ERROR } }\n",
    );
    let (file_a, file_id_a) = db.add_kotlin(source_a);
    let (file_b, file_id_b) = db.add_kotlin(source_b);
    db.seal_workspace();
    let comp_a = CompilationId {
        module: SmolStr::new_static("app"),
        name: SmolStr::new_static("main"),
    };
    let comp_b = CompilationId {
        module: SmolStr::new_static("other"),
        name: SmolStr::new_static("main"),
    };
    let make_comps = |args_a: &[String], args_b: &[String]| {
        BTreeMap::from([
            (
                comp_a.clone(),
                Compilation {
                    kotlinc: Some(Arc::new(KotlincOptions::parse(args_a))),
                    ..Compilation::default()
                },
            ),
            (
                comp_b.clone(),
                Compilation {
                    kotlinc: Some(Arc::new(KotlincOptions::parse(args_b))),
                    ..Compilation::default()
                },
            ),
        ])
    };
    let table = FileCompilations::new(
        db.db(),
        BTreeMap::from([(file_id_a, comp_a.clone()), (file_id_b, comp_b.clone())]),
        make_comps(&[], &[]),
    );
    db.db_mut().set_file_compilations(table);

    let count_k15001 = |db: &dyn Db, f: SourceFile| {
        crate::all_diagnostics(db, f)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::KOptInUsageError)
            .count()
    };
    assert_eq!(count_k15001(db.db(), file_a), 1);
    assert_eq!(count_k15001(db.db(), file_b), 1);

    // Opting in comp_a via `-opt-in=` silences file_a while leaving comp_b isolated.
    table
        .set_compilations(db.db_mut())
        .to(make_comps(&["-opt-in=p.Exp".to_string()], &[]));
    assert_eq!(count_k15001(db.db(), file_a), 0);
    assert_eq!(count_k15001(db.db(), file_b), 1);

    // `-Xopt-in=` also suppresses comp_b while changing comp_a to an unrelated marker invalidates file_a.
    table.set_compilations(db.db_mut()).to(make_comps(
        &["-opt-in=p.Other".to_string()],
        &["-Xopt-in=p.Exp".to_string()],
    ));
    assert_eq!(count_k15001(db.db(), file_a), 1);
    assert_eq!(count_k15001(db.db(), file_b), 0);
}

/// A file that uses an API of each of four markers, in a module with no
/// options yet.
struct OptInModule {
    db: vlie_salsa::TestDb,
    file: SourceFile,
    files: Vec<vlie_salsa::FileId>,
}

impl OptInModule {
    fn new() -> Self {
        let mut db = vlie_salsa::TestDb::new();
        let (_, library) = db.add_kotlin("package kotlin\nannotation class RequiresOptIn");
        let (file, file_id) = db.add_kotlin(
            "package api\n\
             @RequiresOptIn annotation class Internal\n\
             @RequiresOptIn annotation class Preview\n\
             @Internal fun internalApi() {}\n\
             @Preview fun previewApi() {}\n\
             class Api { @RequiresOptIn annotation class Nested }\n\
             @Api.Nested fun nestedApi() {}\n\
             @RequiresOptIn annotation class `Api$Dollar`\n\
             @`Api$Dollar` fun dollarApi() {}\n\
             fun caller() { internalApi(); previewApi(); nestedApi(); dollarApi() }",
        );
        db.seal_workspace();
        let mut module = Self {
            db,
            file,
            files: vec![library, file_id],
        };
        module.set_opt_in(&[]);
        module
    }

    /// Give the module `opt_in` as kotlinc's `-opt-in` options.
    fn set_opt_in(&mut self, opt_in: &[&str]) {
        use vlie_salsa::{Compilation, CompilationId, FileCompilations};
        let id = CompilationId {
            module: "m".into(),
            name: "main".into(),
        };
        let args: Vec<String> = opt_in.iter().map(|m| format!("-opt-in={m}")).collect();
        let compilation = Compilation {
            kotlinc: Some(std::sync::Arc::new(KotlincOptions::parse(&args))),
            ..Compilation::default()
        };
        let input = FileCompilations::new(
            self.db.db(),
            self.files.iter().map(|&file| (file, id.clone())).collect(),
            std::collections::BTreeMap::from([(id, compilation)]),
        );
        self.db.db_mut().set_file_compilations(input);
    }

    /// The names K15001 reports, and those of their markers.
    fn reported(&self) -> Vec<(String, String)> {
        crate::all_diagnostics(self.db.db(), self.file)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::KOptInUsageError)
            .map(|d| (d.args[0].to_string(), d.args[1].to_string()))
            .collect()
    }
}

fn uses(names: &[(&str, &str)]) -> Vec<(String, String)> {
    let owned = |&(name, marker): &(&str, &str)| (name.to_owned(), marker.to_owned());
    names.iter().map(owned).collect()
}

/// kotlinc accepts a use of every marker the module's `-opt-in` options
/// name, and still reports the markers they don't.
#[test]
fn module_opt_in_option_accepts_only_the_markers_it_names() {
    let mut module = OptInModule::new();
    module.set_opt_in(&["api.Internal", "api.Api.Nested", "api.Api$Dollar"]);
    assert_eq!(module.reported(), uses(&[("previewApi", "Preview")]));
}

/// A `$` belongs to a class's name: it is no nesting separator.
#[test]
fn module_opt_in_option_tells_a_dollar_from_a_nested_class() {
    let mut module = OptInModule::new();
    module.set_opt_in(&[
        "api.Internal",
        "api.Preview",
        "api.Api$Nested",
        "api.Api.Dollar",
    ]);
    assert_eq!(
        module.reported(),
        uses(&[("nestedApi", "Nested"), ("dollarApi", "Api$Dollar")])
    );
}

/// The reports follow an edit of the module's options in one database,
/// and an edit leaves the reports of every other marker as they were.
#[test]
fn module_opt_in_option_edit_updates_the_reports() {
    let internal = ("internalApi", "Internal");
    let others = [
        ("previewApi", "Preview"),
        ("nestedApi", "Nested"),
        ("dollarApi", "Api$Dollar"),
    ];
    let every: Vec<_> = std::iter::once(internal).chain(others).collect();
    let mut module = OptInModule::new();
    assert_eq!(module.reported(), uses(&every));
    module.set_opt_in(&["api.Internal"]);
    assert_eq!(module.reported(), uses(&others));
    module.set_opt_in(&["api.Preview"]);
    assert_eq!(module.reported(), uses(&[internal, others[1], others[2]]));
    module.set_opt_in(&[]);
    assert_eq!(module.reported(), uses(&every));
}

/// kotlinc's `-opt-in=<marker>` opts the whole compilation in, and only to
/// the markers it names.
#[test]
fn a_compiler_opt_in_option_accepts_only_the_markers_it_names() {
    use std::collections::BTreeMap;
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions, TestDb};

    let mut db = TestDb::new();
    db.add_file_at(
        "RequiresOptIn.kt",
        "package kotlin\nannotation class RequiresOptIn(val message: String = \"\")",
        vlie_core::Language::Kotlin,
    );
    let (file, file_id) = db.add_file_at(
        "Use.kt",
        "package api\n\
         @RequiresOptIn annotation class Internal\n\
         @RequiresOptIn annotation class Experimental\n\
         @Internal fun internal() {}\n\
         @Experimental fun experimental() {}\n\
         fun caller() { internal(); experimental() }",
        vlie_core::Language::Kotlin,
    );
    db.seal_workspace();
    let id = CompilationId {
        module: ":m".into(),
        name: "main".into(),
    };
    for (args, expected) in [
        (&[][..], &["internal", "experimental"][..]),
        (&["-opt-in=api.Internal"], &["experimental"]),
        (&["-opt-in", "api.Internal"], &["experimental"]),
        (&["-opt-in=api.Internal,api.Experimental"], &[]),
    ] {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        let compilation = Compilation {
            kotlinc: Some(std::sync::Arc::new(KotlincOptions::parse(&args))),
            ..Compilation::default()
        };
        let input = FileCompilations::new(
            db.db(),
            BTreeMap::from([(file_id, id.clone())]),
            BTreeMap::from([(id.clone(), compilation)]),
        );
        db.db_mut().set_file_compilations(input);
        let reported: Vec<String> = crate::all_diagnostics(db.db(), file)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::KOptInUsageError)
            .map(|d| {
                d.message()
                    .split('\'')
                    .nth(1)
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect();
        assert_eq!(reported, expected, "options: {args:?}");
    }
}
