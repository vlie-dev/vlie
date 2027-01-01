// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_core::{JavaVersion, KotlinVersion};
use vlie_salsa::{TestDb, VlieDatabase};

use vlie_formatter::imports::ImportLayout;

use super::*;

#[test]
fn conflicting_names_qualify_only_the_use_in_java_and_kotlin() {
    let mut db = TestDb::new();
    db.add_java("package b; public class Helper {}");
    let java = "import a.Helper;\nclass A { Helper h; }";
    let kotlin = "import a.Other as Helper\nclass A(val h: Helper)";
    let local = "class Helper {}\nclass A { Helper h; }";
    let cases = [
        (db.add_java(java).0, DiagnosticKind::UnresolvedTypeRef, java),
        (
            db.add_kotlin(kotlin).0,
            DiagnosticKind::KUnresolvedTypeRef,
            kotlin,
        ),
        (
            db.add_java(local).0,
            DiagnosticKind::UnresolvedTypeRef,
            local,
        ),
    ];
    db.seal_workspace();
    for (file, kind, text) in cases {
        let diagnostic = unresolved_in(kind, text, "Helper");
        let actions = code_actions(db.db(), file, &[diagnostic]);
        assert_eq!(actions.len(), 1, "{text}");
        assert_eq!(actions[0].title, "Qualify as 'b.Helper'", "{text}");
        assert!(actions[0].preferred);
        let tx = compute_fix(db.db(), file, &actions[0].data, &FormatOptions::default()).unwrap();
        let at = text.rfind("Helper").unwrap();
        let mut expected = text.to_owned();
        expected.insert_str(at, "b.");
        assert_eq!(
            crate::transaction::apply(text, &tx.file_edits[0].edits),
            expected
        );
    }
}

#[test]
fn fix_all_combines_imports_and_a_qualification() {
    let mut db = TestDb::new();
    db.add_java("package b; public class Helper {}");
    db.add_java("package b; public class Single {}");
    let text = "import a.Helper;\nimport a.Unused;\nclass A { Helper h; Single s; }";
    let file = db.add_java(text).0;
    db.seal_workspace();
    let shown = [
        unused(text, "import a.Unused;"),
        unresolved_in(DiagnosticKind::UnresolvedTypeRef, text, "Helper"),
        unresolved_in(DiagnosticKind::UnresolvedTypeRef, text, "Single"),
    ];
    assert_eq!(
        source_action(&db, file, &shown, ActionKind::FixAll).unwrap(),
        "import a.Helper;\nimport b.Single;\nclass A { b.Helper h; Single s; }"
    );
}

#[test]
fn fix_all_keeps_the_first_overlapping_qualification_and_rejects_stale_ranges() {
    let text = "class A { Helper h; }";
    let (db, file) = TestDb::single_java(text);
    let qualify = |name: &str| FixData::QualifyName {
        fqn: name.into(),
        start: 10,
        end: 16,
    };
    let batch = FixData::FixAll {
        fixes: vec![qualify("b.Helper"), qualify("c.Helper")],
    };
    let tx = compute_fix(db.db(), file, &batch, &FormatOptions::default()).unwrap();
    assert_eq!(
        crate::transaction::apply(text, &tx.file_edits[0].edits),
        "class A { b.Helper h; }"
    );
    assert_eq!(
        compute_fix(
            db.db(),
            file,
            &qualify("b.Other"),
            &FormatOptions::default()
        ),
        Err(TransactionError::StaleContent(file.file_id(db.db())))
    );
}

fn unresolved(name: &str, at: u32) -> Diagnostic {
    Diagnostic::with_args(
        DiagnosticKind::UnresolvedTypeRef,
        TextRange::at(TextSize::from(at), TextSize::of(name)),
        [SmolStr::new(name)],
    )
}

pub(super) fn unresolved_in(kind: DiagnosticKind, text: &str, name: &str) -> Diagnostic {
    let at = text.rfind(name).unwrap();
    Diagnostic::with_args(
        kind,
        TextRange::at(TextSize::from(at as u32), TextSize::of(name)),
        [SmolStr::new(name)],
    )
}

pub(super) fn unused(text: &str, statement: &str) -> Diagnostic {
    let start = text.find(statement).unwrap();
    Diagnostic::with_args(
        DiagnosticKind::UnusedImport,
        TextRange::at(TextSize::from(start as u32), TextSize::of(statement)),
        [SmolStr::new(statement)],
    )
}

/// The quick fixes `diagnostics` offer.
fn code_actions(
    db: &VlieDatabase,
    file: SourceFile,
    diagnostics: &[Diagnostic],
) -> Vec<CodeAction> {
    super::code_actions(
        db,
        file,
        None,
        diagnostics,
        &[],
        &|kind| kind == ActionKind::QuickFix,
        &ImportLayout::default,
    )
}

/// The source action of `kind` over `shown`, applied to `text`.
fn source_action(
    db: &TestDb,
    file: SourceFile,
    shown: &[Diagnostic],
    kind: ActionKind,
) -> Option<String> {
    source_action_with(db, file, shown, kind, &FormatOptions::default())
}

/// [`source_action`] with the file's import layout set by `options`.
pub(super) fn source_action_with(
    db: &TestDb,
    file: SourceFile,
    shown: &[Diagnostic],
    kind: ActionKind,
    options: &FormatOptions,
) -> Option<String> {
    let layout = || options.imports;
    let actions = super::code_actions(db.db(), file, None, &[], shown, &|k| k == kind, &layout);
    let action = actions.first()?;
    assert_eq!(action.kind, kind);
    let fix = compute_fix(db.db(), file, &action.data, options).unwrap();
    Some(crate::transaction::apply(
        file.content(db.db()),
        &fix.file_edits[0].edits,
    ))
}

/// REQ-9933: a lone candidate is preferred and one of two isn't.
#[test]
fn only_a_sole_fix_is_preferred() {
    let mut db = TestDb::new();
    db.add_java("package p.one;\npublic class Helper {}");
    db.add_java("package p.two;\npublic class Helper {}");
    db.add_java("package p.one;\npublic class Single {}");
    let user = "package q;\nclass User { Helper h; Single s; }";
    let (file, _) = db.add_java(user);
    db.seal_workspace();
    let diagnostics = [
        unresolved_in(DiagnosticKind::UnresolvedTypeRef, user, "Helper"),
        unresolved_in(DiagnosticKind::UnresolvedTypeRef, user, "Single"),
    ];
    let actions = code_actions(db.db(), file, &diagnostics);
    let preferred: Vec<(&str, bool)> = actions
        .iter()
        .map(|a| (a.title.as_str(), a.preferred))
        .collect();
    assert_eq!(
        preferred,
        [
            ("Import 'p.one.Helper'", false),
            ("Import 'p.two.Helper'", false),
            ("Import 'p.one.Single'", true),
        ]
    );
}

