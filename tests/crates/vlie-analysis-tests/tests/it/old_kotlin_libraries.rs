// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Libraries built by Kotlin compilers older than the oldest supported
//! language version stay readable (REQ-1175). Each jar under
//! `tests/crates/vlie-binary-library-tests/tests/fixtures` was built by the release its name states,
//! from the `Library.kt` beside it, with that release's standard library.

use std::path::Path;
use std::sync::Arc;

use vlie_core::{KotlinVersion, Language, TargetVersions};
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::{ClasspathInput, JarEntry, LanguageVersions};
use vlie_test_mocks::TestDb;

/// The library releases, each with the package its declarations are in and
/// whether it has type aliases and `suspend` functions.
const LIBRARIES: [(&str, &str, bool); 4] = [
    ("1.0", "lib10", false),
    ("1.3", "lib13", true),
    ("1.6", "lib16", true),
    ("1.9", "lib19", true),
];

fn diagnostics(release: &str, language: KotlinVersion, source: &str) -> Vec<DiagnosticKind> {
    let jar = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures")
        .join(format!("kotlin-legacy-{release}.jar"));
    let hash = vlie_runtime::hash_classpath_entry_cached(&jar).expect("the fixture jar");
    let mut jars = vec![JarEntry::new(jar, *hash.as_bytes())];
    if let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() {
        let fingerprint = vlie_binary_archives::archive_version_fingerprint(&stdlib);
        jars.push(JarEntry::new(stdlib, fingerprint));
    }
    if let Some(jdk) = vlie_binary_archives::jdk_jar_entry() {
        jars.push(jdk.clone());
    }

    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("Use.kt", source, Language::Kotlin);
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars.as_slice()));
    db.db_mut().set_classpath(classpath);
    let versions = LanguageVersions::new(
        db.db(),
        Default::default(),
        TargetVersions {
            kotlin: language,
            ..TargetVersions::default()
        },
    );
    db.db_mut().set_language_versions(versions);
    db.seal_workspace();
    vlie_analysis::all_diagnostics(db.db(), file)
        .iter()
        .map(|d| d.kind)
        .collect()
}

/// Top-level and extension functions, properties, nullable types, default
/// arguments and companion members, and from the releases that have them
/// type aliases and `suspend` functions, resolve with the types the library
/// declares.
#[test]
fn declarations_of_old_libraries_resolve() {
    for (release, package, newer) in LIBRARIES {
        let mut source = format!(
            "import {package}.*

fun use(): String {{
    val greeter = Greeter.create()
    val named: Greeter = Greeter(name = Greeter.DEFAULT_NAME)
    val first: String = greeter.greet() + named.greet(times = 2)
    val second: String = join(\"a\") + join(\"a\", separator = null)
    val found: String? = findName(\"k\")
    val title: String? = greeter.titled() ?: greeter.title
    val shouted: String = \"a\".shout() + \"a\".doubled
    val number: Int = answer
    nickname = found
    val nick: String? = nickname
    return first + second + title + shouted + number + nick
}}
"
        );
        if newer {
            source.push_str(
                "
suspend fun load(): String? {
    val all: Names = names()
    val list: List<String> = all
    val factory: Factory<Int> = { it.length }
    val built: Int = build(factory)
    return fetch() ?: Repository().load(built + list.size)
}
",
            );
        }
        for language in [KotlinVersion::V2_0, KotlinVersion::LATEST] {
            assert_eq!(
                diagnostics(release, language, &source),
                [],
                "Kotlin {release} library at {language:?}"
            );
        }
    }
}

/// The nullability of a return type, a `suspend` function's included, comes
/// from the library's metadata, so dereferencing it is reported.
#[test]
fn nullability_of_old_libraries_is_read() {
    for (release, package, newer) in LIBRARIES {
        let source = format!(
            "import {package}.*\n\nfun use(): Int {{\n    val found = findName(\"k\")\n    return found.length\n}}\n"
        );
        assert_eq!(
            diagnostics(release, KotlinVersion::V2_0, &source),
            [DiagnosticKind::KUnsafeCall],
            "Kotlin {release} library"
        );
        if newer {
            let source = format!(
                "import {package}.*\n\nsuspend fun use(): Int {{\n    val found = fetch()\n    return found.length\n}}\n"
            );
            assert_eq!(
                diagnostics(release, KotlinVersion::V2_0, &source),
                [DiagnosticKind::KUnsafeCall],
                "Kotlin {release} library"
            );
        }
    }
}
