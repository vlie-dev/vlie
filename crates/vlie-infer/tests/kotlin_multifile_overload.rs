// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::{path::Path, sync::Arc};
use vlie_common::DiagnosticKind;
use vlie_hir::DefKind;
use vlie_salsa::{ClasspathInput, JarEntry, Language, SourceFile, TestDb};
use vlie_types::constant::{Constant, UnsignedType};

fn setup_with_fixture_jar(
    language: Language,
    jar_name: &str,
    source: &str,
) -> (TestDb, SourceFile) {
    let (mut db, sf) = match language {
        Language::Java => TestDb::single_java(source),
        _ => TestDb::single_kotlin(source),
    };
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-stubs/tests/fixtures");
    let jar_path = fixtures.join(jar_name);
    let content = std::fs::read(&jar_path)
        .unwrap_or_else(|e| panic!("failed to read fixture jar {jar_name}: {e}"));
    let hash = vlie_common::ContentHash::of_bytes(&content);
    let mut jars = vec![JarEntry::new(jar_path, *hash.as_bytes())];
    if language.is_kotlin()
        && let Some(stdlib_path) = vlie_stubs::detect_kotlin_stdlib()
    {
        let stdlib_bytes = std::fs::read(&stdlib_path).expect("kotlin-stdlib jar");
        let stdlib_hash = vlie_common::ContentHash::of_bytes(&stdlib_bytes);
        jars.push(JarEntry::new(stdlib_path, *stdlib_hash.as_bytes()));
    }
    if let Some(jdk_path) = vlie_stubs::detect_jdk().path() {
        jars.push(JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]));
    }
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    (db, sf)
}

fn diagnostics_with_fixture_jar(
    language: Language,
    jar_name: &str,
    source: &str,
) -> Vec<vlie_common::Diagnostic> {
    let (db, sf) = setup_with_fixture_jar(language, jar_name, source);
    vlie_hir::file_functions(db.db(), sf)
        .into_iter()
        .flat_map(|func| vlie_infer::inference(db.db(), func).diagnostics.clone())
        .collect()
}

fn kotlin_diagnostics_with_multifile_jar(source: &str) -> Vec<vlie_common::Diagnostic> {
    diagnostics_with_fixture_jar(Language::Kotlin, "kotlin-multifile-assertions.jar", source)
}

/// A Kotlin `@file:JvmMultifileClass` emits the same JVM static method on both
/// its facade (`AssertionsKt`, metadata kind 4) and its part
/// (`AssertionsKt__AssertionsKt`, metadata kind 5). Calling `assertEquals` or
/// `assertNull` through explicit imports must resolve to the single source
/// callable without reporting `K06008`, while genuinely ambiguous overloads in
/// the same multifile facade must still report `K06008`.
#[test]
fn kotlin_multifile_assertions_resolve_without_ambiguity() {
    let valid = kotlin_diagnostics_with_multifile_jar(
        r#"
import lib.multifile.assertEquals
import lib.multifile.assertNull
import lib.multifile.describe

fun check() {
    assertEquals(1, 1, "same")
    assertNull(null, "null")
    assertEquals(1, 1, message = "same")
    assertNull(null, message = "null")
    val a: String = describe(1)
    val b: String = describe("x")
}
"#,
    );
    assert!(
        !valid
            .iter()
            .any(|d| d.kind == DiagnosticKind::KOverloadResolutionAmbiguity),
        "multifile facade/part assertions must not report K06008, got {valid:?}"
    );
    assert!(
        valid.is_empty(),
        "expected no diagnostics for multifile assertions, got {valid:?}"
    );

    let ambiguous = kotlin_diagnostics_with_multifile_jar(
        r#"
import lib.multifile.Both
import lib.multifile.pick

fun check() {
    pick(Both())
}
"#,
    );
    assert!(
        ambiguous
            .iter()
            .any(|d| d.kind == DiagnosticKind::KOverloadResolutionAmbiguity),
        "genuinely ambiguous multifile overloads must still report K06008, got {ambiguous:?}"
    );
}

/// A sole generic top-level function in a `@file:JvmMultifileClass` (such as
/// `kotlinx.coroutines.flow.emptyFlow` in `FlowKt` / `FlowKt__BuildersKt`)
/// must resolve to one callable without reporting `K06008`.
#[test]
fn kotlin_multifile_generic_empty_flow_resolves_without_ambiguity() {
    let diagnostics = kotlin_diagnostics_with_multifile_jar(
        r#"
import lib.multifile.emptyFlow

fun check() {
    val b = emptyFlow<Int>()
}
"#,
    );
    assert!(
        !diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::KOverloadResolutionAmbiguity),
        "multifile generic emptyFlow<Int>() must not report K06008, got {diagnostics:?}"
    );
    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics for emptyFlow<Int>(), got {diagnostics:?}"
    );
}

