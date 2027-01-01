// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The libraries a Kotlin compiler test (`--kotlin-testdata`) compiles
//! against besides its dependency modules (REQ-9707, REQ-9723): the Kotlin
//! standard library and, for a test that uses them, the
//! `org.jetbrains.annotations` definitions. Both tools get the same jars.

use std::path::{Path, PathBuf};

use vlie_fixtures::KotlinTestBundle;
use vlie_sync_dispatch::sync::DependencyConfig;

use super::KotlinStdlib;

/// The package `annotations-13.0.jar` defines.
const ANNOTATIONS_PACKAGE: &str = "org.jetbrains.annotations";

/// The libraries every module of a test compiles against: the Kotlin
/// standard library and, when the test needs them, the `annotations` jar.
pub(super) fn test_dependencies(
    stdlib: &KotlinStdlib,
    annotations: Option<&Path>,
) -> Vec<DependencyConfig> {
    let dependency = |group: &str, artifact: &str, version: &str, jar: &Path| DependencyConfig {
        id: format!("{group}:{artifact}:{version}"),
        group: group.to_string(),
        artifact: artifact.to_string(),
        version: version.to_string(),
        classifier: None,
        path: jar.to_string_lossy().into_owned(),
        source_path: None,
        scope: "compile".to_string(),
        direct: true,
    };
    let mut deps = vec![dependency(
        "org.jetbrains.kotlin",
        "kotlin-stdlib",
        &stdlib.version,
        &stdlib.jar,
    )];
    if let Some(jar) = annotations {
        deps.push(dependency("org.jetbrains", "annotations", "13.0", jar));
    }
    deps
}

/// The explicit `-cp` entries of a module's `kotlinc` run: the annotation
/// jar, then the outputs of the modules it depends on. `kotlinc` adds the
/// standard library itself.
pub(super) fn kotlinc_classpath(
    annotations: Option<&Path>,
    dep_outputs: &[PathBuf],
) -> Vec<PathBuf> {
    annotations
        .map(Path::to_path_buf)
        .into_iter()
        .chain(dep_outputs.iter().cloned())
        .collect()
}

