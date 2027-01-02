// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::{collections::BTreeMap, path::Path, sync::Arc};
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::DefKind;
use vlie_salsa::{
    ClassOutputDirectory, ClasspathInput, Compilation, CompilationId, FileCompilations, JarEntry,
    Language, SourceFile, TestDb,
};
use vlie_type_model::constant::{Constant, UnsignedType};

fn setup_with_fixture_jar(
    language: Language,
    jar_name: &str,
    source: &str,
) -> (TestDb, SourceFile) {
    let (mut db, sf) = match language {
        Language::Java => TestDb::single_java(source),
        _ => TestDb::single_kotlin(source),
    };
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-binary-library-tests/tests/fixtures");
    let jar_path = fixtures.join(jar_name);
    let content = std::fs::read(&jar_path)
        .unwrap_or_else(|e| panic!("failed to read fixture jar {jar_name}: {e}"));
    let hash = vlie_core::ContentHash::of_bytes(&content);
    let mut jars = vec![JarEntry::new(jar_path, *hash.as_bytes())];
    if language.is_kotlin()
        && let Some(stdlib_path) = vlie_binary_archives::detect_kotlin_stdlib()
    {
        let stdlib_bytes = std::fs::read(&stdlib_path).expect("kotlin-stdlib jar");
        let stdlib_hash = vlie_core::ContentHash::of_bytes(&stdlib_bytes);
        jars.push(JarEntry::new(stdlib_path, *stdlib_hash.as_bytes()));
    }
    if let Some(jdk_path) = vlie_binary_archives::detect_jdk().path() {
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
) -> Vec<vlie_diagnostics::Diagnostic> {
    let (db, sf) = setup_with_fixture_jar(language, jar_name, source);
    vlie_hir_queries::file_functions(db.db(), sf)
        .into_iter()
        .flat_map(|func| {
            vlie_inference_bodies::inference(db.db(), func)
                .diagnostics
                .clone()
        })
        .collect()
}

fn kotlin_diagnostics_with_multifile_jar(source: &str) -> Vec<vlie_diagnostics::Diagnostic> {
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

/// `vlie_declaration_index::classpath_package_members` must exclude the `@Metadata(k = 4)`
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
    let view = vlie_declaration_index::ClassViewKey::of_file(db, file_id);
    let facade_tid = vlie_declaration_index::classpath_type_id(db, "lib.multifile", "AssertionsKt")
        .expect("AssertionsKt");
    let part_tid = vlie_declaration_index::classpath_type_id(
        db,
        "lib.multifile",
        "AssertionsKt__AssertionsKt",
    )
    .expect("AssertionsKt__AssertionsKt");

    assert!(
        vlie_declaration_index::type_decl_in(db, view, facade_tid).is_kotlin_multifile_facade(db)
    );
    assert!(
        !vlie_declaration_index::type_decl_in(db, view, part_tid).is_kotlin_multifile_facade(db)
    );

    for name in ["assertEquals", "assertNull"] {
        let owners: Vec<_> =
            vlie_declaration_index::classpath_package_members(db, view, "lib.multifile", name)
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
    let view = vlie_declaration_index::ClassViewKey::of_file(db, file_id);

    let mut found_constants = Vec::new();
    for func in vlie_hir_queries::file_functions(db, sf) {
        let body = vlie_hir_queries::function_body(db, func);
        let result = vlie_inference_bodies::inference(db, func);
        assert!(
            result.diagnostics.is_empty(),
            "multifile property reads/writes must have no diagnostics, got {:?}",
            result.diagnostics
        );
        for (expr, data) in body.body.exprs.iter() {
            let vlie_hir_queries::Expr::Path(path) = data else {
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
            let decl = vlie_declaration_index::type_decl_in(db, view, member.owner);
            let constant = decl.kotlin_member_constant(db, file_id, member.owner, member.index);
            let ty = result
                .expr_types
                .get(expr)
                .map(|ty| vlie_inference_bodies::TypePrinter::new(db).display_type(ty));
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
    let view = vlie_declaration_index::ClassViewKey::of_file(db, file_id);

    let mut signed_const = None;
    for func in vlie_hir_queries::file_functions(db, sf) {
        let body = vlie_hir_queries::function_body(db, func);
        let result = vlie_inference_bodies::inference(db, func);
        assert!(
            result.diagnostics.is_empty(),
            "unmapped multifile JAR must have no diagnostics, got {:?}",
            result.diagnostics
        );
        for (expr, data) in body.body.exprs.iter() {
            if let vlie_hir_queries::Expr::Path(path) = data
                && path.segments.first().map(|s| s.as_str()) == Some("SIGNED_CONST")
                && let Some(def) = result.path_resolutions.get(expr)
                && let DefKind::Property(member) = def.kind
            {
                let decl = vlie_declaration_index::type_decl_in(db, view, member.owner);
                signed_const = decl.kotlin_member_constant(db, file_id, member.owner, member.index);
            }
        }
    }
    assert_eq!(signed_const, Some(Constant::Int(42)));
}

/// Regression for #3241: when compiled self-output on the classpath provides
/// a file facade with the same FQN as a workspace source file in the same
/// package (e.g. Android instrumentation tests), source top-level functions
/// shadow that own-compilation output archive across unqualified lookup,
/// explicit imports, and package-qualified calls without reporting `K06008`
/// or leaking deleted declarations. Conversely, an independent library archive
/// (not the source compilation's own output) stays visible alongside a
/// same-facade-name workspace source file holding only a class or different
/// top-level functions, matching `kotlinc 2.4.20`.
#[test]
fn source_top_level_facade_shadows_same_fqn_classpath_facade() {
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-binary-library-tests/tests/fixtures");
    let jar_path = fixtures.join("kotlin-multifile-assertions.jar");
    let build_jars = || {
        let content = std::fs::read(&jar_path).expect("kotlin-multifile-assertions.jar");
        let hash = vlie_core::ContentHash::of_bytes(&content);
        let mut jars = vec![JarEntry::new(jar_path.clone(), *hash.as_bytes())];
        if let Some(stdlib_path) = vlie_binary_archives::detect_kotlin_stdlib() {
            let stdlib_bytes = std::fs::read(&stdlib_path).expect("kotlin-stdlib jar");
            let stdlib_hash = vlie_core::ContentHash::of_bytes(&stdlib_bytes);
            jars.push(JarEntry::new(stdlib_path, *stdlib_hash.as_bytes()));
        }
        if let Some(jdk_path) = vlie_binary_archives::detect_jdk().path() {
            jars.push(JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]));
        }
        jars
    };

    // 1. Own-compilation output archive: source facade shadows same-FQN facade
    // across unqualified calls, explicit imports, and package-qualified calls.
    {
        let mut db = TestDb::new();
        let (decl_sf, decl_id) = db.add_kotlin(
            r#"
@file:JvmName("AssertionsKt__AssertionsKt")
package lib.multifile

fun assertEquals(expected: Any?, actual: Any?, message: String? = null) {}

fun selfCaller() {
    assertEquals(1, 1, "self")
}
"#,
        );
        let (sibling_sf, sibling_id) = db.add_kotlin(
            r#"
package lib.multifile

fun siblingCaller() {
    assertEquals(1, 1, "sibling")
}

fun deletedUnqualified() {
    assertNull(null, "deleted")
}

fun deletedQualified() {
    lib.multifile.assertNull(null, "deleted")
}
"#,
        );
        let (importer_sf, importer_id) = db.add_kotlin(
            r#"
package caller
import lib.multifile.assertNull

fun deletedImported() {
    assertNull(null, "deleted")
}
"#,
        );
        let comp_id = CompilationId {
            module: "app".into(),
            name: "androidTest".into(),
        };
        let mut by_file = BTreeMap::new();
        by_file.insert(decl_id, comp_id.clone());
        by_file.insert(sibling_id, comp_id.clone());
        by_file.insert(importer_id, comp_id.clone());
        let mut comps = BTreeMap::new();
        comps.insert(
            comp_id,
            Compilation {
                class_output_dir: ClassOutputDirectory::Present(jar_path.clone()),
                ..Compilation::default()
            },
        );
        let fc = FileCompilations::new(db.db(), by_file, comps);
        db.db_mut().set_file_compilations(fc);
        let classpath = ClasspathInput::new(db.db(), Arc::from(build_jars()));
        db.db_mut().set_classpath(classpath);
        db.seal_workspace();

        let decl_diags: Vec<_> = vlie_hir_queries::file_functions(db.db(), decl_sf)
            .into_iter()
            .flat_map(|func| {
                vlie_inference_bodies::inference(db.db(), func)
                    .diagnostics
                    .clone()
            })
            .collect();
        assert!(
            decl_diags.is_empty(),
            "source facade shadowing own-output facade must not report K06008, got {decl_diags:?}"
        );
        let sibling_funcs = vlie_hir_queries::file_functions(db.db(), sibling_sf);
        assert!(
            vlie_inference_bodies::inference(db.db(), sibling_funcs[0])
                .diagnostics
                .is_empty(),
            "sibling call to source facade member must stay clean, got {:?}",
            vlie_inference_bodies::inference(db.db(), sibling_funcs[0]).diagnostics
        );
        for (label, func) in [
            ("unqualified", sibling_funcs[1]),
            ("package-qualified", sibling_funcs[2]),
        ] {
            let diags = &vlie_inference_bodies::inference(db.db(), func).diagnostics;
            assert!(
                diags
                    .iter()
                    .any(|d| d.kind == DiagnosticKind::KUnresolvedReference),
                "deleted member must not leak via {label} call from own compilation output, got {diags:?}"
            );
        }
        let import_map = vlie_name_resolution::file_import_map(db.db(), importer_sf);
        assert!(
            import_map
                .diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::KUnresolvedReference)
                || vlie_inference_bodies::inference(
                    db.db(),
                    vlie_hir_queries::file_functions(db.db(), importer_sf)[0]
                )
                .diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::KUnresolvedReference),
            "deleted member must not leak via explicit import from own compilation output"
        );
    }

    // 2. Independent library archive beside a source file of the same facade
    // name holding only a class: library facade members remain callable.
    {
        let mut db = TestDb::new();
        let (_, _) = db.add_kotlin(
            r#"
@file:JvmName("AssertionsKt__AssertionsKt")
package lib.multifile

class OnlyClass
"#,
        );
        let (caller_sf, _) = db.add_kotlin(
            r#"
package lib.multifile

fun callLibraryBesideClassOnlySource() {
    assertNull(null, "from lib")
}
"#,
        );
        let classpath = ClasspathInput::new(db.db(), Arc::from(build_jars()));
        db.db_mut().set_classpath(classpath);
        db.seal_workspace();

        let diags: Vec<_> = vlie_hir_queries::file_functions(db.db(), caller_sf)
            .into_iter()
            .flat_map(|func| {
                vlie_inference_bodies::inference(db.db(), func)
                    .diagnostics
                    .clone()
            })
            .collect();
        assert!(
            diags.is_empty(),
            "library facade beside class-only source file must stay visible, got {diags:?}"
        );
    }

    // 3. Independent library archive beside a source file of the same facade
    // name holding top-level functions: both library and source functions work.
    {
        let mut db = TestDb::new();
        let (_, _) = db.add_kotlin(
            r#"
@file:JvmName("AssertionsKt__AssertionsKt")
package lib.multifile

fun fromSource(): Int = 1
"#,
        );
        let (caller_sf, _) = db.add_kotlin(
            r#"
package lib.multifile

fun callBothLibAndSource(): Int {
    assertNull(null, "from lib")
    return fromSource()
}
"#,
        );
        let classpath = ClasspathInput::new(db.db(), Arc::from(build_jars()));
        db.db_mut().set_classpath(classpath);
        db.seal_workspace();

        let diags: Vec<_> = vlie_hir_queries::file_functions(db.db(), caller_sf)
            .into_iter()
            .flat_map(|func| {
                vlie_inference_bodies::inference(db.db(), func)
                    .diagnostics
                    .clone()
            })
            .collect();
        assert!(
            diags.is_empty(),
            "library and source members of same facade name must coexist for independent library, got {diags:?}"
        );
    }
}

/// Regression for #2767 and #3078: when two classpath archives in the same
/// package export the same generic/defaulted Kotlin library callable (such as
/// KMP metadata + JVM test jars for `kotlin.test.assertEquals` or
/// `kotlinx.coroutines.runBlocking`), overload selection deduplicates identical
/// same-package library signatures up to type-parameter renaming while
/// keeping genuinely ambiguous overloads flagged with `K06008`.
#[test]
fn duplicate_same_package_library_generic_callables_resolve_uniquely() {
    let (mut db, sf) = TestDb::single_kotlin(
        r#"
import lib.multifile.Both
import lib.multifile.assertEquals
import lib.multifile.assertNull
import lib.multifile.emptyFlow
import lib.multifile.pick

fun checkOk() {
    assertEquals(1, 1, "message")
    assertNull(null, "message")
    val flow = emptyFlow<Int>()
    flow.hashCode()
}

fun checkAmbiguous() {
    pick(Both())
}
"#,
    );
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-binary-library-tests/tests/fixtures");
    let mut jars = Vec::new();
    for jar_name in [
        "kotlin-multifile-assertions.jar",
        "kotlin-multifile-assertions-unmapped.jar",
    ] {
        let jar_path = fixtures.join(jar_name);
        let content = std::fs::read(&jar_path).expect(jar_name);
        let hash = vlie_core::ContentHash::of_bytes(&content);
        jars.push(JarEntry::new(jar_path, *hash.as_bytes()));
    }
    if let Some(stdlib_path) = vlie_binary_archives::detect_kotlin_stdlib() {
        let stdlib_bytes = std::fs::read(&stdlib_path).expect("kotlin-stdlib jar");
        let stdlib_hash = vlie_core::ContentHash::of_bytes(&stdlib_bytes);
        jars.push(JarEntry::new(stdlib_path, *stdlib_hash.as_bytes()));
    }
    if let Some(jdk_path) = vlie_binary_archives::detect_jdk().path() {
        jars.push(JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]));
    }
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();

    let funcs = vlie_hir_queries::file_functions(db.db(), sf);
    let ok_diags = &vlie_inference_bodies::inference(db.db(), funcs[0]).diagnostics;
    assert!(
        ok_diags.is_empty(),
        "duplicate same-package library callables must resolve uniquely, got {ok_diags:?}"
    );
    let amb_diags = &vlie_inference_bodies::inference(db.db(), funcs[1]).diagnostics;
    assert!(
        amb_diags
            .iter()
            .any(|d| d.kind == DiagnosticKind::KOverloadResolutionAmbiguity),
        "genuinely ambiguous overloads must still report K06008, got {amb_diags:?}"
    );
}