/// REQ-9931: organize imports removes the unused, orders the rest, and
/// isn't offered for an organized block, in Java and Kotlin.
#[test]
fn organize_imports_is_a_source_action_in_java_and_kotlin() {
    let text = "package q;\nimport java.util.Map;\nimport java.util.List;\nimport java.io.File;\nclass A { Map<String, String> m; List<String> l; }\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_java(text);
    db.seal_workspace();
    let shown = [unused(text, "import java.io.File;")];
    let after = source_action(&db, file, &shown, ActionKind::OrganizeImports).unwrap();
    assert_eq!(
        after,
        "package q;\nimport java.util.List;\nimport java.util.Map;\nclass A { Map<String, String> m; List<String> l; }\n"
    );
    let mut db = TestDb::new();
    let (file, _) = db.add_java(&after);
    db.seal_workspace();
    assert_eq!(
        source_action(&db, file, &[], ActionKind::OrganizeImports),
        None
    );

    let text = "package k\nimport b.B\nimport a.A\nimport b.B\nclass K\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();
    let after = source_action(&db, file, &[], ActionKind::OrganizeImports).unwrap();
    assert_eq!(after, "package k\nimport a.A\nimport b.B\nclass K\n");
}

/// REQ-9931: organizing removes the unused imports of a file with no
/// unresolved name and keeps them in one with an unresolved name, which it
/// still orders, and `organized_text` is `None` for an organized block.
#[test]
fn organize_keeps_unused_imports_of_a_file_with_an_unresolved_name() {
    let text = "package q;\nimport java.util.Map;\nimport java.io.File;\nclass A { Map<String, String> m; Missing x; }\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_java(text);
    db.seal_workspace();
    let options = FormatOptions::default();
    let unused = unused(text, "import java.io.File;");
    let missing = unresolved_in(DiagnosticKind::UnresolvedTypeRef, text, "Missing");

    let after = super::organized_text(db.db(), file, std::slice::from_ref(&unused), &options);
    assert_eq!(
        after.as_deref(),
        Some("package q;\nimport java.util.Map;\nclass A { Map<String, String> m; Missing x; }\n")
    );
    let after = super::organized_text(db.db(), file, &[unused, missing], &options);
    assert_eq!(
        after.as_deref(),
        Some(
            "package q;\nimport java.io.File;\nimport java.util.Map;\nclass A { Map<String, String> m; Missing x; }\n"
        )
    );
    let mut db = TestDb::new();
    let (file, _) =
        db.add_java("package q;\nimport java.io.File;\nimport java.util.Map;\nclass A {}\n");
    db.seal_workspace();
    assert_eq!(super::organized_text(db.db(), file, &[], &options), None);
}

/// REQ-9931: every kind of unresolved name, in Java and Kotlin, keeps the
/// unused imports of its file.
#[test]
fn each_unresolved_name_kind_keeps_the_unused_imports() {
    let text = "package q;\nimport java.util.Map;\nimport java.io.File;\nclass A { Map<String, String> m; Missing x; }\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_java(text);
    db.seal_workspace();
    let options = FormatOptions::default();
    let unused = unused(text, "import java.io.File;");
    let kinds = [
        DiagnosticKind::UnresolvedName,
        DiagnosticKind::UnresolvedTypeRef,
        DiagnosticKind::UnresolvedQualifierSegment,
        DiagnosticKind::UnresolvedMethod,
        DiagnosticKind::UnresolvedField,
        DiagnosticKind::UnresolvedImport,
        DiagnosticKind::KUnresolvedImport,
        DiagnosticKind::KUnresolvedTypeRef,
        DiagnosticKind::KUnresolvedReference,
        DiagnosticKind::KUnresolvedReferenceWrongReceiver,
    ];
    for kind in kinds {
        let missing = unresolved_in(kind, text, "Missing");
        let after = super::organized_text(db.db(), file, &[unused.clone(), missing], &options);
        assert_eq!(
            after.as_deref(),
            Some(
                "package q;\nimport java.io.File;\nimport java.util.Map;\nclass A { Map<String, String> m; Missing x; }\n"
            ),
            "{kind:?}"
        );
    }
}

/// REQ-9932: fix-all removes the unused import and adds only the
/// one-candidate import, in one edit, in Java and Kotlin.
#[test]
fn fix_all_applies_only_the_fixes_that_need_no_choice() {
    let mut db = TestDb::new();
    db.add_java("package p.one;\npublic class Helper {}");
    db.add_java("package p.two;\npublic class Helper {}");
    db.add_java("package p.one;\npublic class Single {}");
    let text = "package q;\nimport java.io.File;\nclass User { Helper h; Single s; }";
    let (file, _) = db.add_java(text);
    let kt = "package k\nimport java.io.File\nclass K(val h: Helper, val s: Single)";
    let (kotlin, _) = db.add_kotlin(kt);
    db.seal_workspace();
    let shown = [
        unused(text, "import java.io.File;"),
        unresolved_in(DiagnosticKind::UnresolvedTypeRef, text, "Helper"),
        unresolved_in(DiagnosticKind::UnresolvedTypeRef, text, "Single"),
    ];
    let after = source_action(&db, file, &shown, ActionKind::FixAll).unwrap();
    assert_eq!(
        after,
        "package q;\nimport p.one.Single;\nclass User { Helper h; Single s; }"
    );
    let shown = [
        unresolved_in(DiagnosticKind::KUnresolvedTypeRef, kt, "Helper"),
        unresolved_in(DiagnosticKind::KUnresolvedTypeRef, kt, "Single"),
    ];
    let after = source_action(&db, kotlin, &shown, ActionKind::FixAll).unwrap();
    assert_eq!(
        after,
        "package k\nimport java.io.File\nimport p.one.Single\nclass K(val h: Helper, val s: Single)"
    );
    assert_eq!(
        source_action(&db, kotlin, &shown[..1], ActionKind::FixAll),
        None
    );
}

/// JLS 6.6.1: a library class the file can't name is no candidate, a
/// package-private JDK class for any file and a type only
/// `.kotlin_builtins` declares for a Java one. Skipped on a machine
/// without a JDK and the Kotlin standard library.
#[test]
fn only_a_class_the_file_can_name_is_an_import_candidate() {
    let (Some(image), Some(stdlib)) = (
        vlie_binary_archives::detect_jdk().path().map(|p| p.to_path_buf()),
        vlie_binary_archives::detect_kotlin_stdlib(),
    ) else {
        return;
    };
    let mut db = TestDb::new();
    let (java, _) = db.add_file_at("src/p/A.java", "package p;\nclass A {}", Language::Java);
    let (kotlin, _) = db.add_file_at("src/p/K.kt", "package p\nclass K", Language::Kotlin);
    let jars: std::sync::Arc<[vlie_salsa::JarEntry]> = std::sync::Arc::from(vec![
        vlie_salsa::JarEntry::new(image, [3u8; 16]),
        vlie_salsa::JarEntry::new(stdlib, [4u8; 16]),
    ]);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    assert_eq!(
        import_candidates(db.db(), java, "ArrayPrefixHelpers"),
        Vec::<SmolStr>::new()
    );
    let lists = import_candidates(db.db(), java, "List");
    assert!(lists.iter().any(|f| f == "java.util.List"), "{lists:?}");
    assert!(
        !lists.iter().any(|f| f == "kotlin.collections.List"),
        "{lists:?}"
    );
    let lists = import_candidates(db.db(), kotlin, "List");
    assert!(
        lists.iter().any(|f| f == "kotlin.collections.List"),
        "{lists:?}"
    );
}

