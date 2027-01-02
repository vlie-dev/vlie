// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use vlied_output::output::path_translation::PathTranslator;

fn roots(mappings: &[(&str, &str)]) -> PathTranslator {
    PathTranslator::from_spellings(mappings.iter().copied())
}

/// Checks `cases` as a bare path, within text, within escaped text and as a JSON value.
fn check(daemon: &str, client: &str, cases: &[(&str, &str)]) {
    let roots = roots(&[(daemon, client)]);
    for (path, expected) in cases {
        assert_eq!(roots.text(path), *expected, "{path}");
        assert_eq!(
            roots.text(&format!("can't read {path}: denied")),
            format!("can't read {expected}: denied")
        );
        let quoted = |text: &str| format!("read {} twice\n", Value::from(text));
        assert_eq!(roots.text(&quoted(path)), quoted(expected));
        let record = |path: &str| {
            serde_json::json!({
                "file": path, "newText": path, "message": format!("in '{path}'"),
            })
        };
        let mut value = record(path);
        roots.json(&mut value);
        let mut wanted = record(expected);
        wanted["newText"] = Value::from(*path);
        assert_eq!(value, wanted);
    }
}

/// A Windows client gets its own root with the separators that the output has.
#[test]
fn translates_each_spelling_of_a_windows_root() {
    check(
        r"\\?\D:\work\a",
        r"C:\ws",
        &[
            (r"\\?\D:\work\a\b\A.java", r"C:\ws\b\A.java"),
            (r"\\?\D:/work/a/b/A.java", "C:/ws/b/A.java"),
            ("//?/D:/work/a/b/A.java", "C:/ws/b/A.java"),
            (r"D:\work\a\b\A.java", r"C:\ws\b\A.java"),
            ("d:/Work/a/b/A.java", "C:/ws/b/A.java"),
            (r"D:\work\a", r"C:\ws"),
            (r"D:\work\a-2\A.java", r"D:\work\a-2\A.java"),
            (r"E:\work\a\A.java", r"E:\work\a\A.java"),
        ],
    );
    check(
        r"\\?\UNC\host\share\a",
        r"\\client\ws",
        &[
            (r"\\?\UNC\host\share\a\b\K.kt", r"\\client\ws\b\K.kt"),
            (r"\\?\UNC\host\share/a/b/K.kt", "//client/ws/b/K.kt"),
            ("//?/UNC/host/share/a/b/K.kt", "//client/ws/b/K.kt"),
            (r"\\host\share\a\b\K.kt", r"\\client\ws\b\K.kt"),
            ("//host/share/a/b/K.kt", "//client/ws/b/K.kt"),
            (r"\\?\UNC\host\share/ab/K.kt", r"\\?\UNC\host\share/ab/K.kt"),
        ],
    );
}

/// On a POSIX client a backslash is part of a name, so no separator of the daemon stays.
#[test]
fn a_posix_client_gets_its_own_separators() {
    check(
        r"\\?\D:\work\a",
        "/ws",
        &[
            (r"\\?\D:\work\a\b\A.java", "/ws/b/A.java"),
            (r"\\?\D:/work/a/b/A.java", "/ws/b/A.java"),
            (r"D:\work\a\b\A.java", "/ws/b/A.java"),
            (r"D:/work/a\b\A.java", "/ws/b/A.java"),
            (
                r"D:\work\a\My Dir (1)\it's\A.java",
                "/ws/My Dir (1)/it's/A.java",
            ),
            (r"D:\work\a", "/ws"),
            (r"D:\work\ab\A.java", r"D:\work\ab\A.java"),
        ],
    );
    check(
        r"\\?\UNC\host\share\a",
        "/ws",
        &[
            (r"\\?\UNC\host\share\a\b\K.kt", "/ws/b/K.kt"),
            (r"\\?\UNC\host\share/a/b/K.kt", "/ws/b/K.kt"),
            (r"\\host\share\a\b\K.kt", "/ws/b/K.kt"),
        ],
    );
}

/// The path ends before other text whose backslashes mean something else.
#[test]
fn a_posix_client_keeps_backslashes_outside_the_path() {
    let roots = roots(&[(r"\\?\D:\w", "/ws"), (r"\\?\D:\lib", "/m2")]);
    for (text, expected) in [
        (r"D:\w\b\A.java:3: use '\n'", r"/ws/b/A.java:3: use '\n'"),
        (r"`D:\w\b\A.java` has \u0041", r"`/ws/b/A.java` has \u0041"),
        (r"D:\w\b\A.java holds '\t'", r"/ws/b/A.java holds '\t'"),
        (r"D:\w\b.jar;D:\lib\c.jar", "/ws/b.jar;/m2/c.jar"),
        (r"D:\w\b to E:\x\y", r"/ws/b to E:\x\y"),
        (r"D:\w\b and \\host\s\y", r"/ws/b and \\host\s\y"),
        (
            r#"{"a":"D:\\w\\b\\A.java\nD:\\w","#,
            r#"{"a":"/ws/b/A.java\n/ws","#,
        ),
        (r"E:\\nD:\\w", r"E:\\nD:\\w"),
    ] {
        assert_eq!(roots.text(text), expected);
    }
}

