// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::{path::Path, sync::Arc};
use vlie_common::DiagnosticKind;
use vlie_salsa::{ClasspathInput, JarEntry, TestDb};

fn java_diagnostics_with_overloads_jar(source: &str) -> Vec<vlie_common::Diagnostic> {
    let (mut db, sf) = TestDb::single_java(source);
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-stubs/tests/fixtures");
    let jar_path = fixtures.join("kotlin-java-overloads.jar");
    let content = std::fs::read(&jar_path).expect("kotlin-java-overloads.jar fixture");
    let hash = vlie_common::ContentHash::of_bytes(&content);
    let mut jars = vec![JarEntry::new(jar_path, *hash.as_bytes())];
    if let Some(jdk_path) = vlie_stubs::detect_jdk().path() {
        jars.push(JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]));
    }
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();

    vlie_hir::file_functions(db.db(), sf)
        .into_iter()
        .flat_map(|func| vlie_infer::inference(db.db(), func).diagnostics.clone())
        .collect()
}

/// A Kotlin class file with a `DeprecationLevel.HIDDEN` `@JvmStatic` overload
/// (emitted `ACC_SYNTHETIC`) beside a visible supertype overload must not
/// duplicate the visible method or report `J11006` when Java passes the
/// subtype. `javac --release 17` accepts `EventSources.createFactory(client)`
/// and rejects `AmbiguousOverloads.pick(dual)` with `compiler.err.ref.ambiguous`.
#[test]
fn java_selects_non_hidden_kotlin_class_file_overload() {
    let valid = java_diagnostics_with_overloads_jar(
        r#"
import lib.overloads.Client;
import lib.overloads.EventSource;
import lib.overloads.EventSources;

class Use {
    EventSource.Factory factory(Client client) {
        return EventSources.createFactory(client);
    }
}
"#,
    );
    assert!(
        !valid
            .iter()
            .any(|d| d.kind == DiagnosticKind::AmbiguousMethodInvocation),
        "Java call to EventSources.createFactory(client) must not be ambiguous, got {valid:?}"
    );
    assert!(
        valid.is_empty(),
        "expected no diagnostics for EventSources.createFactory(client), got {valid:?}"
    );

    let ambiguous = java_diagnostics_with_overloads_jar(
        r#"
import lib.overloads.DualClient;
import lib.overloads.EventSource;
import lib.overloads.AmbiguousOverloads;

class UseAmbiguous {
    EventSource.Factory pick(DualClient client) {
        return AmbiguousOverloads.pick(client);
    }
}
"#,
    );
    assert!(
        ambiguous
            .iter()
            .any(|d| d.kind == DiagnosticKind::AmbiguousMethodInvocation),
        "genuinely ambiguous Kotlin class-file overloads must still report J11006, got {ambiguous:?}"
    );
}

/// When both subtype and supertype `@JvmStatic` overloads are visible in a
/// Kotlin class file, Java selects the strictly more specific subtype overload
/// (`pick(Client): String` over `pick(Call.Factory): Int`).
#[test]
fn java_selects_strictly_more_specific_visible_kotlin_class_file_overload() {
    let (mut db, sf) = TestDb::single_java(
        r#"
import lib.overloads.Call;
import lib.overloads.Client;
import lib.overloads.VisibleOverloads;

class Use {
    String subtypeWins(Client client) {
        return VisibleOverloads.pick(client);
    }

    int supertypeMatches(Call.Factory factory) {
        return VisibleOverloads.pick(factory);
    }
}
"#,
    );
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-stubs/tests/fixtures");
    let jar_path = fixtures.join("kotlin-java-overloads.jar");
    let content = std::fs::read(&jar_path).expect("kotlin-java-overloads.jar fixture");
    let hash = vlie_common::ContentHash::of_bytes(&content);
    let mut jars = vec![JarEntry::new(jar_path, *hash.as_bytes())];
    if let Some(jdk_path) = vlie_stubs::detect_jdk().path() {
        jars.push(JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]));
    }
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();

    let db = db.db();
    let view = vlie_def::ClassViewKey::of_file(db, sf.file_id(db));
    let mut resolved_params = Vec::new();
    for func in vlie_hir::file_functions(db, sf) {
        let result = vlie_infer::inference(db, func);
        assert!(
            result.diagnostics.is_empty(),
            "expected no diagnostics for VisibleOverloads.pick, got {:?}",
            result.diagnostics
        );
        for (_, def) in result.call_resolutions.iter() {
            if let vlie_hir::DefKind::Function(member) = def.kind {
                let decl = vlie_def::type_decl_in(db, view, member.owner);
                let params = decl.member_param_type_refs(db, member.index);
                if let Some(vlie_def::TypeRef::Named { name, .. }) = params.first() {
                    resolved_params.push(name.as_str().to_string());
                }
            }
        }
    }
    assert_eq!(resolved_params, vec!["Client", "Factory"]);
}

