// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::Write as _;
use std::path::Path;

use rowan::TextSize;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::DefKind;
use vlie_ide_declaration_rendering::library::{class_stub, library_documentation, type_in_archive};
use vlie_salsa::{ClasspathInput, JarEntry};
use vlie_test_mocks::TestDb;

fn archive(path: &Path, name: &str, bytes: &[u8]) {
    archive_entries(path, &[(name, bytes)]);
}

fn archive_entries(path: &Path, entries: &[(&str, &[u8])]) {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, bytes) in entries {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
}

fn check(db: &TestDb, file: vlie_salsa::SourceFile, text: &str, name: &str, expected: &str) {
    let offset = text.find(name).unwrap() + 1;
    let hover =
        vlie_ide_declaration_rendering::hover::hover(db.db(), file, TextSize::from(offset as u32))
            .unwrap();
    assert!(hover.markdown.contains(expected), "{hover:?}");
    let offset = text.find(name).unwrap() + name.len() + 1;
    let help =
        vlie_ide_signature::signature_help(db.db(), file, TextSize::from(offset as u32)).unwrap();
    assert_eq!(
        help.signatures[help.active_signature]
            .documentation
            .as_deref(),
        Some(expected)
    );
}

#[test]
fn library_hover_and_signature_share_attached_javadoc() {
    let text = "import p.Box; class U { void f(Box box) { box.put(\"k\", 1); } }";
    let source = vlie_ide_tests::test_jar::BOX_SOURCE.replace(
        "public abstract void put",
        "/** Stores the key. */ public abstract void put",
    );
    let (db, file, _dir) = vlie_ide_tests::test_jar::nameless_box(text, Some(&source));
    check(&db, file, text, "put", "Stores the key.");
    let at = TextSize::from((text.find("put").unwrap() + 1) as u32);
    let destinations = vlie_ide_navigation_targets::navigation_ext::definition(db.db(), file, at);
    let Some(vlie_ide_symbol_queries::Destination::Library(location)) = destinations.first() else {
        panic!("expected a library destination: {destinations:?}");
    };
    let hover = vlie_ide_declaration_rendering::library::library_hover(
        db.db(),
        &location.document,
        location.focus_range.start(),
    )
    .unwrap();
    assert!(hover.markdown.contains("Stores the key."), "{hover:?}");
}

#[test]
fn equal_arity_overloads_get_their_own_docs() {
    let text = "import p.Box; class U { void f(Box box) { box.take(\"k\", null); } }";
    let source = vlie_ide_tests::test_jar::BOX_SOURCE
        .replace(
            "public abstract void take(java",
            "/** Supplier overload. */ public abstract void take(java",
        )
        .replace(
            "public abstract void take(String",
            "/** String overload. */ public abstract void take(String",
        );
    let (db, file, _dir) = vlie_ide_tests::test_jar::nameless_box(text, Some(&source));
    let document =
        vlie_ide_declaration_rendering::library::library_document(db.db(), 0, "p.Box").unwrap();
    let at = document.text.find("take(String").unwrap() + 1;
    let hover = vlie_ide_declaration_rendering::library::library_hover(
        db.db(),
        &document,
        TextSize::from(at as u32),
    )
    .unwrap();
    assert!(hover.markdown.contains("String overload."), "{hover:?}");
    let help = vlie_ide_signature::signature_help(
        db.db(),
        file,
        TextSize::from((text.find("take(").unwrap() + 5) as u32),
    )
    .unwrap();
    assert_eq!(help.signatures.len(), 2);
    for signature in help.signatures {
        let expected = if signature.label.contains("Supplier") {
            "Supplier overload."
        } else {
            "String overload."
        };
        assert_eq!(
            signature.documentation.as_deref(),
            Some(expected),
            "{signature:?}"
        );
    }
}