/// Regression for #3002: in a modeled multi-compilation JVM project with real
/// `kotlin-stdlib` and JDK archives on the compilation's classpath and Kotlin
/// language version 2.3, expected receiver-function types propagate through
/// nested generic `mapOf` and `to` calls while still rejecting unresolved
/// members inside the nested receiver lambda.
#[test]
fn modeled_project_nested_map_receiver_lambdas_infer_cleanly() {
    let mut db = TestDb::new();
    let (main_sf, main_id) = db.add_kotlin(
        r#"
package sdk.server

class Registry {
    fun method() {}
}
"#,
    );
    let (test_sf, test_id) = db.add_kotlin(
        r#"
package sdk.server

fun nestedClean(): Map<String, Map<String, Registry.() -> Unit>> =
    mapOf<String, Map<String, Registry.() -> Unit>>(
        "outer" to mapOf("inner" to { method() }),
    )

fun nestedMissingMember(): Map<String, Map<String, Registry.() -> Unit>> =
    mapOf<String, Map<String, Registry.() -> Unit>>(
        "outer" to mapOf("inner" to { missingMethod() }),
    )
"#,
    );

    let mut jars = Vec::new();
    let mut archive_paths = Vec::new();
    if let Some(stdlib_path) = vlie_binary_archives::detect_kotlin_stdlib() {
        let stdlib_bytes = std::fs::read(&stdlib_path).expect("kotlin-stdlib jar");
        let stdlib_hash = vlie_core::ContentHash::of_bytes(&stdlib_bytes);
        archive_paths.push(stdlib_path.clone());
        jars.push(JarEntry::new(stdlib_path, *stdlib_hash.as_bytes()));
    }
    let jdk_platform = vlie_binary_archives::detect_jdk().path().map(|jdk_path| {
        let path = jdk_path.to_path_buf();
        jars.push(JarEntry::new(path.clone(), [0u8; 16]));
        vlie_salsa::PlatformArchive {
            path,
            release: None,
        }
    });

    let main_comp = CompilationId {
        module: "kotlin-sdk".into(),
        name: "main".into(),
    };
    let test_comp = CompilationId {
        module: "kotlin-sdk".into(),
        name: "test".into(),
    };
    let kotlinc = Arc::new(vlie_salsa::KotlincOptions::parse(&[
        "-language-version".to_string(),
        "2.3".to_string(),
    ]));
    let mut by_file = BTreeMap::new();
    by_file.insert(main_id, main_comp.clone());
    by_file.insert(test_id, test_comp.clone());
    let mut comps = BTreeMap::new();
    comps.insert(
        main_comp.clone(),
        Compilation {
            archives: Some(Arc::from(archive_paths.as_slice())),
            kotlinc: Some(Arc::clone(&kotlinc)),
            platform: jdk_platform.clone(),
            ..Compilation::default()
        },
    );
    comps.insert(
        test_comp,
        Compilation {
            archives: Some(Arc::from(archive_paths.as_slice())),
            kotlinc: Some(kotlinc),
            depends_on: vec![main_comp],
            platform: jdk_platform,
            ..Compilation::default()
        },
    );
    let fc = FileCompilations::new(db.db(), by_file, comps);
    db.db_mut().set_file_compilations(fc);
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();

    let _ = main_sf;
    let funcs = vlie_hir_queries::file_functions(db.db(), test_sf);
    let clean_diags = &vlie_inference_bodies::inference(db.db(), funcs[0]).diagnostics;
    assert!(
        clean_diags.is_empty(),
        "nested mapOf/to receiver lambda in modeled project must stay clean, got {clean_diags:?}"
    );
    let bad_diags = &vlie_inference_bodies::inference(db.db(), funcs[1]).diagnostics;
    assert!(
        bad_diags
            .iter()
            .any(|d| d.kind == DiagnosticKind::KUnresolvedReference),
        "unknown member inside nested mapOf/to receiver lambda must report K06004, got {bad_diags:?}"
    );
}

