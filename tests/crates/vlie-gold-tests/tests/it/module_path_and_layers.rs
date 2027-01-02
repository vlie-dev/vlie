// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use vlie_core::Language;
use vlie_gold::{GoldWriter, hir, infer, lex_parse, module_path, resolve};
use vlie_salsa::TestDb;

#[test]
fn a_prebuilt_jar_that_spells_no_bytes_is_rejected() {
    for content in ["not hexadecimal\n", "504\n"] {
        let source = format!(
            "// ===== file: classpath/prebuilt.jar =====\n{content}\
             // ===== file: A.java =====\nclass A {{}}\n"
        );
        let error = GoldWriter::try_new(&source, "A.java", Language::Java)
            .err()
            .expect("invalid hex prebuilt jar must fail");
        assert_eq!(error.message, "prebuilt.jar spells no hexadecimal bytes");
    }
}

#[test]
fn a_prebuilt_jar_is_written_and_repaired_via_gold_writer() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let payload = [b"PK\x03\x04".as_slice(), &nanos.to_le_bytes()].concat();
    let hex: String = payload.iter().map(|b| format!("{b:02x}")).collect();
    let source = format!(
        "// ===== file: classpath/prebuilt.jar =====\n{hex}\n\
         // ===== file: A.java =====\nclass A {{}}\n"
    );
    let writer = GoldWriter::try_new(&source, "A.java", Language::Java).unwrap();
    let db = writer.test_db().db();
    let jar = db
        .classpath()
        .unwrap()
        .jars(db)
        .iter()
        .find(|j| j.path.file_name().is_some_and(|n| n == "prebuilt.jar"))
        .unwrap()
        .path
        .clone();
    assert_eq!(fs::read(&jar).unwrap(), payload);
    fs::write(&jar, b"truncated").unwrap();
    let _writer2 = GoldWriter::try_new(&source, "A.java", Language::Java).unwrap();
    assert_eq!(fs::read(&jar).unwrap(), payload);
    let _ = fs::remove_dir_all(jar.parent().unwrap());
}

#[test]
fn a_reused_class_directory_is_repaired_and_concurrently_safe() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let payload = b"\xca\xfe\xba\xbe\x00\x00\x00\x45repaired-class-dir-test";
    let hex: String = payload.iter().map(|b| format!("{b:02x}")).collect();
    let rel = format!("p/Repair_{nanos}.class");
    let source = format!(
        "// ===== file: classfiles/{rel} =====\n{hex}\n\
         // ===== file: A.java =====\nclass A {{}}\n"
    );
    let writer = GoldWriter::try_new(&source, "A.java", Language::Java).unwrap();
    let db = writer.test_db().db();
    let class_dir = db
        .classpath()
        .unwrap()
        .jars(db)
        .iter()
        .find(|j| j.path.join(&rel).is_file())
        .unwrap()
        .path
        .clone();
    let class_file = class_dir.join(&rel);
    fs::remove_file(&class_file).unwrap();
    let _ = GoldWriter::try_new(&source, "A.java", Language::Java).unwrap();
    assert_eq!(fs::read(&class_file).unwrap(), payload);
    fs::write(&class_file, b"stale").unwrap();
    let _ = GoldWriter::try_new(&source, "A.java", Language::Java).unwrap();
    assert_eq!(fs::read(&class_file).unwrap(), payload);

    // Concurrent publication on a fresh class directory stays complete.
    let rel_c = format!("p/Concurrent_{nanos}.class");
    let source_c = format!(
        "// ===== file: classfiles/{rel_c} =====\n{hex}\n\
         // ===== file: A.java =====\nclass A {{}}\n"
    );
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let src = source_c.clone();
            let rel_c = rel_c.clone();
            std::thread::spawn(move || {
                let w = GoldWriter::try_new(&src, "A.java", Language::Java).unwrap();
                let db = w.test_db().db();
                let dir = db
                    .classpath()
                    .unwrap()
                    .jars(db)
                    .iter()
                    .find(|j| j.path.join(&rel_c).is_file())
                    .unwrap()
                    .path
                    .clone();
                assert_eq!(fs::read(dir.join(&rel_c)).unwrap(), payload);
                dir
            })
        })
        .collect();
    let mut last_dir = None;
    for h in handles {
        last_dir = Some(h.join().unwrap());
    }
    if let Some(d) = last_dir {
        let _ = fs::remove_dir_all(d);
    }
    let _ = fs::remove_dir_all(class_dir);
}