#[test]
fn jdk_src_zip_documents_a_platform_method() {
    let dir = tempfile::tempdir().unwrap();
    let lib = dir.path().join("lib");
    std::fs::create_dir(&lib).unwrap();
    let jar = lib.join("ct.sym");
    archive(
        &jar,
        "H/java.base/p/Box.sig",
        &vlie_ide_tests::test_jar::nameless_box_class("Platform.java"),
    );
    let source = vlie_ide_tests::test_jar::BOX_SOURCE.replace(
        "public abstract void put",
        "/** Platform docs. */ public abstract void put",
    );
    archive(
        &lib.join("src.zip"),
        "java.base/p/Platform.java",
        source.as_bytes(),
    );
    let text = "import p.Box; class U { void f(Box box) { box.put(\"k\", 1); } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let cp = ClasspathInput::new(
        db.db(),
        vec![JarEntry::at_release(jar, [38; 16], 17)].into(),
    );
    db.db_mut().set_classpath(cp);
    check(&db, file, text, "put", "Platform docs.");
}

/// A JDK 8 keeps `src.zip` beside its `jre` directory, laid out by package.
#[test]
fn a_jdk_8_src_zip_documents_a_platform_method() {
    let dir = tempfile::tempdir().unwrap();
    let lib = dir.path().join("jre/lib");
    std::fs::create_dir_all(&lib).unwrap();
    let jar = lib.join("rt.jar");
    archive(
        &jar,
        "p/Box.class",
        &vlie_ide_tests::test_jar::nameless_box_class("Platform.java"),
    );
    let source = vlie_ide_tests::test_jar::BOX_SOURCE.replace(
        "public abstract void put",
        "/** Platform docs. */ public abstract void put",
    );
    archive(
        &dir.path().join("src.zip"),
        "p/Platform.java",
        source.as_bytes(),
    );
    let text = "import p.Box; class U { void f(Box box) { box.put(\"k\", 1); } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let cp = ClasspathInput::new(db.db(), vec![JarEntry::new(jar, [8; 16])].into());
    db.db_mut().set_classpath(cp);
    check(&db, file, text, "put", "Platform docs.");
}

#[test]
fn kotlin_facade_reads_source_file_and_attachment_changes() {
    let dir = tempfile::tempdir().unwrap();
    let jar = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures/stdlib-slice.jar");
    let text = "fun f() = emptyList<String>()";
    let mut db = TestDb::new();
    let file = db.add_file_lang(text, Language::Kotlin).0;
    db.seal_workspace();
    for (index, expected) in ["First docs.", "Updated docs."].into_iter().enumerate() {
        let sources = dir.path().join(format!("sources{index}.jar"));
        let source = format!(
            "package kotlin.collections\n/** {expected} */\nfun <T> emptyList(): List<T> = TODO()"
        );
        archive_entries(&sources, &[
            ("commonMain/kotlin/collections/Collections.kt", source.as_bytes()),
            ("jvmMain/other/Collections.kt", b"package other\n/** Wrong package. */\nfun <T> emptyList(): List<T> = TODO()"),
            ("jvmMain/generated/Collections.kt", b"package kotlin.collections\n/** Wrong declaration. */\nfun somethingElse() {}"),
        ]);
        let entry = JarEntry::new(jar.clone(), [29; 16]).with_sources(Some(sources));
        let cp = ClasspathInput::new(db.db(), vec![entry].into());
        db.db_mut().set_classpath(cp);
        let hover = vlie_ide_declaration_rendering::hover::hover(db.db(), file, TextSize::from(12))
            .unwrap();
        assert!(hover.markdown.contains(expected), "{hover:?}");
        let help = vlie_ide_signature::signature_help(
            db.db(),
            file,
            TextSize::from((text.len() - 1) as u32),
        )
        .unwrap();
        assert_eq!(
            help.signatures[help.active_signature]
                .documentation
                .as_deref(),
            Some(expected)
        );
    }
}

const KOTLIN_SOURCE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/DocumentedLibrary.kt"
));

