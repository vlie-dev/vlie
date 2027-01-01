// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Parsing Kotlin compiler `testData` diagnostic files.
//!
//! Both the parser conformance corpus (`vlie-corpus`) and the conformance
//! oracle (`vlie-oracle`) read `compiler/testData` files from the Kotlin repository.
//! Keeping the marker stripper, section splitter, and directive parser in one
//! place keeps both tools aligned on how multi-file, multi-module, and mixed
//! Java+Kotlin compiler tests are extracted (REQ-9713, ADR-0861).

use vlie_core::Language;

/// Compiler directives read from the top-level comments of a Kotlin `testData`
/// file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KotlinTestDirectives {
    /// Feature flags from `// LANGUAGE:` lines, each prefixed with `+` or `-`.
    pub language_features: Vec<String>,
    /// Value of `// LANGUAGE_VERSION:`, such as `"2.0"`.
    pub language_version: Option<String>,
    /// Value of `// API_VERSION:`, such as `"2.0"`.
    pub api_version: Option<String>,
    /// Annotation FQNs from `// OPT_IN:` lines.
    pub opt_in: Vec<String>,
    /// Value of `// JVM_TARGET:`, such as `"17"`.
    pub jvm_target: Option<String>,
    /// Values from `// TARGET_BACKEND:` lines, uppercase.
    pub target_backends: Vec<String>,
    /// Values from `// IGNORE_BACKEND*:` and `// DONT_TARGET_EXACT_BACKEND:`
    /// lines, uppercase.
    pub ignored_backends: Vec<String>,
}

impl KotlinTestDirectives {
    /// Whether this test targets the JVM K2 compiler (`kotlinc`).
    ///
    /// Returns `false` when `// TARGET_BACKEND:` restricts the test to a
    /// non-JVM backend (such as `JS`, `JS_IR`, `NATIVE`, or `WASM`) or when an
    /// ignore directive excludes `JVM`, `JVM_IR`, or `ANY`.
    pub fn is_jvm_compatible(&self) -> bool {
        let targets_ok = self.target_backends.is_empty()
            || self
                .target_backends
                .iter()
                .any(|b| matches!(b.as_str(), "JVM" | "JVM_IR" | "ANY"));
        let not_ignored = !self
            .ignored_backends
            .iter()
            .any(|b| matches!(b.as_str(), "JVM" | "JVM_IR" | "ANY"));
        targets_ok && not_ignored
    }

    /// Command-line flags for `kotlinc` matching the parsed directives.
    pub fn kotlinc_args(&self) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(version) = &self.language_version {
            args.push("-language-version".to_string());
            args.push(version.clone());
        }
        if let Some(version) = &self.api_version {
            args.push("-api-version".to_string());
            args.push(version.clone());
        }
        if let Some(target) = &self.jvm_target {
            args.push("-jvm-target".to_string());
            args.push(target.clone());
        }
        for feature in &self.language_features {
            args.push(format!("-XXLanguage:{feature}"));
        }
        for opt_in in &self.opt_in {
            args.push(format!("-opt-in={opt_in}"));
        }
        args
    }
}

/// One source file extracted from a Kotlin `testData` bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KotlinTestFile {
    /// Logical path relative to the module source root, such as `A.java` or
    /// `pkg/Main.kt`.
    pub name: String,
    /// Detected language (`.java` → Java, `.kt` → Kotlin).
    pub language: Language,
    /// Source text with Kotlin inline diagnostic markers stripped on `.kt`
    /// files and preserved verbatim on `.java` files.
    pub content: String,
}

/// One module within a Kotlin `testData` bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KotlinTestModule {
    /// Module identifier from `// MODULE: <name>` or `"main"` for tests with
    /// no module headers.
    pub name: String,
    /// Names of earlier modules this module depends on, from the first
    /// parenthesized group of `// MODULE: name(deps)(friends)(refines)`.
    pub deps: Vec<String>,
    /// Names of earlier modules whose `internal` declarations this module can
    /// access, from the second parenthesized group of
    /// `// MODULE: name(deps)(friends)(refines)`.
    pub friends: Vec<String>,
    /// Names of common or intermediate fragments this module refines
    /// (`dependsOn` edges), from the third parenthesized group of
    /// `// MODULE: name(deps)(friends)(refines)`.
    pub refines: Vec<String>,
    /// Files belonging to this module, in document order.
    pub files: Vec<KotlinTestFile>,
}