/// Kotlin callers of the same class-file object also resolve cleanly to the
/// visible `Call.Factory` overload without seeing a duplicate or hidden member.
#[test]
fn kotlin_caller_resolves_non_hidden_class_file_overload() {
    let (mut db, sf) = TestDb::single_kotlin(
        r#"
import lib.overloads.Client
import lib.overloads.EventSource
import lib.overloads.EventSources

fun factory(client: Client): EventSource.Factory = EventSources.createFactory(client)
"#,
    );
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-stubs/tests/fixtures");
    let jar_path = fixtures.join("kotlin-java-overloads.jar");
    let content = std::fs::read(&jar_path).expect("kotlin-java-overloads.jar fixture");
    let hash = vlie_common::ContentHash::of_bytes(&content);
    let mut jars = vec![JarEntry::new(jar_path, *hash.as_bytes())];
    if let Some(jdk_path) = vlie_stubs::detect_jdk().path() {
        jars.push(JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]));
    }
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();

    let db = db.db();
    let view = vlie_def::ClassViewKey::of_file(db, sf.file_id(db));
    let mut selected_param_names = Vec::new();
    for func in vlie_hir::file_functions(db, sf) {
        let result = vlie_infer::inference(db, func);
        assert!(
            result.diagnostics.is_empty(),
            "Kotlin call to EventSources.createFactory(client) must have no diagnostics, got {:?}",
            result.diagnostics
        );
        for (_, def) in result.call_resolutions.iter() {
            if let vlie_hir::DefKind::Function(member) = def.kind {
                let decl = vlie_def::type_decl_in(db, view, member.owner);
                let names = decl
                    .kotlin_value_parameter_names(member.index)
                    .expect("selected Kotlin class-file overload must carry parameter metadata");
                selected_param_names.push(names);
            }
        }
    }
    assert_eq!(selected_param_names, vec![vec!["callFactory".to_string()]]);
}

/// Real-archive verification against `okhttp-jvm` and `okhttp-sse` 5.5.1 from
/// the local Maven cache when present: the reduced Jooby caller resolves
/// `EventSources.createFactory(client)` to `Call.Factory` with no `J11006`.
#[test]
fn java_accepts_real_okhttp_sse_event_sources_when_cached() {
    let Some(home) = std::env::var_os("HOME") else {
        return;
    };
    let repo = Path::new(&home).join(".m2/repository/com/squareup/okhttp3");
    let okhttp_jvm = repo.join("okhttp-jvm/5.5.1/okhttp-jvm-5.5.1.jar");
    let okhttp_sse = repo.join("okhttp-sse/5.5.1/okhttp-sse-5.5.1.jar");
    if !okhttp_jvm.is_file() || !okhttp_sse.is_file() {
        return;
    }

    let (mut db, sf) = TestDb::single_java(
        r#"
import okhttp3.OkHttpClient;
import okhttp3.sse.EventSource;
import okhttp3.sse.EventSources;

class Use {
    EventSource.Factory factory(OkHttpClient client) {
        return EventSources.createFactory(client);
    }
}
"#,
    );
    let mut jars = Vec::new();
    for path in [&okhttp_jvm, &okhttp_sse] {
        let content = std::fs::read(path).expect("read cached okhttp jar");
        let hash = vlie_common::ContentHash::of_bytes(&content);
        jars.push(JarEntry::new(path.clone(), *hash.as_bytes()));
    }
    if let Some(jdk_path) = vlie_stubs::detect_jdk().path() {
        jars.push(JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]));
    }
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();

    let db = db.db();
    let view = vlie_def::ClassViewKey::of_file(db, sf.file_id(db));
    let mut selected_params = Vec::new();
    for func in vlie_hir::file_functions(db, sf) {
        let result = vlie_infer::inference(db, func);
        assert!(
            result.diagnostics.is_empty(),
            "expected no diagnostics against okhttp-jvm/okhttp-sse 5.5.1, got {:?}",
            result.diagnostics
        );
        for (_, def) in result.call_resolutions.iter() {
            if let vlie_hir::DefKind::Function(member) = def.kind {
                let decl = vlie_def::type_decl_in(db, view, member.owner);
                let params = decl.member_param_type_refs(db, member.index);
                if let Some(vlie_def::TypeRef::Named { name, .. }) = params.first() {
                    selected_params.push(name.as_str().to_string());
                }
            }
        }
    }
    assert_eq!(selected_params, vec!["Factory"]);
}

