// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::{JavaVersion, KotlinCompilerVersion, KotlinVersion, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_gold::{GoldWriter, LineCol, decode_fixture, read_fixture};

fn rejection(source: &str) -> String {
    GoldWriter::try_new(source, "A.java", Language::Java)
        .err()
        .map(|e| e.message)
        .unwrap_or_default()
}

#[test]
fn cst_header_strips_an_empty_body() {
    let source = "//! cst: full";
    let writer = GoldWriter::try_new(source, "Empty.java", Language::Java).unwrap();
    assert_eq!(writer.files().len(), 1);
    assert_eq!(writer.files()[0].content, "");
    assert_eq!(writer.files()[0].first_line, 1);
    assert_eq!(writer.source_section(), "## Source\n//! cst: full\n");
}

#[test]
fn cst_header_preserves_embedded_file_line_offsets() {
    let source = "\
//! cst: both
//! varies: embedded files
// ===== file: A.java =====
class A {}
// ===== file: B.kt =====
class B
";
    let writer = GoldWriter::try_new(source, "Fixture.java", Language::Java).unwrap();
    let files = writer.files();
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].name.as_deref(), Some("A.java"));
    assert_eq!(files[0].content, "class A {}\n");
    assert_eq!(files[0].first_line, 3);
    assert_eq!(files[1].name.as_deref(), Some("B.kt"));
    assert_eq!(files[1].content, "class B\n");
    assert_eq!(files[1].first_line, 5);
    assert_eq!(writer.source_section(), format!("## Source\n{source}"));
}

#[test]
fn java_target_uses_only_javac_verdict_versions() {
    let mixed = "// ===== file: J.java =====\nclass J {}\n// ===== file: K.kt =====\nclass K\n";
    let latest = JavaVersion::LATEST;
    for (verdict, extra, source, target, compiler) in [
        ("kotlinc 2.4.20", "", mixed, latest, latest),
        (
            "kotlinc 2.4.20",
            "//! release: 17\n",
            mixed,
            JavaVersion::V17,
            latest,
        ),
        (
            "javac 25.0.5",
            "",
            "class J {}\n",
            JavaVersion::V25,
            JavaVersion::V25,
        ),
        (
            "javac 26.0.2.1",
            "//! release: 26\n",
            "class J {}\n",
            JavaVersion::V26,
            JavaVersion::V26,
        ),
        (
            "javac 27.0.1.1",
            "",
            "class J {}\n",
            JavaVersion::V27,
            JavaVersion::V27,
        ),
    ] {
        let fixture = format!("//! verdict: {verdict} accept h=00\n{extra}{source}");
        let (name, language) = if verdict.starts_with("kotlinc") {
            ("K.kt", Language::Kotlin)
        } else {
            ("J.java", Language::Java)
        };
        let writer = GoldWriter::try_new(&fixture, name, language).unwrap();
        let db = writer.test_db().db();
        for i in 0..writer.files().len() {
            let file = writer.source_file(i);
            let versions = vlie_salsa::resolve_target_versions(db, file.file_id(db));
            assert_eq!(versions.java, target, "{verdict}");
            assert_eq!(versions.java_compiler, compiler, "{verdict}");
        }
    }
}

#[test]
fn a_kotlin_compiler_selects_its_language_version() {
    for (header, language) in [
        ("//! kotlin-compiler: 2.1.21\n", KotlinVersion::V2_1),
        (
            "//! kotlin-compiler: 2.1.21\n//! language-version: 2.0\n",
            KotlinVersion::V2_0,
        ),
    ] {
        let fixture = format!("{header}class K\n");
        let writer = GoldWriter::try_new(&fixture, "K.kt", Language::Kotlin).unwrap();
        let db = writer.test_db().db();
        let file = writer.source_file(0).file_id(db);
        let versions = vlie_salsa::resolve_target_versions(db, file);
        assert_eq!(versions.kotlin, language, "{header}");
        assert_eq!(
            versions.kotlin_compiler,
            Some(KotlinCompilerVersion::new(2, 1, 21))
        );
    }
}