/// A parsed Kotlin compiler `testData` file: its directives and its modules.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KotlinTestBundle {
    /// Compiler directives declared in the test header.
    pub directives: KotlinTestDirectives,
    /// Modules in declaration order.
    pub modules: Vec<KotlinTestModule>,
}

impl KotlinTestBundle {
    /// Whether any module contains a `.java` file.
    pub fn has_java(&self) -> bool {
        self.modules
            .iter()
            .flat_map(|m| &m.files)
            .any(|f| f.language == Language::Java)
    }

    /// Whether any module contains a `.kt` file.
    pub fn has_kotlin(&self) -> bool {
        self.modules
            .iter()
            .flat_map(|m| &m.files)
            .any(|f| f.language == Language::Kotlin)
    }

    /// Whether the bundle exercises Java and Kotlin together.
    pub fn is_mixed(&self) -> bool {
        self.has_java() && self.has_kotlin()
    }

    /// Whether no usable `.java` or `.kt` files remain after filtering out
    /// `.kts` or unsupported sections.
    pub fn is_empty(&self) -> bool {
        self.modules.iter().all(|m| m.files.is_empty())
    }

    /// Whether any module in the bundle refines another module (`dependsOn`
    /// edge in the third parenthesized group of `// MODULE:`).
    pub fn has_refines(&self) -> bool {
        self.modules.iter().any(|m| !m.refines.is_empty())
    }

    /// Whether this multiplatform bundle declares a non-JVM platform fragment
    /// (such as `m2-js`, `js`, `commonJS`, `m2-native`, or `wasmJs`).
    pub fn has_non_jvm_platform_fragment(&self) -> bool {
        self.has_refines()
            && self
                .modules
                .iter()
                .any(|m| is_non_jvm_fragment_name(&m.name))
    }
}

/// Whether a multiplatform fragment name identifies a non-JVM platform
/// fragment by splitting on `-`, `_`, and camelCase boundaries.
fn is_non_jvm_fragment_name(name: &str) -> bool {
    let mut token = String::new();
    let mut prev_lower = false;
    let is_non_jvm_token = |t: &str| {
        matches!(
            t,
            "js" | "native"
                | "wasm"
                | "wasmjs"
                | "wasmwasi"
                | "ios"
                | "macos"
                | "linux"
                | "mingw"
                | "tvos"
                | "watchos"
        )
    };
    for ch in name.chars() {
        if ch == '-' || ch == '_' {
            if is_non_jvm_token(&token) {
                return true;
            }
            token.clear();
            prev_lower = false;
            continue;
        }
        if prev_lower && ch.is_ascii_uppercase() {
            if is_non_jvm_token(&token) {
                return true;
            }
            token.clear();
        }
        token.push(ch.to_ascii_lowercase());
        prev_lower = ch.is_ascii_lowercase();
    }
    is_non_jvm_token(&token)
}

/// Strip the Kotlin compiler `testData` inline diagnostic markers from Kotlin
/// source text while preserving line numbers.
///
/// Markers appear in two forms:
/// - Opening: `<!NAME!>`, `<!NAME("arg")!>`, or `<!NAME: content!>` — removed.
/// - Closing: `<!>` — removed.
///
/// Unmatched `<!` sequences are kept verbatim.
pub fn strip_kotlin_diagnostic_markers(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(start) = rest.find("<!") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(closed) = after.strip_prefix('>') {
            rest = closed;
        } else if let Some(end) = after.find("!>") {
            rest = &after[end + 2..];
        } else {
            out.push_str(&rest[start..]);
            return out;
        }
    }
    out.push_str(rest);
    out
}

/// Which header opened a Kotlin compiler `testData` section.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum KotlinTestSectionKind {
    /// A `// FILE: <name>` or `//FILE: <name>` embedded file section.
    File,
    /// A `// MODULE: <name>[(<deps>)]` multi-module section.
    Module,
}

/// One section of a Kotlin compiler multi-file or multi-module test.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KotlinTestSection {
    /// The header that opened the section.
    pub kind: KotlinTestSectionKind,
    /// The trimmed header text after `FILE:` or `MODULE:`, such as `A.kt` or
    /// `main(lib)`.
    pub name: String,
    /// The section's lines joined with `\n`.
    pub body: String,
}