#[test]
fn function_value_extension_invoke_ranks_matching_arity_above_builtin_arity_mismatch() {
    let mut db = TestDb::new();
    let (sf, _) = db.add_kotlin(
        r#"
class Tag
operator fun (() -> Int).invoke(tag: Tag): String = "t"
operator fun ((String) -> Int).invoke(tag: Tag): String = "t"

fun extMatchesArity(f: () -> Int) {
    f.invoke(1)
}
fun bothWrongArity(f: () -> Int) {
    f.invoke(1, 2)
}
fun bothMatchArity(f: (String) -> Int) {
    f.invoke(1)
}
"#,
    );
    db.seal_workspace();
    let funcs = vlie_hir_queries::file_functions(db.db(), sf);
    let ext_diags = &vlie_inference_bodies::inference(db.db(), funcs[2]).diagnostics;
    assert!(
        ext_diags
            .iter()
            .any(|d| d.kind == DiagnosticKind::KInapplicableCandidate),
        "arity-matching extension invoke must report K11003, got {ext_diags:?}"
    );
    let wrong_arity_diags = &vlie_inference_bodies::inference(db.db(), funcs[3]).diagnostics;
    assert!(
        wrong_arity_diags
            .iter()
            .any(|d| d.kind == DiagnosticKind::KInvalidArgumentCount),
        "when both builtin and extension refuse arity, must report K11002, got {wrong_arity_diags:?}"
    );
    let both_match_diags = &vlie_inference_bodies::inference(db.db(), funcs[4]).diagnostics;
    assert!(
        both_match_diags
            .iter()
            .any(|d| d.kind == DiagnosticKind::KInapplicableCandidate),
        "when both builtin and extension match arity with wrong arg type, must report K11003, got {both_match_diags:?}"
    );
}