#[test]
fn explicitly_pinned_compiler_supplies_the_platform_and_fixture_archives() {
    let source = "//! source: 25\n\
                  //! verdict: javac 25.0.5 accept h=00\n\
                  // ===== file: classpath/helper/Helper.java =====\n\
                  public class Helper {}\n\
                  // ===== file: A.java =====\n\
                  class A { Helper helper; }\n";
    let writer = GoldWriter::try_new(source, "A.java", Language::Java).unwrap();
    let db = writer.test_db().db();
    let classpath = db.classpath().unwrap().jars(db);
    let platform = classpath.iter().find(|jar| jar.jdk_platform).unwrap();
    let home = platform.path.parent().unwrap().parent().unwrap();
    assert_eq!(vlie_runtime::jdk_feature_version(home), Some(25));
    let archive = classpath
        .iter()
        .find(|jar| jar.path.file_name().unwrap() == "helper.jar")
        .unwrap();
    let mut jar = vlie_binary_archives::JarReader::from_path(&archive.path).unwrap();
    let helper = jar.read_class_bytes("Helper.class").unwrap();
    assert_eq!(u16::from_be_bytes([helper[6], helper[7]]), 69);
}

#[test]
fn a_javac_verdict_without_a_version_is_rejected() {
    let message = rejection("//! verdict: javac newest accept h=00\nclass A {}\n");
    assert!(message.contains("\"newest\""), "{message}");
}

#[test]
fn an_ambiguous_or_unreadable_embedded_file_is_rejected() {
    for (source, reason) in [
        (
            "// ===== file: A.java =====\nclass A {}\n\
             // ===== file: A.java =====\nclass A { int x; }\n",
            "\"A.java\" twice",
        ),
        (
            "// ===== file: A.java =====\n// MODULE: :a -> :b\nclass A {}\n\
             // ===== file: B.java =====\n// MODULE: :b ->\nclass B {}\n\
             // ===== file: C.java =====\n// MODULE: :a ->\nclass C {}\n",
            "different dependencies",
        ),
        (
            "// ===== file: A.java =====\n// MODULE: :a -> deps::b\nclass A {}\n\
             // ===== file: B.java =====\n// MODULE: :b ->\nclass B {}\n",
            "\"deps::b\", which no file belongs to",
        ),
        (
            "// ===== file: classfiles/p/B.class =====\ncafebabg\n\
             // ===== file: A.java =====\nclass A {}\n",
            "no hexadecimal bytes",
        ),
    ] {
        let message = rejection(source);
        assert!(message.contains(reason), "input: {source}\ngot: {message}");
    }
}

#[test]
fn only_a_fixture_that_is_one_file_takes_undecodable_bytes() {
    let bytes = |head: &str| [head.as_bytes(), b"class A { } // \xff\n"].concat();
    for (head, taken) in [("", true), ("// ===== file: A.java =====\n", false)] {
        let decoded = decode_fixture(&bytes(head));
        let mut writer = GoldWriter::try_new(&decoded.text, "A.java", Language::Java).unwrap();
        let outcome = writer.set_undecodable(decoded.undecodable.unwrap());
        assert_eq!(outcome.is_ok(), taken, "{head:?}");
    }
}

