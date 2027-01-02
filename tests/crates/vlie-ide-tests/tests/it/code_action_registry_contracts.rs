// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::{JavaVersion, KotlinVersion, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_test_mocks::TestDb;

use vlie_formatter::imports::ImportLayout;

use vlie_ide_code_actions::code_actions::*;
use vlie_ide_edit::{
    formatting::FormatOptions,
    transaction::{RefactoringTransaction, TransactionError, apply},
};

fn builtin(name: &str) -> &'static dyn CodeActionProvider {
    *CodeActionRegistry::default()
        .providers()
        .iter()
        .find(|provider| provider.type_name().rsplit("::").next() == Some(name))
        .expect("registered provider")
}

fn import_candidates(db: &VlieDatabase, file: SourceFile, name: &str) -> Vec<SmolStr> {
    let kind = if file.language(db).is_kotlin() {
        DiagnosticKind::KUnresolvedTypeRef
    } else {
        DiagnosticKind::UnresolvedTypeRef
    };
    let diagnostic = Diagnostic::with_args(
        kind,
        TextRange::at(TextSize::from(0), TextSize::from(1)),
        [SmolStr::new(name)],
    );
    builtin("AddImport")
        .offer(&mut CodeActionContext::new(db, file), &diagnostic)
        .into_iter()
        .filter_map(|(_, data)| match data {
            CodeActionData::AddImport { fqn } | CodeActionData::QualifyName { fqn, .. } => {
                Some(fqn)
            }
            _ => None,
        })
        .collect()
}

// A registry of fixture providers is composed through the same public interface as a session.
fn registry(providers: &[&'static dyn CodeActionProvider]) -> CodeActionRegistry {
    CodeActionRegistry::new(Box::leak(providers.to_vec().into_boxed_slice()))
}

struct SourceContext<'a> {
    shown: &'a [Diagnostic],
    layout: &'a dyn Fn() -> ImportLayout,
}
fn actions_of(
    registry: CodeActionRegistry,
    db: &VlieDatabase,
    file: SourceFile,
    range: Option<TextRange>,
    diagnostics: &[Diagnostic],
    source: &SourceContext<'_>,
    wanted: &dyn Fn(CodeActionKind) -> bool,
) -> Vec<CodeAction> {
    registry.code_actions(
        db,
        file,
        &Listing {
            range,
            diagnostics,
            shown: source.shown,
            layout: source.layout,
            wanted,
        },
    )
}
fn compute_with(
    registry: CodeActionRegistry,
    db: &VlieDatabase,
    file: SourceFile,
    data: &CodeActionData,
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    registry.compute_code_action(db, file, data, options)
}

fn unresolved(name: &str, at: u32) -> Diagnostic {
    Diagnostic::with_args(
        DiagnosticKind::UnresolvedTypeRef,
        TextRange::at(TextSize::from(at), TextSize::of(name)),
        [SmolStr::new(name)],
    )
}

fn two_spaces() -> FormatOptions {
    FormatOptions::new(vlie_core::IndentStyle::Spaces, 2, 100)
}

fn tabs() -> FormatOptions {
    FormatOptions::new(vlie_core::IndentStyle::Tabs, 4, 100)
}