/// REQ-8770: an unresolved qualifier is an unresolved name too, so
/// `Helper.one()` offers `Helper`'s import, and a dotted qualifier, a
/// package path, offers none.
#[test]
fn an_unresolved_qualifier_offers_its_imports() {
    let mut db = TestDb::new();
    db.add_java("package p;\npublic class Helper { public static void one() {} }");
    let user = "package q;\nclass User { void f() { Helper.one(); } }";
    let (file, _) = db.add_java(user);
    db.seal_workspace();
    let shown = [unresolved_in(
        DiagnosticKind::UnresolvedQualifierSegment,
        user,
        "Helper",
    )];
    let titles: Vec<String> = code_actions(db.db(), file, &shown)
        .into_iter()
        .map(|a| a.title)
        .collect();
    assert_eq!(titles, ["Import 'p.Helper'"]);
    let dotted = [Diagnostic::with_args(
        DiagnosticKind::UnresolvedQualifierSegment,
        shown[0].range,
        [SmolStr::new("p.Helper")],
    )];
    assert!(code_actions(db.db(), file, &dotted).is_empty());
}

/// REQ-8770, REQ-1465: an unresolved type name offers one import per
/// candidate, and resolving one inserts its import.
#[test]
fn an_unresolved_type_offers_its_imports() {
    let mut db = TestDb::new();
    db.add_java("package p.one;\npublic class Helper {}");
    db.add_java("package p.two;\npublic class Helper {}");
    let user = "package q;\nimport java.io.File;\nclass User { Helper h; }";
    let (file, _) = db.add_java(user);
    db.seal_workspace();
    let actions = code_actions(db.db(), file, &[unresolved("Helper", 40)]);
    let titles: Vec<&str> = actions.iter().map(|a| a.title.as_str()).collect();
    assert_eq!(titles, ["Import 'p.one.Helper'", "Import 'p.two.Helper'"]);
    assert!(actions.iter().all(|a| a.diagnostic == Some(0)));
    let fix = compute_fix(db.db(), file, &actions[0].data, &FormatOptions::default()).unwrap();
    assert_eq!(
        fix.file_edits[0].edits[0].new_text,
        "\nimport p.one.Helper;"
    );
}

/// RES-1078 F9: an accessible member type is an import candidate under
/// its qualified name, beside a top-level type of the same simple name,
/// and a private one isn't (REQ-9334).
#[test]
fn a_member_type_is_an_import_candidate() {
    let mut db = TestDb::new();
    db.add_java(
        "package a;\npublic class JsonFormat {\n  public enum Feature { X }\n  \
         private static class Hidden {}\n}",
    );
    db.add_java("package g;\npublic class Feature {}");
    let (file, _) = db.add_java("package q;\nclass User { Feature f; Hidden h; }");
    db.seal_workspace();
    assert_eq!(
        import_candidates(db.db(), file, "Feature"),
        ["a.JsonFormat.Feature", "g.Feature"]
    );
    assert_eq!(
        import_candidates(db.db(), file, "Hidden"),
        Vec::<SmolStr>::new()
    );
}

/// REQ-9334 on the classpath: `Entry` offers `java.util.Map.Entry`.
/// Skipped on a machine without a JDK.
#[test]
fn a_library_member_type_is_an_import_candidate() {
    let Some(image) = vlie_binary_archives::detect_jdk().path().map(|p| p.to_path_buf()) else {
        return;
    };
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/A.java", "package p;\nclass A {}", Language::Java);
    let jars: std::sync::Arc<[vlie_salsa::JarEntry]> =
        std::sync::Arc::from(vec![vlie_salsa::JarEntry::new(image, [3u8; 16])]);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let entries = import_candidates(db.db(), file, "Entry");
    assert!(
        entries.iter().any(|f| f == "java.util.Map.Entry"),
        "{entries:?}"
    );
}

/// A minimal public class file named `internal`, such as `a/B`, that
/// extends `java/lang/Object` and declares nothing (JVMS 4.1).
fn public_class_bytes(internal: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&0xCAFE_BABEu32.to_be_bytes());
    bytes.extend_from_slice(&[0, 0, 0, 52]);
    bytes.extend_from_slice(&5u16.to_be_bytes());
    for (index, name) in [(1u16, internal), (3, "java/lang/Object")] {
        bytes.push(1);
        bytes.extend_from_slice(&(name.len() as u16).to_be_bytes());
        bytes.extend_from_slice(name.as_bytes());
        bytes.push(7);
        bytes.extend_from_slice(&index.to_be_bytes());
    }
    // ACC_PUBLIC | ACC_SUPER, this class #2, superclass #4, and no
    // interfaces, fields, methods or attributes.
    for word in [0x0021u16, 2, 4, 0, 0, 0, 0] {
        bytes.extend_from_slice(&word.to_be_bytes());
    }
    bytes
}