/// A Kotlin `@file:JvmMultifileClass` overload family (`flowOf(vararg T)` +
/// `flowOf(T)`) must select the non-vararg overload for a single argument,
/// the vararg overload for multiple arguments and zero arguments, and report
/// zero `K06008` ambiguities, while a genuinely ambiguous overload pair in the
/// same multifile facade still reports `K06008`.
#[test]
fn kotlin_selects_multifile_class_file_overloads_by_arity_and_specificity() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-stubs/tests/fixtures");
    let jar_path = fixtures.join("kotlin-multifile-overloads.jar");
    let content = std::fs::read(&jar_path).expect("kotlin-multifile-overloads.jar fixture");
    let hash = vlie_common::ContentHash::of_bytes(&content);
    let mut jars = vec![JarEntry::new(jar_path, *hash.as_bytes())];
    if let Some(stdlib) = vlie_stubs::detect_kotlin_stdlib() {
        let fp = vlie_stubs::archive_version_fingerprint(&stdlib);
        jars.push(JarEntry::new(stdlib, fp));
    }
    if let Some(jdk_path) = vlie_stubs::detect_jdk().path() {
        jars.push(JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]));
    }

    let (mut db, sf) = TestDb::single_kotlin(
        r#"
import lib.flow.Flow
import lib.flow.flowOf

fun single(): Flow<Int> = flowOf(1)
fun many(): Flow<Int> = flowOf(1, 2)
fun empty(): Flow<Int> = flowOf<Int>()
"#,
    );
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars.as_slice()));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();

    let db = db.db();
    let view = vlie_def::ClassViewKey::of_file(db, sf.file_id(db));
    let mut selected_param_names = Vec::new();
    for func in vlie_hir::file_functions(db, sf) {
        let result = vlie_infer::inference(db, func);
        assert!(
            !result
                .diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::KOverloadResolutionAmbiguity),
            "multifile flowOf calls must not report K06008, got {:?}",
            result.diagnostics
        );
        assert!(
            result.diagnostics.is_empty(),
            "expected no diagnostics for multifile flowOf calls, got {:?}",
            result.diagnostics
        );
        for (_, def) in result.call_resolutions.iter() {
            if let vlie_hir::DefKind::Function(member) = def.kind {
                let decl = vlie_def::type_decl_in(db, view, member.owner);
                let names = decl
                    .kotlin_value_parameter_names(member.index)
                    .expect("selected multifile overload must carry parameter metadata");
                selected_param_names.push(names);
            }
        }
    }
    assert_eq!(
        selected_param_names,
        vec![
            vec!["value".to_string()],
            vec!["elements".to_string()],
            vec!["elements".to_string()],
        ]
    );

    let (mut amb_db, amb_sf) = TestDb::single_kotlin(
        r#"
import lib.flow.Both
import lib.flow.pick

fun ambiguous(b: Both): Int = pick(b)
"#,
    );
    let classpath = ClasspathInput::new(amb_db.db(), Arc::from(jars.as_slice()));
    amb_db.db_mut().set_classpath(classpath);
    amb_db.seal_workspace();

    let amb_diags: Vec<_> = vlie_hir::file_functions(amb_db.db(), amb_sf)
        .into_iter()
        .flat_map(|func| vlie_infer::inference(amb_db.db(), func).diagnostics.clone())
        .collect();
    assert!(
        amb_diags
            .iter()
            .any(|d| d.kind == DiagnosticKind::KOverloadResolutionAmbiguity),
        "genuinely ambiguous multifile overloads must still report K06008, got {amb_diags:?}"
    );
}

