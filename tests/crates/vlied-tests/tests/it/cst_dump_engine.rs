// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::Write;
use vlied_engine::cst_dump::{DumpCstError, dump_cst};

fn dump(name: &str, bytes: &[u8]) -> Result<serde_json::Value, DumpCstError> {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).expect("write file");
    let mut out = Vec::new();
    dump_cst(&path, &mut out)?;
    Ok(serde_json::from_slice(&out).expect("valid JSON"))
}

#[test]
fn an_exact_small_tree_keeps_child_order_and_token_ranges() {
    let tree = dump("A.kt", b"val x\n").expect("dump");
    let rendered = tree.to_string();
    assert!(rendered.starts_with(r#"{"children":["#), "{rendered}");
    let leaves = leaf_ranges(&tree);
    assert_eq!(leaves.first().map(|l| l.0), Some(0));
    assert!(leaves.windows(2).all(|w| w[0].1 == w[1].0), "{leaves:?}");
    assert_eq!(leaves.last().map(|l| l.1), Some(6));
}

fn leaf_ranges(node: &serde_json::Value) -> Vec<(u64, u64)> {
    let children = node["children"].as_array().expect("children");
    if children.is_empty() {
        return vec![(
            node["start"].as_u64().expect("start"),
            node["end"].as_u64().expect("end"),
        )];
    }
    children.iter().flat_map(leaf_ranges).collect()
}

#[test]
fn a_bom_is_not_part_of_the_offsets() {
    let tree = dump("A.java", b"\xEF\xBB\xBFclass A { }").expect("dump");
    assert_eq!(tree["start"], 0);
    assert_eq!(tree["end"], 11);
}

#[test]
fn module_info_and_kotlin_script_parse_by_name() {
    let module = dump("module-info.java", b"module m { }\n").expect("module");
    assert_eq!(module["end"], 13);
    let script = dump("build.gradle.kts", b"val x = 1\n").expect("script");
    assert_eq!(script["end"], 10);
    let statement = dump("build.gradle.kts", b"println(1)\n").expect("script");
    assert_eq!(
        statement["children"][0]["kind"], "KT_CALL_EXPR",
        "{statement}"
    );
}

#[test]
fn binary_input_is_undecodable() {
    let err = dump("A.java", b"class A { }\0").expect_err("binary");
    assert!(matches!(err, DumpCstError::Undecodable(_)), "{err}");
}

#[test]
fn an_empty_file_dumps_an_empty_tree() {
    let tree = dump("A.java", b"").expect("dump");
    assert_eq!(tree["end"], 0);
}

#[test]
fn missing_file_returns_read_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("Missing.java");
    let mut out = Vec::new();
    let err = dump_cst(&missing, &mut out).expect_err("missing");
    assert!(matches!(err, DumpCstError::Read { .. }), "{err}");
    assert!(out.is_empty());
}

#[test]
fn unsupported_extension_returns_unsupported_language_without_reading() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing_txt = dir.path().join("notes.txt");
    let mut out = Vec::new();
    let err = dump_cst(&missing_txt, &mut out).expect_err("unsupported");
    assert!(matches!(err, DumpCstError::UnsupportedLanguage(_)), "{err}");
    assert!(out.is_empty());
}

#[test]
fn failing_writer_returns_write_error() {
    struct FailingWriter;
    impl Write for FailingWriter {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("A.java");
    std::fs::write(&path, "class A {}\n").expect("write");
    let err = dump_cst(&path, &mut FailingWriter).expect_err("write error");
    assert!(matches!(err, DumpCstError::Write(_)), "{err}");
}

#[test]
fn invalid_utf8_is_undecodable() {
    let err = dump("A.java", b"class A { \xff }").expect_err("invalid utf-8");
    assert!(matches!(err, DumpCstError::Undecodable(_)), "{err}");
}

#[test]
fn varied_java_and_kotlin_inputs_produce_valid_lossless_json_trees() {
    let dir = tempfile::tempdir().expect("tempdir");
    let check_case = |name: &str, text: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, text.as_bytes()).expect("write file");
        let mut out = Vec::new();
        dump_cst(&path, &mut out).expect(name);
        let tree: serde_json::Value = serde_json::from_slice(&out).expect("valid JSON");
        let len = text.len() as u64;
        assert_eq!(tree["start"].as_u64(), Some(0), "{name}");
        assert_eq!(tree["end"].as_u64(), Some(len), "{name}");
        if len > 0 {
            let leaves = leaf_ranges(&tree);
            assert_eq!(leaves.first().map(|l| l.0), Some(0), "{name}: {leaves:?}");
            assert!(
                leaves.windows(2).all(|w| w[0].1 == w[1].0),
                "{name}: {leaves:?}"
            );
            assert_eq!(leaves.last().map(|l| l.1), Some(len), "{name}: {leaves:?}");
        }
    };

    for (name, text) in [
        ("Empty.java", ""),
        ("Simple.java", "package p;\nclass A { int x = 1 + 2; }\n"),
        ("Broken.java", "class Broken { void f( { }\n"),
        ("Unicode.java", "class U { String s = \"héllo 🚀\"; }\n"),
        ("Simple.kt", "package p\nfun f(x: Int) = x + 1\n"),
        ("Broken.kt", "fun broken( = )\n"),
        ("build.gradle.kts", "plugins { id(\"java\") }\n"),
    ] {
        check_case(name, text);
    }

    let java_headers = ["", "package p.q;\n", "import java.util.*;\n"];
    let java_bodies = [
        "class C { int x = 1 + 2; }\n",
        "/* block */ class D { String s = \"héllo 🚀\"; }\n",
        "// line comment\ninterface I { void m(int a); }\n",
        "record R(int a, String b) {}\n",
        "class Broken { void f( { int x = ; }\n",
        "@Deprecated class E { String s = \"unterminated\n",
    ];
    let kt_headers = ["", "package p.q\n", "import kotlin.collections.*\n"];
    let kt_bodies = [
        "class C(val x: Int) { fun f() = x + 1 }\n",
        "object O { val s = \"héllo 🚀\" }\n",
        "/* nested /* comment */ */ fun g(a: String) = \"$a\"\n",
        "// line comment\ndata class D(val n: Int)\n",
        "fun broken( = ) { val x =\n",
        "val trailing = listOf(1, 2, \"unterminated\n",
    ];

    let mut state: u64 = 0xC57D_0000_5EED_4242;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };

    for i in 0..40 {
        let is_java = (next() & 1) == 0;
        let mut src = String::new();
        let name = if is_java {
            src.push_str(java_headers[(next() as usize) % java_headers.len()]);
            let count = 1 + ((next() as usize) % 3);
            for _ in 0..count {
                src.push_str(java_bodies[(next() as usize) % java_bodies.len()]);
            }
            format!("Gen{i}.java")
        } else {
            src.push_str(kt_headers[(next() as usize) % kt_headers.len()]);
            let count = 1 + ((next() as usize) % 3);
            for _ in 0..count {
                src.push_str(kt_bodies[(next() as usize) % kt_bodies.len()]);
            }
            if (next() % 5) == 0 {
                format!("gen_{i}.kts")
            } else {
                format!("Gen{i}.kt")
            }
        };
        check_case(&name, &src);
    }
}