#[test]
fn decode_fixture_and_read_fixture_cover_utf8_bom_last_encoding_and_errors() {
    // Plain UTF-8 with BOM stays verbatim without stripping BOM and has no undecodable bytes.
    let utf8_bom = b"\xef\xbb\xbfclass A { String s = \"\xc3\xa9\"; }\n";
    let decoded = decode_fixture(utf8_bom);
    assert!(decoded.text.starts_with('\u{feff}'));
    assert!(decoded.text.contains('é'));
    assert!(decoded.undecodable.is_none());

    // Explicit -encoding UTF-8 accepts valid UTF-8 and marks invalid UTF-8 as undecodable.
    let explicit_utf8 = b"//! options: -encoding UTF-8\nclass A { // \xff\n}\n";
    let dec = decode_fixture(explicit_utf8);
    assert!(dec.undecodable.is_some());
    assert!(dec.text.contains('\u{fffd}'));

    // Multiple -encoding options: last one wins (US-ASCII overridden by ISO-8859-1).
    let latin1_wins =
        b"//! options: -encoding US-ASCII\n//! options: -encoding ISO-8859-1\nclass A { // \xe9\n}\n";
    let dec_latin1 = decode_fixture(latin1_wins);
    assert!(dec_latin1.undecodable.is_none());
    assert!(dec_latin1.text.contains('é'));

    // Last -encoding US-ASCII rejects high byte 0xe9 as undecodable.
    let ascii_wins =
        b"//! options: -encoding ISO-8859-1 -encoding US-ASCII\nclass A { // \xe9\n}\n";
    let dec_ascii = decode_fixture(ascii_wins);
    assert!(dec_ascii.undecodable.is_some());
    assert!(dec_ascii.text.contains('\u{fffd}'));

    // UTF-16LE fixture with BOM decodes cleanly via -encoding UTF-16LE.
    let mut utf16 = vec![0xFFu8, 0xFEu8];
    for u in "//! options: -encoding UTF-16LE\nclass Utf16 {}\n".encode_utf16() {
        utf16.extend_from_slice(&u.to_le_bytes());
    }
    let dec_u16 = decode_fixture(&utf16);
    assert!(dec_u16.undecodable.is_none());
    assert!(dec_u16.text.contains("class Utf16"));

    // read_fixture reads valid file and returns IO error on missing path.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Sample.java");
    fs::write(&file, latin1_wins).unwrap();
    let text = read_fixture(&file).unwrap();
    assert!(text.contains('é'));
    assert!(read_fixture(&dir.path().join("missing.java")).is_err());
}

#[test]
fn module_options_output_dir_preserves_compilations_and_overrides_default() {
    let source = "\
//! options: -d out/default
//! module-options: :a -d out/a
//! expect: none
// ===== file: a/A.java =====
// MODULE: :a
class A {}
// ===== file: b/B.java =====
// MODULE: :b -> :a
class B {}
";
    let writer = GoldWriter::try_new(source, "MultiOut.java", Language::Java)
        .expect("valid multi-module fixture with -d");
    let db = writer.test_db().db();
    let fc = vlie_salsa::Db::file_compilations(db)
        .expect("multi-module fixture with -d populates FileCompilations");
    let id_a = vlie_salsa::CompilationId {
        module: ":a".into(),
        name: "main".into(),
    };
    let id_b = vlie_salsa::CompilationId {
        module: ":b".into(),
        name: "main".into(),
    };
    let comp_a = fc.compilations(db).get(&id_a).expect("compilation for :a");
    let comp_b = fc.compilations(db).get(&id_b).expect("compilation for :b");
    assert_eq!(comp_a.class_output_dir.as_deref(), Some(Path::new("out/a")));
    assert_eq!(
        comp_b.class_output_dir.as_deref(),
        Some(Path::new("out/default"))
    );
    assert_eq!(comp_b.depends_on, vec![id_a]);
}

#[test]
fn global_output_dir_preserves_kotlin_module_compilations_and_edges() {
    let source = "\
//! options: -d out/shared
//! expect: none
// ===== file: common/Common.kt =====
// MODULE: :common
class Common
// ===== file: jvm/Jvm.kt =====
// MODULE: :jvm -> friend::common, refines::common
class Jvm
";
    let writer = GoldWriter::try_new(source, "KotlinOut.kt", Language::Kotlin)
        .expect("valid multi-module Kotlin fixture with -d");
    let db = writer.test_db().db();
    let fc = vlie_salsa::Db::file_compilations(db)
        .expect("Kotlin multi-module fixture populates FileCompilations");
    let id_common = vlie_salsa::CompilationId {
        module: ":common".into(),
        name: "main".into(),
    };
    let id_jvm = vlie_salsa::CompilationId {
        module: ":jvm".into(),
        name: "main".into(),
    };
    let comp_common = fc
        .compilations(db)
        .get(&id_common)
        .expect("compilation for :common");
    let comp_jvm = fc
        .compilations(db)
        .get(&id_jvm)
        .expect("compilation for :jvm");
    assert_eq!(
        comp_common.class_output_dir.as_deref(),
        Some(Path::new("out/shared"))
    );
    assert_eq!(
        comp_jvm.class_output_dir.as_deref(),
        Some(Path::new("out/shared"))
    );
    assert_eq!(comp_jvm.friend_compilations, vec![id_common.clone()]);
    assert_eq!(comp_jvm.kmp_depends_on, vec![id_common]);
}