/// RES-1078 F9: the import fix offers only types the file's own
/// compilation reads, so neither a library class on the test classpath
/// nor a test source class is a candidate in main code, and both are in
/// test code (REQ-9336).
#[test]
fn import_candidates_follow_the_files_compilation() {
    use std::collections::BTreeMap;
    use std::io::Write;

    use vlie_salsa::{Compilation, CompilationId};

    let dir = tempfile::tempdir().unwrap();
    let jar = dir.path().join("hamcrest.jar");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
    zip.start_file(
        "org/hamcrest/internal/ArrayIterator.class",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    zip.write_all(&public_class_bytes("org/hamcrest/internal/ArrayIterator"))
        .unwrap();
    zip.finish().unwrap();

    let mut db = TestDb::new();
    let jars: std::sync::Arc<[vlie_salsa::JarEntry]> =
        std::sync::Arc::from(vec![vlie_salsa::JarEntry::new(
            jar.clone(),
            *vlie_runtime::hash_archive(&jar).unwrap().as_bytes(),
        )]);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    let (main, main_id) = db.add_java("package m;\nclass Main {}");
    let (_, fixture_id) = db.add_java("package t;\npublic class Fixture {}");
    let (test, test_id) = db.add_java("package u;\nclass MainTest {}");
    db.seal_workspace();
    let id = |name: &str| CompilationId {
        module: ":m".into(),
        name: name.into(),
    };
    let compilation = |archives: Vec<std::path::PathBuf>, depends_on| Compilation {
        archives: Some(std::sync::Arc::from(archives)),
        depends_on,
        platform: None,
        patches: Default::default(),
        ..Default::default()
    };
    let by_file = BTreeMap::from([
        (main_id, id("main")),
        (fixture_id, id("test")),
        (test_id, id("test")),
    ]);
    let compilations = BTreeMap::from([
        (id("main"), compilation(Vec::new(), Vec::new())),
        (id("test"), compilation(vec![jar], vec![id("main")])),
    ]);
    let input = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
    db.db_mut().set_file_compilations(input);

    for name in ["ArrayIterator", "Fixture"] {
        assert_eq!(
            import_candidates(db.db(), main, name),
            Vec::<SmolStr>::new(),
            "{name}"
        );
    }
    assert_eq!(
        import_candidates(db.db(), test, "ArrayIterator"),
        ["org.hamcrest.internal.ArrayIterator"]
    );
    assert_eq!(import_candidates(db.db(), test, "Fixture"), ["t.Fixture"]);
}

/// A provider that panics while offering.
struct Panicking;

impl FixProvider for Panicking {
    fn id(&self, _: &FixData) -> SmolStr {
        SmolStr::new_static("panicking")
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::UnresolvedTypeRef]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn offer(&self, _: &mut QuickFixContext<'_>, _: &Diagnostic) -> Vec<(String, FixData)> {
        panic!("a broken provider")
    }

    fn compute(
        &self,
        _registry: &[&dyn FixProvider],
        _: &VlieDatabase,
        _: SourceFile,
        _: &FixData,
        _: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        None
    }
}

/// A refactoring that offers one action for any range.
struct Refactoring;

impl FixProvider for Refactoring {
    fn id(&self, _: &FixData) -> SmolStr {
        SmolStr::new_static("extract")
    }

    fn kind(&self) -> ActionKind {
        ActionKind::Extract
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java, Language::Kotlin]
    }

    fn offer_range(&self, _: &VlieDatabase, _: SourceFile, _: TextRange) -> Vec<(String, FixData)> {
        vec![(
            "Extract".to_owned(),
            FixData::OrganizeImports {
                remove: Vec::new(),
                add: Vec::new(),
                thresholds: false,
            },
        )]
    }

    fn compute(
        &self,
        _registry: &[&dyn FixProvider],
        _: &VlieDatabase,
        _: SourceFile,
        _: &FixData,
        _: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        None
    }
}

/// A refactoring offers for the requested range, after the fixes and
/// source actions, and for no request without a range, in Java and
/// Kotlin.
#[test]
fn a_refactoring_offers_for_the_requested_range() {
    let mut db = TestDb::new();
    let java = db.add_java("class A {}").0;
    let kotlin = db.add_kotlin("class A").0;
    db.seal_workspace();
    let registry: &[&dyn FixProvider] = &[&Refactoring, &OrganizeImports];
    for file in [java, kotlin] {
        let at = Some(TextRange::empty(TextSize::from(0)));
        let offered = |range| {
            actions_of(registry, db.db(), file, range, &[], &no_source(), &|_| true)
                .into_iter()
                .map(|a| (a.title, a.kind))
                .collect::<Vec<_>>()
        };
        assert_eq!(offered(at), [("Extract".to_owned(), ActionKind::Extract)]);
        assert!(offered(None).is_empty());
        assert!(ActionKind::Extract.is_refactoring());
        assert!(!ActionKind::FixAll.is_refactoring());
    }
}

/// The registered kinds are the registry's, once each, so a provider of
/// a new kind registers it.
#[test]
fn the_offered_kinds_are_the_registrys() {
    assert_eq!(
        FixRegistry::default().offered_kinds(),
        [
            ActionKind::QuickFix,
            ActionKind::OrganizeImports,
            ActionKind::FixAll,
            ActionKind::Rewrite,
            ActionKind::Extract,
        ]
    );
    assert_eq!(
        FixData::FixAll { fixes: Vec::new() }.kind(),
        ActionKind::FixAll
    );
}

/// REQ-1460: a provider that panics is skipped, and the others still
/// offer their actions.
#[test]
fn a_panicking_provider_is_skipped() {
    let mut db = TestDb::new();
    db.add_java("package p;\npublic class Helper {}");
    let user = "package q;\nclass User { Helper h; }";
    let (file, _) = db.add_java(user);
    db.seal_workspace();
    let at = user.find("Helper").unwrap() as u32;
    let registry: &[&dyn FixProvider] = &[&Panicking, &AddImport];
    let actions = actions_of(
        registry,
        db.db(),
        file,
        None,
        &[unresolved("Helper", at)],
        &no_source(),
        &|_| true,
    );
    let titles: Vec<&str> = actions.iter().map(|a| a.title.as_str()).collect();
    assert_eq!(titles, ["Import 'p.Helper'"]);
}

/// REQ-9930: removing an unused Kotlin import deletes its line, an alias
/// included.
#[test]
fn an_unused_kotlin_import_is_removed_with_its_line() {
    let text = "package p\n\nimport java.util.Map\nimport java.util.List as L\n\nclass A\n";
    let (db, file) = TestDb::single_kotlin(text);
    let statement = "import java.util.List as L";
    let diagnostic = Diagnostic::with_args(
        DiagnosticKind::KUnusedImport,
        TextRange::at(
            TextSize::from(text.find(statement).unwrap() as u32),
            TextSize::of(statement),
        ),
        [SmolStr::new("java.util.List")],
    );
    let actions = code_actions(db.db(), file, &[diagnostic]);
    assert_eq!(actions[0].title, "Remove unused import 'java.util.List'");
    let fix = compute_fix(db.db(), file, &actions[0].data, &FormatOptions::default()).unwrap();
    let after = crate::transaction::apply(text, &fix.file_edits[0].edits);
    assert_eq!(after, "package p\n\nimport java.util.Map\n\nclass A\n");
}

/// REQ-8771: removing an unused import deletes its line and leaves no
/// blank line in the import block.
#[test]
fn an_unused_import_is_removed_with_its_line() {
    let text =
        "import java.util.List;\nimport java.util.Map;\nclass A { Map<String, String> m; }\n";
    let start = text.find("import java.util.List").unwrap();
    let end = start + "import java.util.List;".len();
    let mut db = TestDb::new();
    let (file, _) = db.add_java(text);
    db.seal_workspace();
    let diagnostic = Diagnostic::with_args(
        DiagnosticKind::UnusedImport,
        TextRange::new(TextSize::from(start as u32), TextSize::from(end as u32)),
        [SmolStr::new("java.util.List")],
    );
    let actions = code_actions(db.db(), file, &[diagnostic]);
    assert_eq!(actions[0].title, "Remove unused import 'java.util.List'");
    let fix = compute_fix(db.db(), file, &actions[0].data, &FormatOptions::default()).unwrap();
    let after = crate::transaction::apply(text, &fix.file_edits[0].edits);
    assert_eq!(
        after,
        "import java.util.Map;\nclass A { Map<String, String> m; }\n"
    );
}

#[test]
fn a_lower_case_name_offers_no_import() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java("class A { int f() { return value; } }");
    db.seal_workspace();
    assert!(code_actions(db.db(), file, &[unresolved("value", 27)]).is_empty());
}