#[test]
fn every_constructor_of_a_java_class_is_rendered() {
    let source = "class C { C() {} C(int a) {} C(int a, int b) {} }";
    let writer = GoldWriter::new(source, "C.java", Language::Java);
    let functions = hir::collect_java_functions(writer.test_db(), writer.primary_file());
    assert_eq!(functions.len(), 3);
}

#[test]
fn later_body_gold_uses_file_offsets() {
    for (language, source) in [
        (
            Language::Java,
            "class C { int first() { return 1; } int later() { return 42; } }",
        ),
        (Language::Kotlin, "fun first() = 1\nfun later() = 42"),
    ] {
        let mut db = TestDb::new();
        let (file, id) = db.add_file_lang(source, language);
        db.seal_workspace();
        let (_, sections) = infer::run(&db, file, id, language, source);
        let section = sections
            .iter()
            .find(|section| section.contains("later"))
            .expect("later inference");
        let end = source.find("42").unwrap() + 2;
        assert!(
            section.lines().any(|line| {
                line.contains(&format!("..{end}"))
                    && line.contains("42")
                    && line.contains("Literal")
            }),
            "{section}"
        );
        let (_, hir_sections) = hir::run(&db, file, language);
        let section = hir_sections
            .iter()
            .find(|section| section.contains("## HIR") && section.contains("later"))
            .expect("later HIR");
        assert!(section.contains(&format!("..{end}, kind:")), "{section}");
    }
}

#[test]
fn lexer_section_renders_aligned_rows_and_preserves_lossless_source() {
    let java_source = "class A {}\t// 😀\n";
    let java_section =
        lex_parse::lexer_section(java_source, Language::Java, Some("A.java"), "A.java");
    let expected_java = concat!(
        "\n## Lexer [A.java]\n",
        "CLASS_KW                     5  \"class\"\n",
        "WHITESPACE                   1  \" \"\n",
        "IDENT                        1  \"A\"\n",
        "WHITESPACE                   1  \" \"\n",
        "L_BRACE                      1  \"{\"\n",
        "R_BRACE                      1  \"}\"\n",
        "WHITESPACE                   1  \"\\t\"\n",
        "LINE_COMMENT                 7  \"// 😀\"\n",
        "NEWLINE                      1  \"\\n\"\n",
    );
    assert_eq!(java_section, expected_java);

    let kt_source = "fun f() = 1\n";
    let kt_section = lex_parse::lexer_section(kt_source, Language::Kotlin, None, "F.kt");
    let expected_kt = concat!(
        "\n## Lexer\n",
        "KT_FUN_KW                    3  \"fun\"\n",
        "WHITESPACE                   1  \" \"\n",
        "IDENT                        1  \"f\"\n",
        "L_PAREN                      1  \"(\"\n",
        "R_PAREN                      1  \")\"\n",
        "WHITESPACE                   1  \" \"\n",
        "EQ                           1  \"=\"\n",
        "WHITESPACE                   1  \" \"\n",
        "INT_LITERAL                  1  \"1\"\n",
        "NEWLINE                      1  \"\\n\"\n",
    );
    assert_eq!(kt_section, expected_kt);

    // Every rendered row is aligned (`KIND` left-padded to 24, `LEN` right-padded
    // to 5, two spaces, quoted text) and reconstructs the exact input bytes.
    for (source, section) in [(java_source, &java_section), (kt_source, &kt_section)] {
        let mut total_bytes = 0usize;
        let mut rebuilt = String::new();
        for row in section.lines().skip(2) {
            assert_eq!(
                row.as_bytes().get(32),
                Some(&b'"'),
                "misaligned token row: {row:?}"
            );
            let len: usize = row[25..30].trim().parse().expect("token byte length");
            assert!(len > 0, "empty token row: {row:?}");
            let quoted = &row[32..];
            let escaped = quoted
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
                .expect("quoted token text");
            let unescaped = escaped
                .replace("\\n", "\n")
                .replace("\\r", "\r")
                .replace("\\t", "\t");
            assert_eq!(unescaped.len(), len, "row length mismatch: {row:?}");
            total_bytes += len;
            rebuilt.push_str(&unescaped);
        }
        assert_eq!(total_bytes, source.len());
        assert_eq!(rebuilt, source);
    }

    let err_section =
        lex_parse::lexer_section("int x = #;\n", Language::Java, None, "Invalid.java");
    assert!(
        err_section.contains("\n## Lexer diagnostics\n")
            && err_section.contains("ERROR                        1  \"#\"\n"),
        "{err_section}"
    );
}