/// The root of a drive ends in a separator, and the client's root may too.
#[test]
fn a_whole_drive_is_joined_with_one_separator() {
    check(
        r"\\?\D:\",
        r"C:\ws",
        &[
            (r"\\?\D:\A.java", r"C:\ws\A.java"),
            (r"\\?\D:/b/A.java", "C:/ws/b/A.java"),
            (r"D:\b\A.java", r"C:\ws\b\A.java"),
            ("D:/A.java", "C:/ws/A.java"),
            (r"D:\", r"C:\ws"),
            (r"E:\A.java", r"E:\A.java"),
            ("D:A.java", "D:A.java"),
        ],
    );
    check(
        r"\\?\D:\",
        "/ws",
        &[
            (r"\\?\D:\b\A.java", "/ws/b/A.java"),
            (r"D:\A.java", "/ws/A.java"),
            (r"\\?\D:/A.java", "/ws/A.java"),
        ],
    );
    for (client, expected) in [("/", "/b/A.java"), (r"C:\", r"C:\b\A.java")] {
        check(r"\\?\D:\work", client, &[(r"D:\work\b\A.java", expected)]);
        check(r"\\?\D:\", client, &[(r"D:\b\A.java", expected)]);
    }
    check(
        r"\\?\UNC\host\share\",
        "/ws",
        &[
            (r"\\?\UNC\host\share\A.java", "/ws/A.java"),
            (r"\\?\UNC\host\share/b/A.java", "/ws/b/A.java"),
            (r"\\host\share2\A.java", r"\\host\share2\A.java"),
        ],
    );
    let nested = roots(&[(r"\\?\D:\", "/ws"), (r"\\?\D:\lib", "/m2")]);
    assert_eq!(nested.text(r"D:\lib\a.jar"), "/m2/a.jar");
    assert_eq!(nested.text(r"D:\libs\a.jar"), "/ws/libs/a.jar");
}

/// A Unix daemon keeps the backslashes of its names, also below `/`.
#[test]
fn a_unix_root_keeps_its_names() {
    check(
        "/",
        "/ws",
        &[
            ("/A.java", "/ws/A.java"),
            (r"/b\c/A.java", r"/ws/b\c/A.java"),
        ],
    );
    check("/w", "/", &[("/w/A.java", "/A.java"), ("/w2/A", "/w2/A")]);
    check(r"/w\x", "/ws", &[(r"/w\x/b\c", r"/ws/b\c")]);
    let whole = roots(&[("/", "/ws")]);
    for text in ["see https://example.com/a", "int a; // note"] {
        assert_eq!(whole.text(text), text);
    }
}

/// Explicit relative spellings have literal, case-sensitive component boundaries.
#[test]
fn a_relative_prefix_is_matched_literally() {
    check(
        "relative/path",
        "/client",
        &[
            ("relative/path/A.java", "/client/A.java"),
            ("relative/path", "/client"),
            ("relative/pathology/A.java", "relative/pathology/A.java"),
            ("relative/Path/A.java", "relative/Path/A.java"),
            ("other/relative/path/A.java", "other/relative/path/A.java"),
        ],
    );
    check(
        r"\relative",
        "/client",
        &[
            (r"\relative/A.java", "/client/A.java"),
            (r"\Relative/A.java", r"\Relative/A.java"),
            (r"\relative2/A.java", r"\relative2/A.java"),
        ],
    );
    let nested = roots(&[("relative/path", "/client"), ("relative/path/lib", "/libs")]);
    assert_eq!(nested.text("relative/path/lib/A.java"), "/libs/A.java");
    assert_eq!(
        nested.text("relative/path/libs/A.java"),
        "/client/libs/A.java"
    );
    let empty = roots(&[("", "/client")]);
    assert!(empty.is_empty());
    assert_eq!(empty.text("relative/path/A.java"), "relative/path/A.java");
}

/// The URI of a drive or of `/` ends in the separator that its paths go on with.
#[test]
fn a_whole_drive_is_translated_in_uris() {
    let uri = |daemon: &str, client: &str| PathTranslator::from_spellings([(daemon, client)]);
    for (daemon, client, text, expected) in [
        (
            "file:///D:/",
            "file:///ws",
            "file:///D:/A.java",
            "file:///ws/A.java",
        ),
        (
            "file:///",
            "file:///ws",
            "file:///A.java",
            "file:///ws/A.java",
        ),
        (
            "file:///w",
            "file:///",
            "file:///w/A.java",
            "file:///A.java",
        ),
        (
            "file:///D:/",
            "file:///ws",
            "file:///E:/A.java",
            "file:///E:/A.java",
        ),
        (
            "file:///D:/dir",
            "file:///ws",
            "file:///D:/directory/A.java",
            "file:///D:/directory/A.java",
        ),
    ] {
        assert_eq!(uri(daemon, client).text(text), expected);
    }
}