fn two_spaces() -> FormatOptions {
    FormatOptions::new(vlie_core::IndentStyle::Spaces, 2, 100)
}

fn tabs() -> FormatOptions {
    FormatOptions::new(vlie_core::IndentStyle::Tabs, 4, 100)
}

/// A provider whose fix inserts a member, which is the kind of generated
/// text whose layout the settings decide.
struct InsertMember;

impl FixProvider for InsertMember {
    fn id(&self, _: &FixData) -> SmolStr {
        SmolStr::new_static("insert-member")
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn offer(&self, _: &mut QuickFixContext<'_>, _: &Diagnostic) -> Vec<(String, FixData)> {
        Vec::new()
    }

    fn compute(
        &self,
        _registry: &[&dyn FixProvider],
        db: &VlieDatabase,
        file: SourceFile,
        _: &FixData,
        options: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let at = TextRange::empty(TextSize::of("class A {\n"));
        let member = "void run() {\nint x = 1;\n}\n".to_owned();
        Some(transaction_of(
            db,
            file,
            "Insert",
            Some((at, member)),
            options,
        ))
    }
}

/// The options `compute_fix` is given reach the text a provider generates:
/// the same edit is laid out in two spaces, four spaces or tabs.
#[test]
fn a_transaction_lays_generated_text_out_with_the_options_it_is_given() {
    let text = "class A {\n}\n";
    let (db, file) = TestDb::single_java(text);
    let data = FixData::OrganizeImports {
        remove: Vec::new(),
        add: Vec::new(),
        thresholds: false,
    };
    let laid_out = |options: &FormatOptions| {
        let tx = compute_with(&[&InsertMember], db.db(), file, &data, options).unwrap();
        crate::transaction::apply(text, &tx.file_edits[0].edits)
    };
    assert_eq!(
        laid_out(&two_spaces()),
        "class A {\n  void run() {\n    int x = 1;\n  }\n}\n"
    );
    assert_eq!(
        laid_out(&FormatOptions::default()),
        "class A {\n    void run() {\n        int x = 1;\n    }\n}\n"
    );
    assert_eq!(
        laid_out(&tabs()),
        "class A {\n\tvoid run() {\n\t\tint x = 1;\n\t}\n}\n"
    );
}

/// Quick fixes, organize imports, Fix all and the add-import transaction
/// keep their results under non-default settings, in Java and Kotlin.
#[test]
fn import_fixes_keep_their_edits_under_non_default_options() {
    let mut db = TestDb::new();
    db.add_java("package b; public class Single {}");
    db.add_kotlin("package k\n\nclass Pick\n");
    let java = "import a.Unused;\nclass A { Single s; }";
    let kotlin = "import a.Unused\n\nclass B(val p: Pick)";
    let java_file = db.add_java(java).0;
    let kotlin_file = db.add_kotlin(kotlin).0;
    db.seal_workspace();
    for options in [two_spaces(), tabs()] {
        let tx =
            vlie_ide_edit::import_transaction(db.db(), java_file, "b.Single", &options).unwrap();
        assert_eq!(
            crate::transaction::apply(java, &tx.file_edits[0].edits),
            "import a.Unused;\nimport b.Single;\nclass A { Single s; }"
        );
        let tx =
            vlie_ide_edit::import_transaction(db.db(), kotlin_file, "k.Pick", &options).unwrap();
        assert_eq!(
            crate::transaction::apply(kotlin, &tx.file_edits[0].edits),
            "import a.Unused\nimport k.Pick\n\nclass B(val p: Pick)"
        );
        for (file, text, kind, name, expected) in [
            (
                java_file,
                java,
                DiagnosticKind::UnresolvedTypeRef,
                "Single",
                "import a.Unused;\nimport b.Single;\nclass A { Single s; }",
            ),
            (
                kotlin_file,
                kotlin,
                DiagnosticKind::KUnresolvedTypeRef,
                "Pick",
                "import a.Unused\nimport k.Pick\n\nclass B(val p: Pick)",
            ),
        ] {
            let shown = [unresolved_in(kind, text, name)];
            let actions = super::code_actions(
                db.db(),
                file,
                None,
                &[],
                &shown,
                &|k| k == ActionKind::FixAll,
                &ImportLayout::default,
            );
            let tx = compute_fix(db.db(), file, &actions[0].data, &options).unwrap();
            assert_eq!(
                crate::transaction::apply(text, &tx.file_edits[0].edits),
                expected
            );
        }
    }
}

fn no_source() -> SourceContext<'static> {
    SourceContext {
        shown: &[],
        layout: &ImportLayout::default,
    }
}

/// Kotlin scripts are Kotlin source: import fixes, organize imports and
/// Fix all are offered in `.kts` files.
#[test]
fn kotlin_script_gets_import_organize_and_fix_all_actions() {
    let mut db = TestDb::new();
    db.add_java("package p.one;\npublic class Single {}");
    let text = "import b.B\nimport a.A\nval s: Single? = null\n";
    let (file, _) = db.add_file_lang(text, Language::KotlinScript);
    let call = "val s = Single.make()\n";
    let (call_file, _) = db.add_file_lang(call, Language::KotlinScript);
    db.seal_workspace();
    let shown = [unresolved_in(
        DiagnosticKind::KUnresolvedTypeRef,
        text,
        "Single",
    )];
    let actions = code_actions(db.db(), file, &shown);
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].title, "Import 'p.one.Single'");
    assert_eq!(
        source_action(&db, file, &[], ActionKind::OrganizeImports).unwrap(),
        "import a.A\nimport b.B\nval s: Single? = null\n"
    );
    assert_eq!(
        source_action(&db, file, &shown, ActionKind::FixAll).unwrap(),
        "import b.B\nimport a.A\nimport p.one.Single\nval s: Single? = null\n"
    );

    let shown = [unresolved_in(
        DiagnosticKind::KUnresolvedReference,
        call,
        "Single",
    )];
    let actions = code_actions(db.db(), call_file, &shown);
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].title, "Import 'p.one.Single'");
    let tx = compute_fix(
        db.db(),
        call_file,
        &actions[0].data,
        &FormatOptions::default(),
    )
    .unwrap();
    assert_eq!(
        crate::transaction::apply(call, &tx.file_edits[0].edits),
        "import p.one.Single\n\nval s = Single.make()\n"
    );
}