#[test]
fn a_jar_built_by_another_jdk_is_not_reused() {
    assert!(module_path::build_jars(&[]).unwrap().is_empty());

    #[cfg(unix)]
    {
        use std::path::{Path, PathBuf};
        use std::process::Command;

        let files = vlie_fixtures::split_multi_file_fixture(
            "// ===== file: modulepath/a/META-INF/services/example.A =====\nA\n\
             // ===== file: modulepath/b/META-INF/services/example.B =====\nB\n",
            Language::Java,
        );
        if let Ok(out_file) = std::env::var("VLIE_GOLD_TEST_JAR_KEY_OUT") {
            let result = module_path::build_jars(&files);
            match result {
                Ok(entries) => {
                    let lines: Vec<String> = entries
                        .iter()
                        .map(|entry| format!("{}", entry.path.display()))
                        .collect();
                    fs::write(&out_file, lines.join("\n")).unwrap();
                }
                Err(error) => {
                    fs::write(&out_file, format!("ERR:{error}")).unwrap();
                }
            }
            return;
        }

        let root = tempfile::tempdir().unwrap();
        let make_jdk = |name: &str, release: &str, jar_script: &[u8]| -> PathBuf {
            let home = root.path().join(name);
            fs::create_dir_all(home.join("lib")).unwrap();
            fs::create_dir_all(home.join("bin")).unwrap();
            fs::write(home.join("lib/modules"), b"").unwrap();
            fs::write(home.join("release"), release).unwrap();
            vlie_test_support::write_executable(home.join("bin/jar"), jar_script).unwrap();
            home
        };
        let stub_jar = br#"#!/bin/sh
while [ "$#" -gt 0 ]; do
    if [ "$1" = "--file" ]; then
        printf 'PK' > "$2"
        exit 0
    fi
    shift
done
exit 1
"#;
        let failing_jar = b"#!/bin/sh\necho 'jar boom' >&2\nexit 1\n";
        let home_a = make_jdk("a", "JAVA_VERSION=\"25\"\n", stub_jar);
        let home_b = make_jdk("b", "JAVA_VERSION=\"25\"\n", stub_jar);
        let home_fail = make_jdk("fail", "JAVA_VERSION=\"25\"\n", failing_jar);

        let exe = std::env::current_exe().unwrap();
        let out_file = root.path().join("jars.out");
        let run_with = |home: &Path| -> String {
            let output = Command::new(&exe)
                .args([
                    "--exact",
                    "module_path_and_layers::a_jar_built_by_another_jdk_is_not_reused",
                ])
                .env("JAVA_HOME", home)
                .env("VLIE_GOLD_TEST_JAR_KEY_OUT", &out_file)
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success(),
                "subprocess failed:\nstdout:\n{stdout}\nstderr:\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(
                stdout.contains("1 passed"),
                "subprocess did not execute the exact test:\n{stdout}"
            );
            fs::read_to_string(&out_file).unwrap()
        };

        let parse_paths = |raw: &str| -> Vec<PathBuf> { raw.lines().map(PathBuf::from).collect() };
        let first = parse_paths(&run_with(&home_a));
        let repeated = parse_paths(&run_with(&home_a));
        let other = parse_paths(&run_with(&home_b));
        assert_eq!(first.len(), 2);
        assert_eq!(
            repeated, first,
            "identical JDK home and release must reuse cache"
        );
        assert_ne!(
            other[0], first[0],
            "another JDK home must not reuse cached jar"
        );
        assert_ne!(
            other[1], first[1],
            "dependent jar must not reuse cached jar across JDKs"
        );

        // Rewriting `release` in place simulates an in-place JDK upgrade.
        fs::write(home_a.join("release"), "JAVA_VERSION=\"27\"\n").unwrap();
        let upgraded = parse_paths(&run_with(&home_a));
        assert_ne!(
            upgraded[0], first[0],
            "in-place JDK release upgrade must not reuse cached jar"
        );
        assert_ne!(upgraded[1], first[1]);

        let failure = run_with(&home_fail);
        assert!(
            failure.starts_with("ERR:")
                && failure.contains("failed:")
                && failure.contains("jar boom"),
            "{failure}"
        );

        for path in first.into_iter().chain(other).chain(upgraded) {
            if let Some(dir) = path.parent() {
                let _ = fs::remove_dir_all(dir);
            }
        }
    }
}