const MAIN: &str = "// ===== file: a/module-info.java =====\n// MODULE: :a ->\nmodule a {}\n";
const TEST: &str =
    "// ===== file: checks/a/module-info.java =====\n// MODULE: :t -> :a\nmodule a {}\n";

fn load_module_fixture(source: &str) -> Result<GoldWriter, String> {
    GoldWriter::try_new(source, "module-info.java", Language::Java).map_err(|e| e.message)
}

#[test]
fn a_complete_graph_marks_the_named_compilation_alone() {
    let gold = load_module_fixture(&format!("//! test-modules: :t\n{MAIN}{TEST}")).unwrap();
    let db = gold.test_db().db();
    let compilations = vlie_salsa::Db::file_compilations(db).unwrap();
    let marked: Vec<bool> = (0..gold.files().len())
        .map(|i| vlie_salsa::is_test_source(db, gold.source_file(i).file_id(db)))
        .collect();
    assert_eq!(marked, [false, true]);
    let names: Vec<SmolStr> = compilations
        .compilations(db)
        .keys()
        .map(|id| id.module.clone())
        .collect();
    assert_eq!(names, [":a", ":t"]);

    let fixture_path = vlie_gold::layer::workspace_root().join(
        "tests/diagnostics/java/06-resolution/UnresolvedTypeRef_module_import_of_own_test_descriptor_negative.java",
    );
    let gold = load_module_fixture(&fs::read_to_string(&fixture_path).unwrap()).unwrap();
    let db = gold.test_db().db();
    let marked: Vec<bool> = (0..gold.files().len())
        .map(|i| vlie_salsa::is_test_source(db, gold.source_file(i).file_id(db)))
        .collect();
    assert_eq!(marked, [false, false, false, true, true]);
}

#[test]
fn a_marking_the_verdict_would_not_compile_is_rejected() {
    for (source, reason) in [
        (
            format!("//! test-modules: :u\n{MAIN}{TEST}"),
            "no file is of",
        ),
        (
            format!("//! test-modules: :t\n//! module-source-path: none\n{MAIN}{TEST}"),
            "`module-source-path: none`",
        ),
        (
            format!("//! test-modules: :t\n{}{TEST}", MAIN.replace(" ->", "")),
            "complete build-module graph",
        ),
        (
            format!("//! test-modules: :t\n{MAIN}{}", TEST.replace(":a", ":c")),
            "\":c\", which no file belongs to",
        ),
        (
            format!(
                "//! test-modules: :t\n{}{TEST}",
                MAIN.replace(" ->", " -> :t")
            ),
            "complete build-module graph",
        ),
        (
            format!(
                "//! test-modules: :t\n\
                 // ===== file: patcharchive/a/p/P.java =====\npackage p; class P {{}}\n\
                 {MAIN}{TEST}"
            ),
            "`patcharchive/`",
        ),
    ] {
        let message = load_module_fixture(&source).err().unwrap_or_default();
        assert!(message.contains(reason), "input: {source}\ngot: {message}");
    }
}