/// REQ-8770 and REQ-9932: the first script import follows both header forms.
#[test]
fn kotlin_script_import_follows_shebang_and_file_annotation() {
    let mut db = TestDb::new();
    db.add_java("package p; public class Single {}");
    let text = "#!/usr/bin/env kotlin\n@file:Suppress(\"unused\")\n\nval s: Single? = null\n";
    let (file, _) = db.add_file_lang(text, Language::KotlinScript);
    db.seal_workspace();
    let shown = [unresolved_in(
        DiagnosticKind::KUnresolvedTypeRef,
        text,
        "Single",
    )];
    let actions = code_actions(db.db(), file, &shown);
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].title, "Import 'p.Single'");
    let tx = compute_fix(db.db(), file, &actions[0].data, &FormatOptions::default()).unwrap();
    let expected = "#!/usr/bin/env kotlin\n@file:Suppress(\"unused\")\n\nimport p.Single\n\nval s: Single? = null\n";
    assert_eq!(
        crate::transaction::apply(text, &tx.file_edits[0].edits),
        expected
    );
    assert_eq!(
        source_action(&db, file, &shown, ActionKind::FixAll).as_deref(),
        Some(expected)
    );
}

#[test]
fn replace_text_offers_only_the_rewrite_a_diagnostic_carries() {
    let mut db = TestDb::new();
    let text = "class A { int f(String s) { return Integer.valueOf(s).intValue(); } }";
    let file = db.add_java(text).0;
    db.seal_workspace();
    let at = text.find("Integer.valueOf").unwrap();
    let end = text.find(".intValue()").unwrap() + ".intValue()".len();
    let range = TextRange::new(TextSize::from(at as u32), TextSize::from(end as u32));
    let bare = Diagnostic::new(DiagnosticKind::TemporaryObjectOnStringParse, range);
    assert!(code_actions(db.db(), file, std::slice::from_ref(&bare)).is_empty());

    let carried = bare.with_replacement(vlie_diagnostics::TextReplacement {
        range,
        text: "Integer.parseInt(s)".into(),
        title: "Call 'Integer.parseInt'".into(),
        names: Box::default(),
    });
    let actions = code_actions(db.db(), file, &[carried]);
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].title, "Call 'Integer.parseInt'");
    assert!(actions[0].preferred);
    let tx = compute_fix(db.db(), file, &actions[0].data, &FormatOptions::default()).unwrap();
    assert_eq!(
        crate::transaction::apply(text, &tx.file_edits[0].edits),
        "class A { int f(String s) { return Integer.parseInt(s); } }"
    );
}

#[test]
fn eager_fixes_share_an_import_and_isolate_invalid_sites() {
    let text = "class A { int a() { return 0; } int b() { return 1; } int c() { return 2; } }";
    let (db, file) = TestDb::single_java(text);
    let diagnostic = |old: &str, replacement: &str| {
        let start = text.find(old).unwrap();
        let range = TextRange::new(
            TextSize::of(&text[..start]),
            TextSize::of(&text[..start + old.len()]),
        );
        Diagnostic::new(DiagnosticKind::ManualHashCombination, range).with_replacement(
            vlie_diagnostics::TextReplacement {
                range,
                text: replacement.into(),
                title: "Rewrite".into(),
                names: Box::new([vlie_diagnostics::TypeName {
                    at: 0,
                    fqn: "java.util.Objects".into(),
                    import: true,
                }]),
            },
        )
    };
    let shown = [
        diagnostic("0", "Objects.hash(0)"),
        diagnostic("1", "Objects.hash("),
        diagnostic("2", "Objects.hash(2)"),
    ];
    let edits = resolve_quick_fixes(
        db.db(),
        file,
        shown.iter(),
        &FormatOptions::default(),
        |tx| Some(crate::transaction::apply(text, &tx.file_edits[0].edits)),
    );
    for (index, original, replacement) in [(0, "0", "Objects.hash(0)"), (2, "2", "Objects.hash(2)")]
    {
        assert_eq!(
            edits[index],
            [ResolvedFix {
                id: "replace-text".into(),
                title: "Rewrite".to_owned(),
                edit: format!(
                    "import java.util.Objects;\n\n{}",
                    text.replacen(original, replacement, 1)
                ),
            }],
        );
    }
    assert!(edits[1].is_empty());
}

#[test]
fn replace_text_refuses_a_range_the_file_no_longer_has() {
    let mut db = TestDb::new();
    let file = db.add_java("class A {}").0;
    db.seal_workspace();
    for (start, end) in [(3, 3), (5, 4), (4, 400)] {
        let data = FixData::ReplaceText {
            start,
            end,
            text: "x".into(),
            import: None,
        };
        let result = compute_fix(db.db(), file, &data, &FormatOptions::default());
        assert!(
            matches!(result, Err(TransactionError::StaleContent(_))),
            "{start}..{end}"
        );
    }
}

#[test]
fn replace_text_imports_a_type_unless_an_import_binds_it() {
    let mut db = TestDb::new();
    let plain = "class A { int f() { return 0; } }";
    let wildcard = "import java.util.*;\nclass A { int f() { return 0; } }";
    let files = [db.add_java(plain).0, db.add_java(wildcard).0];
    db.seal_workspace();
    let edits = |file, text: &str| {
        let at = text.find("return 0;").unwrap() as u32;
        let data = FixData::ReplaceText {
            start: at,
            end: at + 9,
            text: "return Objects.hash(1);".into(),
            import: Some("java.util.Objects".into()),
        };
        let tx = compute_fix(db.db(), file, &data, &FormatOptions::default()).unwrap();
        crate::transaction::apply(text, &tx.file_edits[0].edits)
    };
    assert_eq!(
        edits(files[0], plain),
        "import java.util.Objects;\n\nclass A { int f() { return Objects.hash(1); } }"
    );
    assert_eq!(
        edits(files[1], wildcard),
        "import java.util.*;\nclass A { int f() { return Objects.hash(1); } }"
    );
}

/// The file after the one fix that rewrites `old` to `new`, naming `name`
/// at `at` in `new`.
fn rewritten(text: &str, old: &str, new: &str, name: Option<(u32, &str, bool)>) -> String {
    rewrite(text, old, new, name).expect("the fix is offered")
}

/// The same file, or `None` when no fix is offered.
fn rewrite(text: &str, old: &str, new: &str, name: Option<(u32, &str, bool)>) -> Option<String> {
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let start = text.find(old).unwrap() as u32;
    let range = TextRange::new(
        TextSize::from(start),
        TextSize::from(start + old.len() as u32),
    );
    let diagnostic = Diagnostic::new(DiagnosticKind::ManualHashCombination, range)
        .with_replacement(vlie_diagnostics::TextReplacement {
            range,
            text: new.into(),
            title: "Rewrite".into(),
            names: name
                .map(|(at, fqn, import)| vlie_diagnostics::TypeName {
                    at,
                    fqn: fqn.into(),
                    import,
                })
                .into_iter()
                .collect(),
        });
    let actions = code_actions(db.db(), file, &[diagnostic]);
    let action = actions.first()?;
    let tx = compute_fix(db.db(), file, &action.data, &FormatOptions::default()).unwrap();
    Some(crate::transaction::apply(text, &tx.file_edits[0].edits))
}