/// Star-importing a package with `@file:JvmMultifileClass` declarations must
/// also select each source callable once without reporting `K06008`.
#[test]
fn kotlin_multifile_star_import_resolves_without_ambiguity() {
    let diagnostics = kotlin_diagnostics_with_multifile_jar(
        r#"
import lib.multifile.*

fun check() {
    assertEquals(1, 1, "same")
    assertNull(null, "null")
    assertEquals(1, 1, message = "same")
    assertNull(null, message = "null")
    val b = emptyFlow<Int>()
}
"#,
    );
    assert!(
        !diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::KOverloadResolutionAmbiguity),
        "star-imported multifile callables must not report K06008, got {diagnostics:?}"
    );
    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics for star-imported multifile callables, got {diagnostics:?}"
    );
}

/// `vlie_def::classpath_package_members` must exclude the `@Metadata(k = 4)`
/// multifile forwarding facade (`AssertionsKt`) and expose only the
/// `@Metadata(k = 5)` part (`AssertionsKt__AssertionsKt`), while
/// `is_kotlin_multifile_facade` distinguishes the two.
#[test]
fn kotlin_multifile_package_members_skip_forwarding_facade() {
    let (db, sf) = setup_with_fixture_jar(
        Language::Kotlin,
        "kotlin-multifile-assertions.jar",
        "fun placeholder() {}",
    );
    let db = db.db();
    let file_id = sf.file_id(db);
    let view = vlie_def::ClassViewKey::of_file(db, file_id);
    let api = vlie_salsa::kotlin_api_version_of(db, file_id);
    let facade_tid =
        vlie_def::classpath_type_id(db, "lib.multifile", "AssertionsKt").expect("AssertionsKt");
    let part_tid = vlie_def::classpath_type_id(db, "lib.multifile", "AssertionsKt__AssertionsKt")
        .expect("AssertionsKt__AssertionsKt");

    assert!(vlie_def::type_decl_in(db, view, facade_tid).is_kotlin_multifile_facade(db));
    assert!(!vlie_def::type_decl_in(db, view, part_tid).is_kotlin_multifile_facade(db));

    for name in ["assertEquals", "assertNull"] {
        let owners: Vec<_> =
            vlie_def::classpath_package_members(db, view, "lib.multifile", name, api)
                .map(|(owner, _)| owner)
                .collect();
        assert_eq!(
            owners,
            vec![part_tid],
            "classpath_package_members must return only the k=5 part for {name}"
        );
    }
}

/// Package-qualified Kotlin calls (`lib.multifile.assertEquals`) and Java
/// static calls through the `@Metadata(k = 4)` facade (`AssertionsKt`) both
/// continue to resolve cleanly.
#[test]
fn kotlin_multifile_package_qualified_and_java_facade_calls_resolve() {
    let kt_diags = kotlin_diagnostics_with_multifile_jar(
        r#"
fun check() {
    lib.multifile.assertEquals(1, 1, "same")
    lib.multifile.assertNull(null, "null")
    val b = lib.multifile.emptyFlow<Int>()
}
"#,
    );
    assert!(
        kt_diags.is_empty(),
        "package-qualified multifile calls must have no diagnostics, got {kt_diags:?}"
    );

    let java_diags = diagnostics_with_fixture_jar(
        Language::Java,
        "kotlin-multifile-assertions.jar",
        r#"
import lib.multifile.AssertionsKt;
import lib.multifile.Flow;
import lib.multifile.FlowKt;

class Use {
    void check() {
        AssertionsKt.assertEquals(1, 1, "same");
        AssertionsKt.assertNull(null, "null");
        Flow<Integer> flow = FlowKt.emptyFlow();
    }
}
"#,
    );
    assert!(
        java_diags.is_empty(),
        "Java static calls through the k=4 multifile facade must stay clean, got {java_diags:?}"
    );
}

/// Sibling: a `@file:JvmMultifileClass` extension function (`Int.partTwo` in
/// `kotlin-callables.jar`) resolves cleanly as an extension without leaking
/// its `k = 4` facade forwarding stub (`Parts.partTwo(int)`) as a top-level
/// non-extension function in Kotlin.
#[test]
fn kotlin_multifile_extension_callable_does_not_leak_facade_stub() {
    let valid = diagnostics_with_fixture_jar(
        Language::Kotlin,
        "kotlin-callables.jar",
        r#"
import lib.calls.partOne
import lib.calls.partTwo

fun check(): Int = partOne() + 1.partTwo()
"#,
    );
    assert!(
        valid.is_empty(),
        "multifile partOne() and 1.partTwo() must resolve cleanly, got {valid:?}"
    );

    let leaked = diagnostics_with_fixture_jar(
        Language::Kotlin,
        "kotlin-callables.jar",
        r#"
import lib.calls.partTwo

fun bad(): Int = partTwo(1)
"#,
    );
    assert!(
        !leaked.is_empty(),
        "k=4 facade stub Parts.partTwo(int) must not be callable as a non-extension function in Kotlin"
    );
}