#[test]
fn gold_writer_helpers_and_configuration_headers_cover_remaining_paths() {
    // Unknown module in module-options: and no-stdlib-modules:.
    assert!(rejection("//! module-options: :ghost -nowarn\nclass A {}\n").contains(":ghost"));
    assert!(rejection("//! no-stdlib-modules: :ghost\nclass A {}\n").contains(":ghost"));

    // workspace-classpath: no-jdk removes platform jars; no-stdlib removes Kotlin stdlib.
    let no_jdk = GoldWriter::try_new(
        "//! workspace-classpath: no-jdk\nclass A {}\n",
        "A.java",
        Language::Java,
    )
    .unwrap();
    let db = no_jdk.test_db().db();
    assert!(
        db.classpath()
            .unwrap()
            .jars(db)
            .iter()
            .all(|jar| !jar.jdk_platform)
    );

    let no_stdlib = GoldWriter::try_new(
        "//! workspace-classpath: no-stdlib\nclass K\n",
        "K.kt",
        Language::Kotlin,
    )
    .unwrap();
    let db = no_stdlib.test_db().db();
    assert!(db.classpath().unwrap().jars(db).iter().all(|jar| {
        vlie_binary_archives::inspect_kotlin_stdlib(&jar.path)
            != vlie_binary_archives::StdlibAvailability::Readable
    }));

    // Project file (`lombok.config`), sourcepath/, label, logical_path, set_file_text,
    // start_of, locate, starts_on_significant_token, with_diagnostics, finish.
    let source = "\
//! enable: J50002
//! disable: K46001
//! lint-exclude: gen/**
//! lint-override: src/** J50002=hint
// ===== file: lombok.config =====
config.stopBubbling = true
// ===== file: sourcepath/sp/Helper.java =====
package sp; public class Helper {}
// ===== file: A.java =====
   class A { int x; }
";
    let mut writer = GoldWriter::try_new(source, "Multi.java", Language::Java).unwrap();
    assert_eq!(writer.label(0), None);
    assert_eq!(writer.logical_path(0), "A.java");
    assert_eq!(writer.primary_language(), Language::Java);
    assert_eq!(writer.header().enable.len(), 1);

    // Range 0..8 starts on leading whitespace before `class` -> not significant;
    // range 3..8 starts on `class` -> significant; out-of-bounds point -> false.
    let trivia_diag = Diagnostic::new(
        DiagnosticKind::UnresolvedName,
        TextRange::new(TextSize::from(0), TextSize::from(8)),
    );
    let sig_diag = Diagnostic::new(
        DiagnosticKind::UnresolvedName,
        TextRange::new(TextSize::from(3), TextSize::from(8)),
    );
    let eof_diag = Diagnostic::at_point(DiagnosticKind::UnresolvedName, TextSize::from(999));
    assert!(!writer.starts_on_significant_token(&trivia_diag));
    assert!(writer.starts_on_significant_token(&sig_diag));
    assert!(!writer.starts_on_significant_token(&eof_diag));
    assert_eq!(
        writer.start_of(&sig_diag),
        LineCol {
            line: 10,
            column: 4
        }
    );
    let located = writer.locate(0, &sig_diag);
    assert_eq!(located.start_line, 10);

    writer.set_file_text(0, "class A { int y; }\n");
    let finished = writer.with_diagnostics([sig_diag]).finish();
    assert!(finished.contains("## Source\n"));
    assert!(finished.contains("## Diagnostics\n"));
}

#[test]
fn kotlin_output_archive_belongs_to_named_compilation() {
    let source = include_str!(
        "../../../../diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_refining_output_identity.kt"
    );
    let writer = GoldWriter::try_new(source, "KotlinOutput.kt", Language::Kotlin)
        .expect("valid Kotlin output archive fixture");
    let db = writer.test_db().db();
    let fc = vlie_salsa::Db::file_compilations(db).expect("module compilations");
    let id = |module: &str| vlie_salsa::CompilationId {
        module: module.into(),
        name: "main".into(),
    };
    let compilations = fc.compilations(db);
    let outputs = &compilations[&id("jvmMain")].kotlin_output_dirs;
    assert_eq!(outputs.len(), 1);
    assert_eq!(outputs[0].file_name().unwrap(), "platform-output.jar");
    assert!(outputs[0].is_file());
    assert!(
        compilations[&id("commonMain")]
            .kotlin_output_dirs
            .is_empty()
    );
    assert!(compilations[&id("client")].kotlin_output_dirs.is_empty());
    for malformed in [
        source.replace("kotlin-output: jvmMain", "kotlin-output: absent"),
        source.replace(
            "kotlin-output: jvmMain platform-output.jar",
            "kotlin-output: jvmMain unknown.jar",
        ),
    ] {
        assert!(GoldWriter::try_new(&malformed, "KotlinOutput.kt", Language::Kotlin).is_err());
    }
}