fn kotlin_library_entry(sources: Option<std::path::PathBuf>) -> JarEntry {
    // Compiled from DocumentedLibrary.kt with kotlinc 2.4.20.
    let jar = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/documented-library.jar");
    let hash = *vlie_runtime::hash_classpath_entry_cached(&jar)
        .unwrap()
        .as_bytes();
    JarEntry::new(jar, hash).with_sources(sources)
}

fn kotlin_db(
    text: &str,
    language: Language,
    sources: Option<std::path::PathBuf>,
) -> (TestDb, vlie_salsa::SourceFile) {
    let mut db = TestDb::new();
    let file = db.add_file_lang(text, language).0;
    db.seal_workspace();
    let stdlib = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures/stdlib-slice.jar");
    let hash = *vlie_runtime::hash_classpath_entry_cached(&stdlib)
        .unwrap()
        .as_bytes();
    let cp = ClasspathInput::new(
        db.db(),
        vec![kotlin_library_entry(sources), JarEntry::new(stdlib, hash)].into(),
    );
    db.db_mut().set_classpath(cp);
    (db, file)
}

#[test]
fn rendered_kotlin_definition_preserves_jvm_parameters() {
    let text = "import documented.Library; class U { void f(Library lib) { lib.pause(1, null); lib.decorate(\"x\", 1); } }";
    let (db, file) = kotlin_db(text, Language::Java, None);
    for name in ["pause", "decorate"] {
        let at = TextSize::from((text.find(name).unwrap() + 1) as u32);
        let found = vlie_ide_navigation_targets::navigation_ext::definition(db.db(), file, at);
        let Some(vlie_ide_symbol_queries::Destination::Library(location)) = found.first() else {
            panic!("{name}: {found:?}");
        };
        assert!(!location.document.from_source);
        assert_eq!(&location.document.text[location.focus_range], name);
        let hover = vlie_ide_declaration_rendering::library::library_hover(
            db.db(),
            &location.document,
            location.focus_range.start(),
        );
        assert!(hover.is_some(), "{name}: {hover:?}");
    }
}

#[test]
fn kotlin_constructor_signatures_and_java_accessors_show_kdoc() {
    let dir = tempfile::tempdir().unwrap();
    let sources = dir.path().join("sources.jar");
    archive(
        &sources,
        "jvmMain/documented/DocumentedLibrary.kt",
        KOTLIN_SOURCE.as_bytes(),
    );
    let text = "import documented.Library\nfun f() = Library(1)";
    let (db, file) = kotlin_db(text, Language::Kotlin, Some(sources.clone()));
    let at = text.rfind("Library(").unwrap() + "Library(".len();
    let help =
        vlie_ide_signature::signature_help(db.db(), file, TextSize::from(at as u32)).unwrap();
    assert_eq!(help.signatures.len(), 2);
    for signature in help.signatures {
        let expected = if signature.label.contains("Int") {
            "Integer constructor."
        } else {
            "Long constructor."
        };
        assert_eq!(
            signature.documentation.as_deref(),
            Some(expected),
            "{signature:?}"
        );
    }
    let text = "import documented.Library; class U { void f(Library lib) { lib.getName(); } }";
    let (db, file) = kotlin_db(text, Language::Java, Some(sources));
    check(&db, file, text, "getName", "Name of the library.");
}