/// Whether `bundle` needs `annotations-13.0.jar`: a source names a class of
/// `org.jetbrains.annotations`, in an import or by its qualified name, and no
/// source of the bundle declares that package itself.
///
/// Only code counts, so a comment or a string literal that mentions the
/// package makes no test invalid. A bundle that declares the package brings
/// its own definitions, and both tools compile them as sources. The filter
/// hides no compiler verdict: kotlinc resolves the package from nowhere else,
/// so a bundle that uses it without the jar fails to compile for a reason of
/// setup, never of analysis.
pub(super) fn needs_annotations(bundle: &KotlinTestBundle) -> bool {
    let sources: Vec<String> = bundle
        .modules
        .iter()
        .flat_map(|module| module.files.iter())
        .map(|file| code_only(&file.content))
        .collect();
    !sources.iter().any(|code| declares_package(code))
        && sources.iter().any(|code| references_package(code))
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// Whether `code` names a class of the package: `org.jetbrains.annotations.`
/// not continuing a longer qualified name.
fn references_package(code: &str) -> bool {
    let needle = format!("{ANNOTATIONS_PACKAGE}.");
    code.match_indices(&needle).any(|(at, _)| {
        code[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !is_name_char(c) && c != '.')
    })
}

/// Whether `code` holds `package org.jetbrains.annotations` exactly.
fn declares_package(code: &str) -> bool {
    code.match_indices("package").any(|(at, keyword)| {
        let before = code[..at].chars().next_back();
        let after = &code[at + keyword.len()..];
        before.is_none_or(|c| !is_name_char(c))
            && after.starts_with(char::is_whitespace)
            && after
                .trim_start()
                .strip_prefix(ANNOTATIONS_PACKAGE)
                .is_some_and(|rest| !rest.starts_with(|c: char| is_name_char(c) || c == '.'))
    })
}

/// `source` with every comment and every string or character literal
/// replaced by spaces, newlines kept. Block comments don't nest.
fn code_only(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    let blank = |out: &mut Vec<u8>, byte: u8| out.push(if byte == b'\n' { b'\n' } else { b' ' });
    while i < bytes.len() {
        let rest = &bytes[i..];
        if rest.starts_with(b"//") {
            while i < bytes.len() && bytes[i] != b'\n' {
                blank(&mut out, bytes[i]);
                i += 1;
            }
        } else if rest.starts_with(b"/*") {
            let end = source[i + 2..]
                .find("*/")
                .map_or(bytes.len(), |e| i + 2 + e + 2);
            bytes[i..end].iter().for_each(|&b| blank(&mut out, b));
            i = end;
        } else if rest.starts_with(b"\"\"\"") {
            let end = source[i + 3..]
                .find("\"\"\"")
                .map_or(bytes.len(), |e| i + 3 + e + 3);
            bytes[i..end].iter().for_each(|&b| blank(&mut out, b));
            i = end;
        } else if matches!(bytes[i], b'"' | b'\'') {
            let quote = bytes[i];
            blank(&mut out, bytes[i]);
            i += 1;
            while i < bytes.len() && bytes[i] != b'\n' {
                let escaped = bytes[i] == b'\\';
                let closes = bytes[i] == quote;
                blank(&mut out, bytes[i]);
                i += 1;
                if escaped && i < bytes.len() && bytes[i] != b'\n' {
                    blank(&mut out, bytes[i]);
                    i += 1;
                } else if closes {
                    break;
                }
            }
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use vlie_fixtures::parse_kotlin_testdata;

    use super::*;

    fn needs(raw: &str) -> bool {
        needs_annotations(&parse_kotlin_testdata(raw, "t.kt"))
    }

    #[test]
    fn an_import_or_a_qualified_name_needs_the_jar() {
        assert!(needs(
            "// FILE: J.java\nimport org.jetbrains.annotations.NotNull;\nclass J {}\n// FILE: k.kt\nfun f() {}\n"
        ));
        assert!(needs(
            "// FILE: J.java\nimport org.jetbrains.annotations.*;\nclass J {}\n// FILE: k.kt\nfun f() {}\n"
        ));
        assert!(needs(
            "// FILE: J.java\nclass J { void f(@org.jetbrains.annotations.Nullable String s) {} }\n// FILE: k.kt\nfun f() {}\n"
        ));
        assert!(needs(
            "import org.jetbrains.annotations.NotNull\nfun f() {}\n"
        ));
    }

    #[test]
    fn a_mention_in_a_comment_or_a_string_needs_nothing() {
        assert!(!needs(
            "// uses org.jetbrains.annotations.NotNull\n/* org.jetbrains.annotations.Nullable */\nfun f() = \"org.jetbrains.annotations.NotNull\"\n"
        ));
        assert!(!needs(
            "val raw = \"\"\"\nimport org.jetbrains.annotations.NotNull\n\"\"\"\nval c = 'x'\n"
        ));
        assert!(!needs("fun f() = \"a \\\" org.jetbrains.annotations.X\"\n"));
        assert!(!needs(
            "class Xorg { val o = notorg.jetbrains.annotations.X }\n"
        ));
    }

    #[test]
    fn a_bundle_declaring_the_package_brings_its_own_definitions() {
        assert!(!needs(
            "// FILE: org/jetbrains/annotations/NotNull.java\npackage org.jetbrains.annotations;\npublic @interface NotNull {}\n// FILE: J.java\nimport org.jetbrains.annotations.NotNull;\nclass J {}\n// FILE: k.kt\nfun f() {}\n"
        ));
        assert!(needs(
            "// FILE: a/J.java\npackage org.jetbrains.annotations.extra;\nimport org.jetbrains.annotations.NotNull;\nclass J {}\n// FILE: k.kt\nfun f() {}\n"
        ));
    }

    #[test]
    fn the_jar_joins_the_classpaths_only_when_given() {
        let stdlib = KotlinStdlib {
            kotlinc: PathBuf::from("kotlinc"),
            jar: PathBuf::from("kotlin-stdlib.jar"),
            version: "2.4.20".to_string(),
            annotations: None,
        };
        let jar = Path::new("annotations-13.0.jar");
        let ids = |deps: Vec<DependencyConfig>| deps.into_iter().map(|d| d.id).collect::<Vec<_>>();
        assert_eq!(
            ids(test_dependencies(&stdlib, None)),
            ["org.jetbrains.kotlin:kotlin-stdlib:2.4.20"]
        );
        assert_eq!(
            ids(test_dependencies(&stdlib, Some(jar))),
            [
                "org.jetbrains.kotlin:kotlin-stdlib:2.4.20",
                "org.jetbrains:annotations:13.0"
            ]
        );
        let output = PathBuf::from("classes/m0");
        assert_eq!(
            kotlinc_classpath(Some(jar), std::slice::from_ref(&output)),
            [jar.to_path_buf(), output]
        );
        assert!(kotlinc_classpath(None, &[]).is_empty());
    }
}
