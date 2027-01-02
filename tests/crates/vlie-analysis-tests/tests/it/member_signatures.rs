// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The member rules that read a supertype's signatures decide the same for a
//! library class, whose signatures come from its Kotlin metadata, as for the
//! source it is compiled from.

use std::path::Path;
use std::sync::Arc;

use vlie_core::Language;
use vlie_salsa::{ClasspathInput, JarEntry};
use vlie_test_mocks::TestDb;

const LIBRARY: &str = include_str!(
    "../../../vlie-binary-library-tests/tests/fixtures/kotlin-member-signatures/Signatures.kt"
);

const USE: &str = r#"
import lib.Base
import lib.Box
import lib.Forwarding
import lib.Left
import lib.Named
import lib.Near
import lib.Right

class Matching : Base<CharSequence>() {
    override fun <T : CharSequence> byClass(value: T) {}

    override fun <T> both(value: T) where T : Right, T : Left {}
}

class Differing : Base<CharSequence>() {
    override fun <T : String> byClass(value: T) {}

    override fun <T : Left> both(value: T) {}
}

class Final : Base<String>() {
    override fun <T : Number> put(values: List<T>) {}
}

class Agreeing(named: Named) : Forwarding(named) {
    override fun name(): String = super.name()

    override fun <T : Comparable<T>> sorted(value: T): T = value
}

class Widening(named: Named) : Forwarding(named) {
    override fun name(): Any = ""
}

fun declared(value: Forwarding): Int = value.name().length

class Missing(named: Named) : Named by named, Other

interface Other {
    fun other()
}

class Far

fun open(value: String): Far = Far()

fun each(block: (String) -> Unit): Far = Far()

fun ordinary(box: Box): Far = with(box) { open("a") }

fun callback(box: Box): Far = with(box) { each { it.length } }

fun onlyLowPriority(box: Box): Near = with(box) { open(1) }
"#;

/// What `kotlinc -cp kotlin-member-signatures.jar` rejects in [`USE`], as the
/// code and the text that Vlie puts it on, in source order.
const EXPECTED: [(&str, &str); 5] = [
    ("K13003", "byClass"),
    ("K13003", "both"),
    ("K13004", "put"),
    ("K13007", "name"),
    ("K13005", "Missing"),
];

/// Whether the library is read from its archive or from its source.
#[derive(Copy, Clone)]
enum Library {
    Compiled,
    Source,
}

fn reported(library: Library) -> Option<Vec<(String, String)>> {
    let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() else {
        vlie_test_support::lacks("the Kotlin standard library jar", false);
        return None;
    };
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return None;
    };
    let mut db = TestDb::new();
    let mut paths = vec![stdlib];
    match library {
        Library::Compiled => paths.push(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../vlie-binary-library-tests/tests/fixtures/kotlin-member-signatures.jar"),
        ),
        Library::Source => {
            db.add_file_at("Signatures.kt", LIBRARY, Language::Kotlin);
        }
    }
    let (file, _) = db.add_file_at("Use.kt", USE, Language::Kotlin);
    let mut jars = vec![jdk.clone()];
    for path in paths {
        let hash = vlie_runtime::hash_classpath_entry_cached(&path).expect("a classpath jar");
        jars.push(JarEntry::new(path, *hash.as_bytes()));
    }
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let mut found: Vec<_> = vlie_analysis::all_diagnostics(db.db(), file)
        .iter()
        .filter(|d| d.kind.default_severity() == vlie_diagnostics::Severity::Error)
        .map(|d| (d.range, d.kind.code().to_string()))
        .collect();
    found.sort_by_key(|(range, _)| range.start());
    let text = |range: rowan::TextRange| USE[range].to_owned();
    Some(
        found
            .into_iter()
            .map(|(at, code)| (code, text(at)))
            .collect(),
    )
}

fn assert_reported(library: Library) {
    let Some(found) = reported(library) else {
        return;
    };
    let expected = EXPECTED.map(|(code, on)| (code.to_owned(), on.to_owned()));
    assert_eq!(found, expected);
}

#[test]
fn a_library_member_is_matched_by_its_metadata_signature() {
    assert_reported(Library::Compiled);
}

#[test]
fn a_source_member_is_matched_by_its_declared_signature() {
    assert_reported(Library::Source);
}