fn common_function_with_platform_output(
    jar_name: &str,
    source_path: &str,
    declaration_text: &str,
    caller_text: &str,
) -> (TestDb, SourceFile) {
    let (mut db, caller) = setup_with_fixture_jar(Language::Kotlin, jar_name, caller_text);
    let (_, declaration) = db.add_file_at(source_path, declaration_text, Language::Kotlin);
    let common = CompilationId {
        module: "lib".into(),
        name: "commonMain".into(),
    };
    let platform = CompilationId {
        module: "lib".into(),
        name: "jvmMain".into(),
    };
    let test = CompilationId {
        module: "lib".into(),
        name: "jvmTest".into(),
    };
    let jar_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures")
        .join(jar_name);
    let by_file = BTreeMap::from([
        (declaration, common.clone()),
        (caller.file_id(db.db()), test.clone()),
    ]);
    let compilations = BTreeMap::from([
        (
            common.clone(),
            Compilation {
                target_platform: vlie_core::TargetPlatform::Common,
                ..Compilation::default()
            },
        ),
        (
            platform.clone(),
            Compilation {
                kmp_depends_on: vec![common],
                class_output_dir: ClassOutputDirectory::Present(jar_path),
                ..Compilation::default()
            },
        ),
        (
            test,
            Compilation {
                depends_on: vec![platform],
                ..Compilation::default()
            },
        ),
    ]);
    let table = FileCompilations::new(db.db(), by_file, compilations);
    db.db_mut().set_file_compilations(table);
    db.seal_workspace();

    (db, caller)
}