/// Star-imported and package-qualified calls to a `@file:JvmMultifileClass`
/// overload family share `classpath_package_members` and must also select
/// each overload once without `K06008`, while preserving genuine ambiguity.
#[test]
fn kotlin_selects_multifile_overloads_via_star_import_and_package_qualifier() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-stubs/tests/fixtures");
    let jar_path = fixtures.join("kotlin-multifile-overloads.jar");
    let content = std::fs::read(&jar_path).expect("kotlin-multifile-overloads.jar fixture");
    let hash = vlie_common::ContentHash::of_bytes(&content);
    let mut jars = vec![JarEntry::new(jar_path, *hash.as_bytes())];
    if let Some(stdlib) = vlie_stubs::detect_kotlin_stdlib() {
        let fp = vlie_stubs::archive_version_fingerprint(&stdlib);
        jars.push(JarEntry::new(stdlib, fp));
    }
    if let Some(jdk_path) = vlie_stubs::detect_jdk().path() {
        jars.push(JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]));
    }

    let (mut db, sf) = TestDb::single_kotlin(
        r#"
import lib.flow.*

fun starSingle(): Flow<Int> = flowOf(1)
fun starMany(): Flow<Int> = flowOf(1, 2)
fun starEmpty(): Flow<Int> = flowOf<Int>()

fun qualSingle(): Flow<Int> = lib.flow.flowOf(1)
fun qualMany(): Flow<Int> = lib.flow.flowOf(1, 2)
fun qualEmpty(): Flow<Int> = lib.flow.flowOf<Int>()
"#,
    );
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars.as_slice()));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();

    let db = db.db();
    let view = vlie_def::ClassViewKey::of_file(db, sf.file_id(db));
    let mut selected_param_names = Vec::new();
    for func in vlie_hir::file_functions(db, sf) {
        let result = vlie_infer::inference(db, func);
        assert!(
            result.diagnostics.is_empty(),
            "expected no diagnostics for star/package-qualified multifile flowOf calls, got {:?}",
            result.diagnostics
        );
        for (_, def) in result.call_resolutions.iter() {
            if let vlie_hir::DefKind::Function(member) = def.kind {
                let decl = vlie_def::type_decl_in(db, view, member.owner);
                let names = decl
                    .kotlin_value_parameter_names(member.index)
                    .expect("selected multifile overload must carry parameter metadata");
                selected_param_names.push(names);
            }
        }
    }
    assert_eq!(
        selected_param_names,
        vec![
            vec!["value".to_string()],
            vec!["elements".to_string()],
            vec!["elements".to_string()],
            vec!["value".to_string()],
            vec!["elements".to_string()],
            vec!["elements".to_string()],
        ]
    );

    let (mut amb_db, amb_sf) = TestDb::single_kotlin(
        r#"
import lib.flow.*

fun starAmbiguous(b: Both): Int = pick(b)
fun qualAmbiguous(b: Both): Int = lib.flow.pick(b)
"#,
    );
    let classpath = ClasspathInput::new(amb_db.db(), Arc::from(jars.as_slice()));
    amb_db.db_mut().set_classpath(classpath);
    amb_db.seal_workspace();

    let amb_diags: Vec<_> = vlie_hir::file_functions(amb_db.db(), amb_sf)
        .into_iter()
        .flat_map(|func| vlie_infer::inference(amb_db.db(), func).diagnostics.clone())
        .collect();
    let amb_count = amb_diags
        .iter()
        .filter(|d| d.kind == DiagnosticKind::KOverloadResolutionAmbiguity)
        .count();
    assert_eq!(
        amb_count, 2,
        "expected K06008 on both star-imported and package-qualified ambiguous calls, got {amb_diags:?}"
    );
}