/// Split a Kotlin compiler multi-file or multi-module test into its sections.
///
/// Recognized section headers (case-sensitive, on their own line):
/// - `// FILE: <name>` or `//FILE: <name>` — embedded file section
/// - `// MODULE: <name>[(<deps>)]` — multi-module section
///
/// The section kind comes from the header alone, so a file named
/// `MODULE:A.kt` stays a file section. Lines before the first header are
/// preamble comments and are discarded. Returns an empty `Vec` when the source
/// contains no recognized headers.
pub fn split_kotlin_testdata_sections(source: &str) -> Vec<KotlinTestSection> {
    let mut sections: Vec<KotlinTestSection> = Vec::new();
    let mut current: Option<(KotlinTestSectionKind, String)> = None;
    let mut current_lines: Vec<&str> = Vec::new();

    for line in source.lines() {
        let trimmed = line.trim();
        let maybe_header = trimmed
            .strip_prefix("// FILE:")
            .or_else(|| trimmed.strip_prefix("//FILE:"))
            .map(|rest| (KotlinTestSectionKind::File, rest))
            .or_else(|| {
                trimmed
                    .strip_prefix("// MODULE:")
                    .map(|rest| (KotlinTestSectionKind::Module, rest))
            });
        if let Some((kind, rest)) = maybe_header {
            if let Some((prev_kind, prev_name)) = current.take() {
                sections.push(KotlinTestSection {
                    kind: prev_kind,
                    name: prev_name,
                    body: current_lines.join("\n"),
                });
                current_lines.clear();
            }
            current = Some((kind, rest.trim().to_string()));
        } else if current.is_some() {
            current_lines.push(line);
        }
    }
    if let Some((kind, name)) = current {
        sections.push(KotlinTestSection {
            kind,
            name,
            body: current_lines.join("\n"),
        });
    }
    sections
}

/// Parse a Kotlin compiler `testData` file into directives, modules, and
/// stripped source files.
///
/// Single-file tests (with neither `// FILE:` nor `// MODULE:` headers) become
/// one module named `"main"` holding one Kotlin file named `default_file_name`.
/// Multi-file tests group `// FILE:` sections under the most recent
/// `// MODULE:` header (or `"main"` if none precedes them). A `// MODULE:`
/// section with body code before any `// FILE:` header gets a synthetic
/// `<module>.kt` file. `.kts` and non-JVM sections are skipped.
pub fn parse_kotlin_testdata(raw: &str, default_file_name: &str) -> KotlinTestBundle {
    let directives = parse_directives(raw);
    let sections = split_kotlin_testdata_sections(raw);
    if sections.is_empty() {
        if default_file_name.ends_with(".kts") {
            return KotlinTestBundle {
                directives,
                modules: Vec::new(),
            };
        }
        return KotlinTestBundle {
            directives,
            modules: vec![KotlinTestModule {
                name: "main".to_string(),
                deps: Vec::new(),
                friends: Vec::new(),
                refines: Vec::new(),
                files: vec![KotlinTestFile {
                    name: default_file_name.to_string(),
                    language: Language::Kotlin,
                    content: strip_kotlin_diagnostic_markers(raw),
                }],
            }],
        };
    }

    let mut modules: Vec<KotlinTestModule> = Vec::new();
    for KotlinTestSection {
        kind,
        name: tag,
        body,
    } in sections
    {
        if kind == KotlinTestSectionKind::Module {
            let ParsedModuleHeader {
                name,
                deps,
                friends,
                refines,
            } = parse_module_header(&tag);
            let mut files = Vec::new();
            let stripped = strip_kotlin_diagnostic_markers(&body);
            if has_non_comment_code(&stripped) {
                files.push(KotlinTestFile {
                    name: format!("{name}.kt"),
                    language: Language::Kotlin,
                    content: stripped,
                });
            }
            modules.push(KotlinTestModule {
                name,
                deps,
                friends,
                refines,
                files,
            });
            continue;
        }
        if tag.ends_with(".kts") {
            continue;
        }
        let Some((language, content)) = classify_file(&tag, &body) else {
            continue;
        };
        let sanitized = sanitize_file_name(&tag);
        if modules.is_empty() {
            modules.push(KotlinTestModule {
                name: "main".to_string(),
                deps: Vec::new(),
                friends: Vec::new(),
                refines: Vec::new(),
                files: Vec::new(),
            });
        }
        if let Some(current) = modules.last_mut() {
            current.files.push(KotlinTestFile {
                name: sanitized,
                language,
                content,
            });
        }
    }
    let refined_names: Vec<String> = modules
        .iter()
        .flat_map(|m| m.refines.iter().cloned())
        .collect();
    modules.retain(|m| {
        !m.files.is_empty() || !m.refines.is_empty() || refined_names.iter().any(|r| r == &m.name)
    });

    KotlinTestBundle {
        directives,
        modules,
    }
}