#[test]
fn lex_parse_resolve_and_pipeline_builders_render_java_and_kotlin_sections() {
    // lex_parse::lexer_section and lex_parse::cst_layer for Full, Diet, Both.
    let lex = lex_parse::lexer_section("class A {}\n", Language::Java, Some("A.java"), "A.java");
    assert!(lex.contains("## Lexer [A.java]"), "{lex}");
    let lex_kt = lex_parse::lexer_section("fun f() = 1\n", Language::Kotlin, None, "F.kt");
    assert!(lex_kt.contains("## Lexer\n"));

    for header in ["//! cst: full\n", "//! cst: diet\n", "//! cst: both\n"] {
        let writer =
            GoldWriter::try_new(&format!("{header}class A {{}}\n"), "A.java", Language::Java)
                .unwrap();
        let cst = lex_parse::cst_layer(&writer);
        assert!(cst.contains("## CST"), "{header}: {cst}");
    }

    // Full pipeline GoldWriter builder chain (lex_parse + hir + infer + import_map + resolution + visible_names).
    let java_writer = GoldWriter::new(
        "import java.util.List;\nclass A { List<String> xs; int test() { int y = 1; return y; } }\n",
        "A.java",
        Language::Java,
    );
    let rendered = java_writer
        .lex_parse()
        .hir()
        .infer()
        .import_map()
        .resolution()
        .visible_names()
        .finish();
    for heading in [
        "## Source",
        "## Lexer",
        "## CST",
        "## HIR",
        "## Inference",
        "## FileImportMap",
        "## Resolution",
        "## VisibleNames",
    ] {
        assert!(
            rendered.contains(heading),
            "missing {heading} in:\n{rendered}"
        );
    }

    // Kotlin type alias rendering via resolve::run_type_aliases.
    let kt_writer = GoldWriter::new(
        "typealias MyList = List<String>\nfun f(x: MyList) = x\n",
        "Alias.kt",
        Language::Kotlin,
    );
    let aliases = resolve::run_type_aliases(kt_writer.test_db(), kt_writer.primary_file());
    assert!(aliases.contains("MyList"), "{aliases}");
}
