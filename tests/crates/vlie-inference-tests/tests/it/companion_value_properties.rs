// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::sync::Arc;

use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::{ClasspathInput, JarEntry};
use vlie_test_mocks::TestDb;

fn analyze_with_companion_jar(source: &str) -> Option<Arc<[vlie_diagnostics::Diagnostic]>> {
    let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() else {
        vlie_test_support::lacks("the Kotlin standard library jar", false);
        return None;
    };
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return None;
    };
    let library = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures/companion-value-props.jar");
    let mut jars = vec![jdk.clone()];
    for path in [stdlib, library] {
        let hash = vlie_runtime::hash_file(&path).expect("fixture classpath jar");
        jars.push(JarEntry::new(path, *hash.as_bytes()));
    }
    let (mut test_db, file) = TestDb::single_kotlin(source);
    let classpath = ClasspathInput::new(test_db.db(), Arc::from(jars));
    test_db.db_mut().set_classpath(classpath);
    test_db.seal_workspace();
    Some(vlie_inference_bodies::type_diagnostics(test_db.db(), file))
}

#[test]
fn bare_inherited_companion_constants_keep_declared_types() {
    let source = r#"
import lib.Base
import lib.Meter

fun take(x: UInt) {}
fun takeMeter(m: Meter) {}

class Sub : Base() {
    val a: UInt = LIMIT
    val b: UInt = LIMIT + LIMIT
    val m: Meter = ZERO
    fun ok() {
        take(LIMIT)
        takeMeter(ZERO)
    }
}

fun localSubclass() {
    class Local : Base() {
        val c: UInt = LIMIT
        val d: Meter = ZERO
    }
    val q1: UInt = Base.LIMIT
    val q3: Meter = Base.ZERO
    take(Local().c + q1)
    takeMeter(Local().d)
    takeMeter(q3)
}
"#;
    let Some(diagnostics) = analyze_with_companion_jar(source) else {
        return;
    };
    assert!(
        diagnostics.is_empty(),
        "bare and qualified inherited companion reads should be clean, got: {diagnostics:?}"
    );
}

#[test]
fn bare_inherited_companion_constants_reject_erased_types() {
    let source = r#"
import lib.Base

class Sub : Base() {
    val z: Int = LIMIT
    val badMeter: Long = ZERO
}

fun localSubclassRejectsErased() {
    class Local : Base() {
        val badInt: Int = LIMIT
        val badMeter: Long = ZERO
    }
}

fun subclassQualifierDoesNotSeeCompanion() = Sub.LIMIT
"#;
    let Some(diagnostics) = analyze_with_companion_jar(source) else {
        return;
    };
    let mut sorted = diagnostics.to_vec();
    sorted.sort_by_key(|d| d.range.start());
    let kinds: Vec<DiagnosticKind> = sorted.iter().map(|d| d.kind).collect();
    assert_eq!(
        kinds,
        vec![
            DiagnosticKind::KTypeMismatch,
            DiagnosticKind::KTypeMismatch,
            DiagnosticKind::KTypeMismatch,
            DiagnosticKind::KTypeMismatch,
            DiagnosticKind::KUnresolvedReference,
        ],
        "expected K08001 for Int=UInt and Long=Meter in Sub and Local, and K06001 for Sub.LIMIT, got: {diagnostics:?}"
    );
}

#[test]
fn java_reads_erased_companion_field_and_kotlin_reads_java_field() {
    let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() else {
        vlie_test_support::lacks("the Kotlin standard library jar", false);
        return;
    };
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let library = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures/companion-value-props.jar");
    let mut jars = vec![jdk.clone()];
    for path in [stdlib, library] {
        let hash = vlie_runtime::hash_file(&path).expect("fixture classpath jar");
        jars.push(JarEntry::new(path, *hash.as_bytes()));
    }

    // Java still sees the JVM static field `public static final int LIMIT` on `lib.Base`.
    let java_source = r#"
class JavaClient {
    int ok = lib.Base.LIMIT;
    String bad = lib.Base.LIMIT;
}
"#;
    let (mut java_db, java_file) = TestDb::single_java(java_source);
    let java_cp = ClasspathInput::new(java_db.db(), Arc::from(jars.clone()));
    java_db.db_mut().set_classpath(java_cp);
    java_db.seal_workspace();
    let java_diags = vlie_inference_bodies::type_diagnostics(java_db.db(), java_file);
    let java_kinds: Vec<DiagnosticKind> = java_diags.iter().map(|d| d.kind).collect();
    assert_eq!(
        java_kinds,
        vec![DiagnosticKind::TypeMismatch],
        "Java should type lib.Base.LIMIT as int (accepting int, rejecting String), got: {java_diags:?}"
    );

    // Kotlin still sees Java fields on classes without Kotlin `@Metadata`.
    let kotlin_source = r#"
fun javaFields() {
    val ok: Int = java.lang.Integer.MAX_VALUE
    val bad: String = java.lang.Integer.MAX_VALUE
}
"#;
    let (mut kt_db, kt_file) = TestDb::single_kotlin(kotlin_source);
    let kt_cp = ClasspathInput::new(kt_db.db(), Arc::from(jars));
    kt_db.db_mut().set_classpath(kt_cp);
    kt_db.seal_workspace();
    let kt_diags = vlie_inference_bodies::type_diagnostics(kt_db.db(), kt_file);
    let kt_kinds: Vec<DiagnosticKind> = kt_diags.iter().map(|d| d.kind).collect();
    assert_eq!(
        kt_kinds,
        vec![DiagnosticKind::KTypeMismatch],
        "Kotlin should type java.lang.Integer.MAX_VALUE as Int (accepting Int, rejecting String), got: {kt_diags:?}"
    );
}

#[test]
fn value_class_companion_fixtures_record_matching_verdict_hashes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    for rel in [
        "tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_value-class-companion-property.kt",
        "tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_unsigned-companion-constants.kt",
    ] {
        let bytes = std::fs::read(root.join(rel)).expect("fixture file");
        let expected = vlie_fixtures::fixture_source_hash(&bytes);
        let text = std::str::from_utf8(&bytes).expect("utf-8 fixture");
        let (_, value) = text
            .lines()
            .map_while(vlie_fixtures::fixture_header_line)
            .find(|(key, _)| *key == "verdict")
            .expect("verdict header");
        let verdict = vlie_fixtures::Verdict::parse(value).expect("valid verdict header");
        assert_eq!(
            verdict.source_hash, expected,
            "{rel} verdict hash must match fixture_source_hash"
        );
    }
}