/// Parsed components of a `// MODULE: name(deps)(friends)(refines)` header.
struct ParsedModuleHeader {
    name: String,
    deps: Vec<String>,
    friends: Vec<String>,
    refines: Vec<String>,
}

/// Parses `name(deps)(friends)(refines)` into its named components.
fn parse_module_header(raw: &str) -> ParsedModuleHeader {
    let raw = raw.trim();
    let Some((name, rest)) = raw.split_once('(') else {
        let name = raw.split_whitespace().next().unwrap_or("main");
        return ParsedModuleHeader {
            name: name.to_string(),
            deps: Vec::new(),
            friends: Vec::new(),
            refines: Vec::new(),
        };
    };
    let name = name.trim();
    let name = if name.is_empty() { "main" } else { name };
    let mut groups: [Vec<String>; 3] = Default::default();
    let mut tail = format!("({rest}");
    for group in &mut groups {
        let Some(open) = tail.find('(') else {
            break;
        };
        let after = &tail[open + 1..];
        let Some(close) = after.find(')') else {
            break;
        };
        for item in after[..close].split([',', ' ']) {
            let item = item.trim();
            if !item.is_empty() && !group.iter().any(|existing| existing == item) {
                group.push(item.to_string());
            }
        }
        tail = after[close + 1..].to_string();
    }
    let [deps, friends, refines] = groups;
    ParsedModuleHeader {
        name: name.to_string(),
        deps,
        friends,
        refines,
    }
}

fn classify_file(name: &str, body: &str) -> Option<(Language, String)> {
    if name.ends_with(".java") {
        Some((Language::Java, body.to_string()))
    } else if name.ends_with(".kt") {
        Some((Language::Kotlin, strip_kotlin_diagnostic_markers(body)))
    } else {
        None
    }
}

fn sanitize_file_name(name: &str) -> String {
    let normalized = name.replace('\\', "/");
    let parts: Vec<&str> = normalized
        .split('/')
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .collect();
    if parts.is_empty() {
        "Main.kt".to_string()
    } else {
        parts.join("/")
    }
}

/// Whether a stripped module body contains a nonblank line other than a line comment.
pub fn has_non_comment_code(text: &str) -> bool {
    text.lines().any(|line| {
        let trimmed = line.trim();
        !trimmed.is_empty() && !trimmed.starts_with("//")
    })
}