#[test]
fn kotlin_source_metadata_matches_overloads_constructors_and_properties() {
    let dir = tempfile::tempdir().unwrap();
    let sources = dir.path().join("sources.jar");
    archive_entries(
        &sources,
        &[
            (
                "jvmMain/generated/DocumentedLibrary.kt",
                KOTLIN_SOURCE.as_bytes(),
            ),
            (
                "commonMain/documented/DocumentedLibrary.kt",
                b"package documented\nfun unrelated() {}",
            ),
            (
                "commonMain/other/DocumentedLibrary.kt",
                b"package other\nfun jvmValue(): Int = 0",
            ),
        ],
    );
    let (db, file) = kotlin_db(
        "import documented.jvmValue\nfun f() = jvmValue()",
        Language::Kotlin,
        Some(sources),
    );
    let text = "import documented.jvmValue\nfun f() = jvmValue()";
    let at = text.rfind("jvmValue").unwrap();
    let hover = vlie_ide_declaration_rendering::hover::hover(
        db.db(),
        file,
        TextSize::from((at + 1) as u32),
    )
    .unwrap();
    assert!(hover.markdown.contains("JVM-root function."), "{hover:?}");
    let help = vlie_ide_signature::signature_help(
        db.db(),
        file,
        TextSize::from((at + "jvmValue(".len()) as u32),
    )
    .unwrap();
    assert_eq!(
        help.signatures[help.active_signature]
            .documentation
            .as_deref(),
        Some("JVM-root function.")
    );
    for (class, name, descriptor, expected) in [
        ("Library", "<init>", "(I)V", "Integer constructor."),
        ("Library", "<init>", "(J)V", "Long constructor."),
        (
            "Library$Inner",
            "<init>",
            "(Ldocumented/Library;I)V",
            "Inner integer constructor.",
        ),
        (
            "Library$Inner",
            "<init>",
            "(Ldocumented/Library;J)V",
            "Inner long constructor.",
        ),
        (
            "Library",
            "apply",
            "(ILkotlin/jvm/functions/Function1;)I",
            "Integer lambda overload.",
        ),
        (
            "Library",
            "apply",
            "(JLkotlin/jvm/functions/Function1;)I",
            "Long lambda overload.",
        ),
        (
            "Library",
            "suspended",
            "(ILkotlin/jvm/functions/Function2;)I",
            "Integer suspend lambda overload.",
        ),
        (
            "Library",
            "suspended",
            "(JLkotlin/jvm/functions/Function2;)J",
            "Long suspend lambda overload.",
        ),
        (
            "Library",
            "nonNull",
            "(ILjava/lang/Object;)Ljava/lang/Object;",
            "Integer definitely non-null overload.",
        ),
        (
            "Library",
            "nonNull",
            "(JLjava/lang/Object;)Ljava/lang/Object;",
            "Long definitely non-null overload.",
        ),
        (
            "Library",
            "getName",
            "()Ljava/lang/String;",
            "Name of the library.",
        ),
        (
            "DocumentedLibraryKt",
            "getScore",
            "(Ljava/lang/String;)I",
            "String extension property.",
        ),
        (
            "DocumentedLibraryKt",
            "getScore",
            "([I)I",
            "Integer array extension property.",
        ),
    ] {
        let path: Vec<SmolStr> = class.split('$').map(SmolStr::new).collect();
        let owner = type_in_archive(db.db(), 0, "documented", &path).unwrap();
        let stub = class_stub(
            db.db(),
            0,
            &smol_str::format_smolstr!("documented/{class}.class"),
        )
        .unwrap();
        let (index, member) = stub
            .members
            .iter()
            .enumerate()
            .find(|(_, member)| member.name == name && member.jvm_descriptor == descriptor)
            .unwrap();
        let id = vlie_hir_queries::MemberId {
            owner,
            index: index as u32,
        };
        let symbol = if name == "<init>" {
            DefKind::Constructor(id)
        } else {
            DefKind::Function(id)
        };
        let doc = library_documentation(db.db(), ClassViewKey::POOL, &symbol);
        assert_eq!(
            doc.as_deref(),
            Some(expected),
            "{class}.{name}{descriptor}: {member:?}"
        );
        let completion = vlie_ide_declaration_rendering::hover::symbol_documentation(
            db.db(),
            ClassViewKey::POOL,
            &symbol,
            Language::Kotlin,
        )
        .unwrap();
        assert!(completion.contains(expected), "{completion}");
    }
}