/// Multifile `const val` properties (both signed and unsigned) store their
/// only JVM `static final` field on the `@Metadata(k = 4)` facade while
/// package lookup resolves the `@Metadata(k = 5)` part. Reading their types
/// and `kotlin_member_constant` values, as well as plain `val`/`var`
/// properties, must succeed cleanly.
#[test]
fn kotlin_multifile_properties_and_const_values_resolve() {
    let source = r#"
import lib.multifile.SIGNED_CONST
import lib.multifile.UNSIGNED_CONST
import lib.multifile.plainVal
import lib.multifile.plainVar

fun check() {
    val s: Int = SIGNED_CONST
    val u: UInt = UNSIGNED_CONST
    val v: String = plainVal
    val r: Int = plainVar
    plainVar = 9
}
"#;
    let (db, sf) =
        setup_with_fixture_jar(Language::Kotlin, "kotlin-multifile-assertions.jar", source);
    let db = db.db();
    let file_id = sf.file_id(db);
    let view = vlie_def::ClassViewKey::of_file(db, file_id);

    let mut found_constants = Vec::new();
    for func in vlie_hir::file_functions(db, sf) {
        let body = vlie_hir::function_body(db, func);
        let result = vlie_infer::inference(db, func);
        assert!(
            result.diagnostics.is_empty(),
            "multifile property reads/writes must have no diagnostics, got {:?}",
            result.diagnostics
        );
        for (expr, data) in body.body.exprs.iter() {
            let vlie_hir::Expr::Path(path) = data else {
                continue;
            };
            let Some(name) = path.segments.first().map(|s| s.as_str()) else {
                continue;
            };
            if name != "SIGNED_CONST" && name != "UNSIGNED_CONST" {
                continue;
            }
            let def = result
                .path_resolutions
                .get(expr)
                .unwrap_or_else(|| panic!("expected path resolution for {name}"));
            let DefKind::Property(member) = def.kind else {
                panic!("expected Property resolution for {name}");
            };
            let decl = vlie_def::type_decl_in(db, view, member.owner);
            let constant = decl.kotlin_member_constant(db, file_id, member.owner, member.index);
            let ty = result
                .expr_types
                .get(expr)
                .map(|ty| vlie_infer::TypePrinter::new(db).display_type(ty));
            found_constants.push((name.to_owned(), ty, constant));
        }
    }

    assert_eq!(
        found_constants,
        vec![
            (
                "SIGNED_CONST".to_owned(),
                Some("Int".to_owned()),
                Some(Constant::Int(42)),
            ),
            (
                "UNSIGNED_CONST".to_owned(),
                Some("UInt".to_owned()),
                Some(Constant::Unsigned(UnsignedType::Int.from_bits(0x8000_0001))),
            ),
        ]
    );
}

/// An unmapped JAR (without `META-INF/*.kotlin_module`) exercises the
/// `unmapped_jars` branch of `kotlin_facade_candidates`. Multifile callables
/// and `const val` fields must still resolve without `K06008`.
#[test]
fn kotlin_multifile_unmapped_jar_without_kotlin_module_resolves() {
    let source = r#"
import lib.multifile.SIGNED_CONST
import lib.multifile.UNSIGNED_CONST
import lib.multifile.assertEquals
import lib.multifile.assertNull
import lib.multifile.emptyFlow
import lib.multifile.plainVal

fun check() {
    assertEquals(1, 1, "same")
    assertNull(null, "null")
    val flow = emptyFlow<Int>()
    val s: Int = SIGNED_CONST
    val u: UInt = UNSIGNED_CONST
    val v: String = plainVal
}
"#;
    let (db, sf) = setup_with_fixture_jar(
        Language::Kotlin,
        "kotlin-multifile-assertions-unmapped.jar",
        source,
    );
    let db = db.db();
    let file_id = sf.file_id(db);
    let view = vlie_def::ClassViewKey::of_file(db, file_id);

    let mut signed_const = None;
    for func in vlie_hir::file_functions(db, sf) {
        let body = vlie_hir::function_body(db, func);
        let result = vlie_infer::inference(db, func);
        assert!(
            result.diagnostics.is_empty(),
            "unmapped multifile JAR must have no diagnostics, got {:?}",
            result.diagnostics
        );
        for (expr, data) in body.body.exprs.iter() {
            if let vlie_hir::Expr::Path(path) = data
                && path.segments.first().map(|s| s.as_str()) == Some("SIGNED_CONST")
                && let Some(def) = result.path_resolutions.get(expr)
                && let DefKind::Property(member) = def.kind
            {
                let decl = vlie_def::type_decl_in(db, view, member.owner);
                signed_const = decl.kotlin_member_constant(db, file_id, member.owner, member.index);
            }
        }
    }
    assert_eq!(signed_const, Some(Constant::Int(42)));
}