/// Reads compiler directives from lines before the first `// FILE:` or
/// `// MODULE:` header (or the leading comment lines of a single-file test).
fn parse_directives(raw: &str) -> KotlinTestDirectives {
    let mut directives = KotlinTestDirectives::default();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("// FILE:")
            || trimmed.starts_with("//FILE:")
            || trimmed.starts_with("// MODULE:")
        {
            break;
        }
        let Some(rest) = trimmed.strip_prefix("//") else {
            continue;
        };
        let rest = rest.trim();
        let Some((key, value)) = rest.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "LANGUAGE" => {
                for token in value.split(|c: char| c.is_whitespace() || c == ',') {
                    let token = token.trim();
                    if token.starts_with('+') || token.starts_with('-') {
                        directives.language_features.push(token.to_string());
                    }
                }
            }
            "LANGUAGE_VERSION" if !value.is_empty() => {
                directives.language_version = Some(value.to_string());
            }
            "API_VERSION" if !value.is_empty() => {
                directives.api_version = Some(value.to_string());
            }
            "JVM_TARGET" if !value.is_empty() => {
                directives.jvm_target = Some(value.to_string());
            }
            "OPT_IN" => {
                for token in value.split(|c: char| c.is_whitespace() || c == ',') {
                    let token = token.trim();
                    if !token.is_empty() {
                        directives.opt_in.push(token.to_string());
                    }
                }
            }
            "TARGET_BACKEND" => {
                for token in value.split(|c: char| c.is_whitespace() || c == ',') {
                    let token = token.trim();
                    if !token.is_empty() {
                        directives.target_backends.push(token.to_ascii_uppercase());
                    }
                }
            }
            "IGNORE_BACKEND" | "IGNORE_BACKEND_K2" | "DONT_TARGET_EXACT_BACKEND" => {
                for token in value.split(|c: char| c.is_whitespace() || c == ',') {
                    let token = token.trim();
                    if !token.is_empty() {
                        directives.ignored_backends.push(token.to_ascii_uppercase());
                    }
                }
            }
            _ => {}
        }
    }
    directives
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_kotlin_diagnostic_markers_preserving_lines() {
        let src = "fun f() {\n    val x: Int = <!INITIALIZER_TYPE_MISMATCH!>\"a\"<!>\n}\n";
        assert_eq!(
            strip_kotlin_diagnostic_markers(src),
            "fun f() {\n    val x: Int = \"a\"\n}\n"
        );
        assert_eq!(strip_kotlin_diagnostic_markers("a <!B"), "a <!B");
    }

    #[test]
    fn parses_mixed_multifile_test_and_directives() {
        let raw = "\
// LANGUAGE: +AllowSuperCallToJavaInterface, -ContextReceivers
// LANGUAGE_VERSION: 2.1
// JVM_TARGET: 17
// FILE: JavaInterface.java
public interface JavaInterface {
    default String test() { return \"OK\"; }
}
// FILE: Main.kt
interface K : JavaInterface {
    fun f() { <!UNRESOLVED_REFERENCE!>missing<!>() }
}
";
        let bundle = parse_kotlin_testdata(raw, "test.kt");
        assert!(bundle.directives.is_jvm_compatible());
        assert!(bundle.is_mixed());
        assert_eq!(
            bundle.directives.kotlinc_args(),
            vec![
                "-language-version",
                "2.1",
                "-jvm-target",
                "17",
                "-XXLanguage:+AllowSuperCallToJavaInterface",
                "-XXLanguage:-ContextReceivers",
            ]
        );
        assert_eq!(bundle.modules.len(), 1);
        assert_eq!(bundle.modules[0].files.len(), 2);
        assert_eq!(bundle.modules[0].files[0].language, Language::Java);
        assert_eq!(bundle.modules[0].files[1].language, Language::Kotlin);
        assert!(!bundle.modules[0].files[1].content.contains("<!"));
    }

    #[test]
    fn section_kind_comes_from_the_header_not_the_name() {
        let raw =
            "// FILE: MODULE:A.kt\nclass A\n// FILE: B.kt\nclass B\n// MODULE: m(lib)\nval m = 1\n";
        let sections = split_kotlin_testdata_sections(raw);
        let kinds: Vec<(KotlinTestSectionKind, &str, &str)> = sections
            .iter()
            .map(|s| (s.kind, s.name.as_str(), s.body.as_str()))
            .collect();
        assert_eq!(
            kinds,
            vec![
                (KotlinTestSectionKind::File, "MODULE:A.kt", "class A"),
                (KotlinTestSectionKind::File, "B.kt", "class B"),
                (KotlinTestSectionKind::Module, "m(lib)", "val m = 1"),
            ]
        );
        let bundle = parse_kotlin_testdata(raw, "test.kt");
        assert_eq!(bundle.modules[0].name, "main");
        assert_eq!(bundle.modules[0].files.len(), 2);
        assert_eq!(bundle.modules[1].name, "m");
    }

    #[test]
    fn parses_multi_module_friend_and_normal_deps() {
        let raw = "\
// MODULE: m1
// FILE: a.kt
internal class A
// MODULE: m2()(m1)
// FILE: b.kt
fun f(a: A) = a
// MODULE: m3(m1, m2)
// FILE: c.kt
fun g() {}
";
        let bundle = parse_kotlin_testdata(raw, "test.kt");
        assert!(!bundle.is_mixed());
        assert!(!bundle.has_refines());
        assert_eq!(bundle.modules.len(), 3);
        assert_eq!(bundle.modules[0].name, "m1");
        assert!(bundle.modules[0].deps.is_empty());
        assert!(bundle.modules[0].friends.is_empty());
        assert!(bundle.modules[0].refines.is_empty());
        assert_eq!(bundle.modules[1].name, "m2");
        assert!(bundle.modules[1].deps.is_empty());
        assert_eq!(bundle.modules[1].friends, vec!["m1"]);
        assert!(bundle.modules[1].refines.is_empty());
        assert_eq!(bundle.modules[2].name, "m3");
        assert_eq!(bundle.modules[2].deps, vec!["m1", "m2"]);
        assert!(bundle.modules[2].friends.is_empty());
        assert!(bundle.modules[2].refines.is_empty());
    }

    #[test]
    fn parses_module_header_deps_friends_and_refines_groups() {
        let raw = "\
// MODULE: m0
// FILE: m0.kt
class M0
// MODULE: m1(m0)
// FILE: m1.kt
class M1
// MODULE: m2()(m0, m1)
// FILE: m2.kt
class M2
// MODULE: m3()()(m0, m1)
// FILE: m3.kt
class M3
// MODULE: m4(m0)(m1)()
// FILE: m4.kt
class M4
// MODULE: m5(m0)()(m1)
// FILE: m5.kt
class M5
// MODULE: m6()(m0)(m1)
// FILE: m6.kt
class M6
// MODULE: m7(m0, m1)(m2)(m3, m4)
// FILE: m7.kt
class M7
// MODULE: m8()()()
// FILE: m8.kt
class M8
";
        let bundle = parse_kotlin_testdata(raw, "groups.kt");
        assert!(bundle.has_refines());
        assert!(!bundle.has_non_jvm_platform_fragment());
        assert_eq!(bundle.modules.len(), 9);
        let check = |idx: usize, name: &str, deps: &[&str], friends: &[&str], refines: &[&str]| {
            let m = &bundle.modules[idx];
            assert_eq!(m.name, name);
            assert_eq!(m.deps, deps);
            assert_eq!(m.friends, friends);
            assert_eq!(m.refines, refines);
        };
        check(0, "m0", &[], &[], &[]);
        check(1, "m1", &["m0"], &[], &[]);
        check(2, "m2", &[], &["m0", "m1"], &[]);
        check(3, "m3", &[], &[], &["m0", "m1"]);
        check(4, "m4", &["m0"], &["m1"], &[]);
        check(5, "m5", &["m0"], &[], &["m1"]);
        check(6, "m6", &[], &["m0"], &["m1"]);
        check(7, "m7", &["m0", "m1"], &["m2"], &["m3", "m4"]);
        check(8, "m8", &[], &[], &[]);
    }

    #[test]
    fn retains_empty_kmp_fragment_modules_and_detects_non_jvm_fragments() {
        let empty_platform = "\
// MODULE: common
// FILE: common.kt
expect class Missing
// MODULE: platform()()(common)
";
        let bundle = parse_kotlin_testdata(empty_platform, "empty_platform.kt");
        assert!(bundle.has_refines());
        assert!(!bundle.has_non_jvm_platform_fragment());
        assert_eq!(bundle.modules.len(), 2);
        assert_eq!(bundle.modules[0].name, "common");
        assert_eq!(bundle.modules[1].name, "platform");
        assert_eq!(bundle.modules[1].refines, vec!["common"]);
        assert!(bundle.modules[1].files.is_empty());

        for non_jvm in [
            "// MODULE: m1-common\nexpect class A\n// MODULE: m2-js()()(m1-common)\nactual class A\n",
            "// MODULE: common\nexpect class A\n// MODULE: commonJS()()(common)\nactual class A\n",
            "// MODULE: common\nexpect class A\n// MODULE: js()()(common)\nactual class A\n",
            "// MODULE: m1-common\nexpect class A\n// MODULE: m2-native()()(m1-common)\nactual class A\n",
            "// MODULE: m1-common\nexpect class A\n// MODULE: wasmJs()()(m1-common)\nactual class A\n",
        ] {
            let b = parse_kotlin_testdata(non_jvm, "non_jvm.kt");
            assert!(
                b.has_non_jvm_platform_fragment(),
                "expected non-JVM: {non_jvm}"
            );
        }

        let jvm = "\
// MODULE: m1-common
expect class A
// MODULE: intermediate()()(m1-common)
// MODULE: m2-jvm()()(intermediate)
actual class A
";
        let b = parse_kotlin_testdata(jvm, "jvm.kt");
        assert!(b.has_refines());
        assert!(!b.has_non_jvm_platform_fragment());
    }

    #[test]
    fn detects_non_jvm_target_backends() {
        let js_only = "// TARGET_BACKEND: JS_IR\nfun main() {}\n";
        assert!(
            !parse_kotlin_testdata(js_only, "a.kt")
                .directives
                .is_jvm_compatible()
        );

        let jvm = "// TARGET_BACKEND: JVM_IR\nfun main() {}\n";
        assert!(
            parse_kotlin_testdata(jvm, "a.kt")
                .directives
                .is_jvm_compatible()
        );
    }
}