#[test]
fn replace_text_spells_a_type_in_full_where_another_declaration_binds_its_name() {
    let objects = Some((7, "java.util.Objects", true));
    let call = "return Objects.hash(1);";
    let guava = "import com.google.common.base.Objects;\nclass A { int f() { return 0; } }";
    assert_eq!(
        rewritten(guava, "return 0;", call, objects),
        "import com.google.common.base.Objects;\nclass A { int f() { return java.util.Objects.hash(1); } }"
    );
    let top = "class A { int f() { return 0; } }\nclass Objects {}";
    assert_eq!(
        rewritten(top, "return 0;", call, objects),
        "class A { int f() { return java.util.Objects.hash(1); } }\nclass Objects {}"
    );
    let nested = "class A { class Objects {} int f() { return 0; } }";
    assert_eq!(
        rewritten(nested, "return 0;", call, objects),
        "class A { class Objects {} int f() { return java.util.Objects.hash(1); } }"
    );
    let wrapper = "class A { class Integer {} int f(String s) { return java.lang.Integer.valueOf(s).intValue(); } }";
    assert_eq!(
        rewritten(
            wrapper,
            "java.lang.Integer.valueOf(s).intValue()",
            "Integer.parseInt(s)",
            Some((0, "java.lang.Integer", false)),
        ),
        "class A { class Integer {} int f(String s) { return java.lang.Integer.parseInt(s); } }"
    );
}

/// A variable obscures the type of its name, and a type parameter shadows it
/// (JLS 6.4.1, 6.4.2).
#[test]
fn replace_text_spells_a_type_so_that_it_is_the_one_meant() {
    let objects = Some((7, "java.util.Objects", true));
    let call = "return Objects.hash(1);";
    let full = "return java.util.Objects.hash(1);";
    for source in [
        "class A { int f(String Objects) { return 0; } }",
        "class A { String Objects; int f() { return 0; } }",
        "class A<Objects> { int f() { return 0; } }",
        "class A { int f() { class Objects {} return 0; } }",
        "class A { void g() { class L { class Objects {} int f() { return 0; } } } }",
    ] {
        assert_eq!(
            rewritten(source, "return 0;", call, objects),
            source.replace("return 0;", full)
        );
    }
    let free = "class A { int f() { return 0; } int g(String Objects, int java) { return 1; } }";
    assert_eq!(
        rewritten(free, "return 0;", call, objects),
        format!(
            "import java.util.Objects;\n\n{}",
            free.replace("return 0;", call)
        )
    );
    // Neither spelling names the type here.
    let obscured = "class A { int f(String Objects, int java) { return 0; } }";
    assert_eq!(rewrite(obscured, "return 0;", call, objects), None);
}

#[test]
fn replace_text_keeps_the_rewrite_apart_from_the_code_around_it() {
    let text = "class A { int f(long v) { return(int) (v ^ (v >>> 32)); } }";
    assert_eq!(
        rewritten(text, "(int) (v ^ (v >>> 32))", "Long.hashCode(v)", None),
        "class A { int f(long v) { return Long.hashCode(v); } }"
    );
    let tight = "class A { int f(long v) { return 1+(int) (v ^ (v >>> 32)); } }";
    assert_eq!(
        rewritten(tight, "(int) (v ^ (v >>> 32))", "Long.hashCode(v)", None),
        "class A { int f(long v) { return 1+Long.hashCode(v); } }"
    );
}

#[test]
fn fix_all_shares_one_import_between_replacements() {
    let text = "class A { int f() { return 0; } int g() { return 1; } int h() { return 2; } }";
    let (db, file) = TestDb::single_java(text);
    let fixes = ["return 0;", "return 1;", "return 2;"]
        .iter()
        .map(|old| {
            let at = text.find(old).unwrap() as u32;
            FixData::ReplaceText {
                start: at,
                end: at + 9,
                text: "return Objects.hash();".into(),
                import: Some("java.util.Objects".into()),
            }
        })
        .collect();
    let tx = compute_fix(
        db.db(),
        file,
        &FixData::FixAll { fixes },
        &FormatOptions::default(),
    )
    .unwrap();
    let fixed = crate::transaction::apply(text, &tx.file_edits[0].edits);
    assert_eq!(fixed.matches("Objects.hash()").count(), 3, "{fixed}");
    assert_eq!(
        fixed.matches("import java.util.Objects;").count(),
        1,
        "{fixed}"
    );
}

struct LevelBounded(LanguageLevel, LanguageLevel);

impl FixProvider for LevelBounded {
    fn kind(&self) -> ActionKind {
        ActionKind::Rewrite
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java, Language::Kotlin, Language::KotlinScript]
    }

    fn id(&self, _: &FixData) -> SmolStr {
        SmolStr::new_static("level-bounded")
    }

    fn min_level(&self) -> Option<LanguageLevel> {
        Some(self.0)
    }

    fn max_level(&self) -> Option<LanguageLevel> {
        Some(self.1)
    }

    fn offer_range(&self, _: &VlieDatabase, _: SourceFile, _: TextRange) -> Vec<(String, FixData)> {
        vec![(
            "Rewrite".into(),
            FixData::OrganizeImports {
                remove: Vec::new(),
                add: Vec::new(),
                thresholds: false,
            },
        )]
    }

    fn compute(
        &self,
        _registry: &[&dyn FixProvider],
        _: &VlieDatabase,
        _: SourceFile,
        _: &FixData,
        _: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        Some(Ok(RefactoringTransaction::new("Rewrite")))
    }
}

#[test]
fn language_level_bounds_gate_offer_and_resolve() {
    let (mut db, file) = TestDb::single_java("class A {}");
    let id = file.file_id(db.db());
    let provider = LevelBounded(
        LanguageLevel::Java(JavaVersion(14)),
        LanguageLevel::Java(JavaVersion(16)),
    );
    let registry: &[&dyn FixProvider] = &[&provider];
    let data = FixData::OrganizeImports {
        remove: Vec::new(),
        add: Vec::new(),
        thresholds: false,
    };
    for (release, allowed) in [(14, true), (11, false), (16, true), (17, false)] {
        let versions = vlie_salsa::LanguageVersions::new(
            db.db(),
            [(
                id,
                vlie_core::TargetVersions {
                    java: JavaVersion(release),
                    ..Default::default()
                },
            )]
            .into_iter()
            .collect(),
            Default::default(),
        );
        db.db_mut().set_language_versions(versions);
        let actions = actions_of(
            registry,
            db.db(),
            file,
            Some(TextRange::empty(0.into())),
            &[],
            &no_source(),
            &|_| true,
        );
        assert_eq!(!actions.is_empty(), allowed, "Java {release}");
        let result = compute_with(registry, db.db(), file, &data, &FormatOptions::default());
        if allowed {
            assert!(result.is_ok());
        } else {
            assert!(matches!(result, Err(TransactionError::StaleContent(file)) if file == id));
        }
    }
}