/// The platform output of a refining source set contains the common source
/// function. A caller in another compilation sees that declaration once.
#[test]
fn common_top_level_function_and_platform_output_are_one_candidate() {
    let (db, caller) = common_function_with_platform_output(
        "kotlin-callables.jar",
        "src/commonMain/kotlin/Callables.kt",
        r#"
package lib.calls

fun launch(count: Int): Int = count
"#,
        r#"
package lib.calls

fun check(): Int = launch(1)
"#,
    );
    let diagnostics = vlie_inference_bodies::type_diagnostics(db.db(), caller);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

/// A multifile facade part and its common source also denote one candidate.
/// Distinct source overloads still compete in the same caller.
#[test]
fn common_multifile_function_and_platform_output_are_one_candidate() {
    let (db, caller) = common_function_with_platform_output(
        "kotlin-multifile-assertions.jar",
        "src/commonMain/kotlin/Assertions.kt",
        r#"
@file:JvmName("AssertionsKt")
@file:JvmMultifileClass
package lib.multifile

fun assertNull(actual: Any?, message: String? = null) {}
"#,
        r#"
package lib.multifile

fun check() {
    assertNull(null, "same")
}

interface First
interface Second
class BothTypes : First, Second
fun choose(value: First) {}
fun choose(value: Second) {}
fun ambiguous(value: BothTypes) {
    choose(value)
}
"#,
    );
    let diagnostics = vlie_inference_bodies::type_diagnostics(db.db(), caller);
    let reported: Vec<_> = diagnostics
        .iter()
        .map(|diagnostic| {
            (
                diagnostic.kind,
                diagnostic.args.first().map(|arg| arg.as_str()),
            )
        })
        .collect();
    assert_eq!(
        reported,
        [(DiagnosticKind::KOverloadResolutionAmbiguity, Some("choose"))],
        "only the call with distinct equally applicable declarations is ambiguous"
    );
}

/// The same name can denote distinct source and library declarations. A
/// named import brings both overloads into the scope.
#[test]
fn named_import_keeps_distinct_source_and_library_overloads() {
    let (mut db, caller) = setup_with_fixture_jar(
        Language::Kotlin,
        "kotlin-callables.jar",
        r#"
package client
import lib.calls.launch

fun fromLibrary(): Int = launch(1)
fun fromSource(): String = launch("name")
"#,
    );
    db.add_kotlin("package lib.calls\nfun launch(name: String): String = name");
    db.seal_workspace();
    let diagnostics = vlie_inference_bodies::type_diagnostics(db.db(), caller);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}