/// JLS 6.6.1: a library class the file can't name is no candidate, a
/// package-private JDK class for any file and a type only
/// `.kotlin_builtins` declares for a Java one. Skipped on a machine
/// without a JDK and the Kotlin standard library.
#[test]
fn only_a_class_the_file_can_name_is_an_import_candidate() {
    let (Some(image), Some(stdlib)) = (
        vlie_binary_archives::detect_jdk()
            .path()
            .map(|p| p.to_path_buf()),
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
    let Some(image) = vlie_binary_archives::detect_jdk()
        .path()
        .map(|p| p.to_path_buf())
    else {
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
            *vlie_runtime::hash_classpath_entry_cached(&jar)
                .unwrap()
                .as_bytes(),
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

impl CodeActionProvider for Panicking {
    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("panicking")
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::UnresolvedTypeRef]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn offer(
        &self,
        _: &mut CodeActionContext<'_>,
        _: &Diagnostic,
    ) -> Vec<(String, CodeActionData)> {
        panic!("a broken provider")
    }

    fn compute(
        &self,
        _registry: &[&dyn CodeActionProvider],
        _: &VlieDatabase,
        _: SourceFile,
        _: &CodeActionData,
        _: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        None
    }
}

/// A refactoring that offers one action for any range.
struct Refactoring;

impl CodeActionProvider for Refactoring {
    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("extract")
    }

    fn kind(&self) -> CodeActionKind {
        CodeActionKind::Extract
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java, Language::Kotlin]
    }

    fn offer_range(
        &self,
        _: &VlieDatabase,
        _: SourceFile,
        _: TextRange,
    ) -> Vec<(String, CodeActionData)> {
        vec![(
            "Extract".to_owned(),
            CodeActionData::OrganizeImports {
                remove: Vec::new(),
                add: Vec::new(),
                thresholds: false,
            },
        )]
    }

    fn compute(
        &self,
        _registry: &[&dyn CodeActionProvider],
        _: &VlieDatabase,
        _: SourceFile,
        _: &CodeActionData,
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
    let registry = registry(&[&Refactoring, builtin("OrganizeImports")]);
    for file in [java, kotlin] {
        let at = Some(TextRange::empty(TextSize::from(0)));
        let offered = |range| {
            actions_of(registry, db.db(), file, range, &[], &no_source(), &|_| true)
                .into_iter()
                .map(|a| (a.title, a.kind))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            offered(at),
            [("Extract".to_owned(), CodeActionKind::Extract)]
        );
        assert!(offered(None).is_empty());
        assert!(CodeActionKind::Extract.is_refactoring());
        assert!(!CodeActionKind::FixAll.is_refactoring());
    }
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
    let registry = registry(&[&Panicking, builtin("AddImport")]);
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

/// A provider whose fix inserts a member, which is the kind of generated
/// text whose layout the settings decide.
struct InsertMember;

impl CodeActionProvider for InsertMember {
    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("insert-member")
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn offer(
        &self,
        _: &mut CodeActionContext<'_>,
        _: &Diagnostic,
    ) -> Vec<(String, CodeActionData)> {
        Vec::new()
    }

    fn compute(
        &self,
        _registry: &[&dyn CodeActionProvider],
        db: &VlieDatabase,
        file: SourceFile,
        _: &CodeActionData,
        options: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let at = TextRange::empty(TextSize::of("class A {\n"));
        let member = "void run() {\nint x = 1;\n}\n".to_owned();
        let (range, text) = vlie_ide_edit::formatting::normalize_generated_edit(
            file.content(db),
            at,
            member,
            file.language(db),
            options,
        );
        let mut transaction = RefactoringTransaction::new("Insert");
        Some(
            transaction
                .edit(db, file.file_id(db), range, text)
                .map(|_| transaction),
        )
    }
}

/// The options `compute_code_action` is given reach the text a provider generates:
/// the same edit is laid out in two spaces, four spaces or tabs.
#[test]
fn a_transaction_lays_generated_text_out_with_the_options_it_is_given() {
    let text = "class A {\n}\n";
    let (db, file) = TestDb::single_java(text);
    let data = CodeActionData::OrganizeImports {
        remove: Vec::new(),
        add: Vec::new(),
        thresholds: false,
    };
    let laid_out = |options: &FormatOptions| {
        let tx = compute_with(registry(&[&InsertMember]), db.db(), file, &data, options).unwrap();
        apply(text, &tx.file_edits[0].edits)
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

fn no_source() -> SourceContext<'static> {
    SourceContext {
        shown: &[],
        layout: &ImportLayout::default,
    }
}

struct LevelBounded(LanguageLevel, LanguageLevel);

impl CodeActionProvider for LevelBounded {
    fn kind(&self) -> CodeActionKind {
        CodeActionKind::Rewrite
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java, Language::Kotlin, Language::KotlinScript]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("level-bounded")
    }

    fn min_level(&self) -> Option<LanguageLevel> {
        Some(self.0)
    }

    fn max_level(&self) -> Option<LanguageLevel> {
        Some(self.1)
    }

    fn offer_range(
        &self,
        _: &VlieDatabase,
        _: SourceFile,
        _: TextRange,
    ) -> Vec<(String, CodeActionData)> {
        vec![(
            "Rewrite".into(),
            CodeActionData::OrganizeImports {
                remove: Vec::new(),
                add: Vec::new(),
                thresholds: false,
            },
        )]
    }

    fn compute(
        &self,
        _registry: &[&dyn CodeActionProvider],
        _: &VlieDatabase,
        _: SourceFile,
        _: &CodeActionData,
        _: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        Some(Ok(RefactoringTransaction::new("Rewrite")))
    }
}

#[test]
fn language_level_bounds_gate_offer_and_resolve() {
    let (mut db, file) = TestDb::single_java("class A {}");
    let id = file.file_id(db.db());
    static PROVIDER: LevelBounded = LevelBounded(
        LanguageLevel::Java(JavaVersion(14)),
        LanguageLevel::Java(JavaVersion(16)),
    );
    let registry = registry(&[&PROVIDER]);
    let data = CodeActionData::OrganizeImports {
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
    static PROVIDER: LevelBounded = LevelBounded(
        LanguageLevel::Kotlin(KotlinVersion::V2_1),
        LanguageLevel::Kotlin(KotlinVersion::V2_3),
    );
    let registry = registry(&[&PROVIDER]);
    let data = CodeActionData::OrganizeImports {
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

struct GatedCodeAction;

impl CodeActionProvider for GatedCodeAction {
    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("gated")
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::UnusedImport]
    }

    fn min_level(&self) -> Option<LanguageLevel> {
        Some(LanguageLevel::Java(JavaVersion(14)))
    }

    fn handles_diagnostic_code_action(&self, data: &CodeActionData) -> bool {
        builtin("RemoveImport").handles_diagnostic_code_action(data)
    }

    fn offer(
        &self,
        context: &mut CodeActionContext<'_>,
        diagnostic: &Diagnostic,
    ) -> Vec<(String, CodeActionData)> {
        builtin("RemoveImport").offer(context, diagnostic)
    }
}

#[test]
fn language_level_bounds_gate_shared_code_action_engine() {
    let text = "import java.util.List;\nclass A {}";
    let (mut db, file) = TestDb::single_java(text);
    let id = file.file_id(db.db());
    let registry = registry(&[&GatedCodeAction]);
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
            assert_eq!(apply(text, &tx.file_edits[0].edits), "class A {}");
        } else {
            assert!(matches!(result, Err(TransactionError::StaleContent(file)) if file == id));
        }
    }
}

#[test]
fn each_registered_code_action_has_one_owner() {
    for data in [
        CodeActionData::AddImport { fqn: "p.A".into() },
        CodeActionData::QualifyName {
            fqn: "p.A".into(),
            start: 0,
            end: 1,
        },
        CodeActionData::RemoveImport { start: 0, end: 1 },
        CodeActionData::ReplaceText {
            start: 0,
            end: 1,
            text: "x".into(),
            import: None,
        },
    ] {
        assert_eq!(
            CodeActionRegistry::default()
                .providers()
                .iter()
                .filter(|provider| provider.handles_diagnostic_code_action(&data))
                .count(),
            1,
            "{data:?}"
        );
    }
}

#[test]
fn ambiguous_code_action_ownership_refuses_stale_data() {
    let (mut db, file) = TestDb::single_java("import java.util.List;\nclass A {}");
    let registry = registry(&[&GatedCodeAction, builtin("RemoveImport")]);
    let data = CodeActionData::RemoveImport { start: 0, end: 22 };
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
    let registry = registry(&[&GatedCodeAction, builtin("FixAll")]);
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
            kind == CodeActionKind::FixAll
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
            assert_eq!(apply(text, &tx.file_edits[0].edits), "class A {}");
        } else {
            assert!(matches!(result, Err(TransactionError::StaleContent(file)) if file == id));
        }
    }
}