#[test]
fn language_level_bounds_use_kotlin_language_version_including_scripts() {
    let mut db = TestDb::new();
    let files = [
        db.add_kotlin("class A").0,
        db.add_file_lang("val a = 1", Language::KotlinScript).0,
        db.add_java("class A {}").0,
    ];
    db.seal_workspace();
    let provider = LevelBounded(
        LanguageLevel::Kotlin(KotlinVersion::V2_1),
        LanguageLevel::Kotlin(KotlinVersion::V2_3),
    );
    let registry: &[&dyn FixProvider] = &[&provider];
    let data = FixData::OrganizeImports {
        remove: Vec::new(),
        add: Vec::new(),
        thresholds: false,
    };
    for (version, allowed) in [
        (KotlinVersion::V2_0, false),
        (KotlinVersion::V2_1, true),
        (KotlinVersion::V2_3, true),
        (KotlinVersion::V2_4, false),
    ] {
        let versions = vlie_salsa::LanguageVersions::new(
            db.db(),
            Default::default(),
            vlie_core::TargetVersions {
                kotlin: version,
                ..Default::default()
            },
        );
        db.db_mut().set_language_versions(versions);
        for file in files {
            let expected = allowed && file.language(db.db()).is_kotlin();
            let actions = actions_of(
                registry,
                db.db(),
                file,
                Some(TextRange::empty(0.into())),
                &[],
                &no_source(),
                &|_| true,
            );
            assert_eq!(!actions.is_empty(), expected);
            assert_eq!(
                compute_with(registry, db.db(), file, &data, &FormatOptions::default()).is_ok(),
                expected
            );
        }
    }
}

struct GatedQuickFix;

impl FixProvider for GatedQuickFix {
    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &FixData) -> SmolStr {
        SmolStr::new_static("gated")
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::UnusedImport]
    }

    fn min_level(&self) -> Option<LanguageLevel> {
        Some(LanguageLevel::Java(JavaVersion(14)))
    }

    fn handles_quick_fix(&self, data: &FixData) -> bool {
        RemoveImport.handles_quick_fix(data)
    }

    fn offer(
        &self,
        context: &mut QuickFixContext<'_>,
        diagnostic: &Diagnostic,
    ) -> Vec<(String, FixData)> {
        RemoveImport.offer(context, diagnostic)
    }
}

#[test]
fn language_level_bounds_gate_shared_quick_fix_engine() {
    let text = "import java.util.List;\nclass A {}";
    let (mut db, file) = TestDb::single_java(text);
    let id = file.file_id(db.db());
    let registry: &[&dyn FixProvider] = &[&GatedQuickFix];
    let diagnostic = Diagnostic::with_args(
        DiagnosticKind::UnusedImport,
        TextRange::at(0.into(), TextSize::of("import java.util.List;")),
        [SmolStr::new("java.util.List")],
    );
    let mut cached = None;
    for release in [14, 11] {
        let versions = vlie_salsa::LanguageVersions::new(
            db.db(),
            Default::default(),
            vlie_core::TargetVersions {
                java: JavaVersion(release),
                ..Default::default()
            },
        );
        db.db_mut().set_language_versions(versions);
        let actions = actions_of(
            registry,
            db.db(),
            file,
            None,
            std::slice::from_ref(&diagnostic),
            &no_source(),
            &|_| true,
        );
        assert_eq!(actions.len(), usize::from(release == 14));
        if let Some(action) = actions.first() {
            cached = Some(action.data.clone());
        }
        let result = compute_with(
            registry,
            db.db(),
            file,
            cached.as_ref().unwrap(),
            &FormatOptions::default(),
        );
        if release == 14 {
            let tx = result.unwrap();
            assert_eq!(
                crate::transaction::apply(text, &tx.file_edits[0].edits),
                "class A {}"
            );
        } else {
            assert!(matches!(result, Err(TransactionError::StaleContent(file)) if file == id));
        }
    }
}

#[test]
fn each_registered_quick_fix_has_one_owner() {
    for data in [
        FixData::AddImport { fqn: "p.A".into() },
        FixData::QualifyName {
            fqn: "p.A".into(),
            start: 0,
            end: 1,
        },
        FixData::RemoveImport { start: 0, end: 1 },
        FixData::ReplaceText {
            start: 0,
            end: 1,
            text: "x".into(),
            import: None,
        },
    ] {
        assert!(quick_owner(PROVIDERS, &data).is_some(), "{data:?}");
    }
}

#[test]
fn ambiguous_quick_fix_ownership_refuses_stale_data() {
    let (mut db, file) = TestDb::single_java("import java.util.List;\nclass A {}");
    let registry: &[&dyn FixProvider] = &[&GatedQuickFix, &RemoveImport];
    let data = FixData::RemoveImport { start: 0, end: 22 };
    let diagnostic = Diagnostic::with_args(
        DiagnosticKind::UnusedImport,
        TextRange::at(0.into(), TextSize::of("import java.util.List;")),
        [SmolStr::new("java.util.List")],
    );
    for release in [14, 11] {
        let versions = vlie_salsa::LanguageVersions::new(
            db.db(),
            Default::default(),
            vlie_core::TargetVersions {
                java: JavaVersion(release),
                ..Default::default()
            },
        );
        db.db_mut().set_language_versions(versions);
        assert!(
            actions_of(
                registry,
                db.db(),
                file,
                None,
                std::slice::from_ref(&diagnostic),
                &no_source(),
                &|_| true,
            )
            .is_empty()
        );
        let result = compute_with(registry, db.db(), file, &data, &FormatOptions::default());
        assert!(matches!(result, Err(TransactionError::StaleContent(_))));
    }
}

#[test]
fn fix_all_refuses_a_cached_member_below_its_minimum_level() {
    let text = "import java.util.List;\nclass A {}";
    let (mut db, file) = TestDb::single_java(text);
    let id = file.file_id(db.db());
    let registry: &[&dyn FixProvider] = &[&GatedQuickFix, &FixAll];
    let shown = [Diagnostic::with_args(
        DiagnosticKind::UnusedImport,
        TextRange::at(0.into(), TextSize::of("import java.util.List;")),
        [SmolStr::new("java.util.List")],
    )];
    let source = SourceContext {
        shown: &shown,
        layout: &ImportLayout::default,
    };
    let mut cached = None;
    for release in [14, 11] {
        let versions = vlie_salsa::LanguageVersions::new(
            db.db(),
            Default::default(),
            vlie_core::TargetVersions {
                java: JavaVersion(release),
                ..Default::default()
            },
        );
        db.db_mut().set_language_versions(versions);
        let actions = actions_of(registry, db.db(), file, None, &[], &source, &|kind| {
            kind == ActionKind::FixAll
        });
        assert_eq!(actions.len(), usize::from(release == 14));
        if let Some(action) = actions.first() {
            cached = Some(action.data.clone());
        }
        let result = compute_with(
            registry,
            db.db(),
            file,
            cached.as_ref().unwrap(),
            &FormatOptions::default(),
        );
        if release == 14 {
            let tx = result.unwrap();
            assert_eq!(
                crate::transaction::apply(text, &tx.file_edits[0].edits),
                "class A {}"
            );
        } else {
            assert!(matches!(result, Err(TransactionError::StaleContent(file)) if file == id));
        }
    }
}
