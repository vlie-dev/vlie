// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::{path::Path, sync::Arc};
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::{ClasspathInput, JarEntry, TestDb};

fn java_diagnostics_with_overloads_jar(source: &str) -> Vec<vlie_diagnostics::Diagnostic> {
    let (mut db, sf) = TestDb::single_java(source);
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-binary-library-tests/tests/fixtures");
    let jar_path = fixtures.join("kotlin-java-overloads.jar");
    let content = std::fs::read(&jar_path).expect("kotlin-java-overloads.jar fixture");
    let hash = vlie_core::ContentHash::of_bytes(&content);
    let mut jars = vec![JarEntry::new(jar_path, *hash.as_bytes())];
    if let Some(jdk_path) = vlie_binary_archives::detect_jdk().path() {
        jars.push(JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]));
    }
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();

    vlie_hir_queries::file_functions(db.db(), sf)
        .into_iter()
        .flat_map(|func| {
            vlie_inference_bodies::inference(db.db(), func)
                .diagnostics
                .clone()
        })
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
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-binary-library-tests/tests/fixtures");
    let jar_path = fixtures.join("kotlin-java-overloads.jar");
    let content = std::fs::read(&jar_path).expect("kotlin-java-overloads.jar fixture");
    let hash = vlie_core::ContentHash::of_bytes(&content);
    let mut jars = vec![JarEntry::new(jar_path, *hash.as_bytes())];
    if let Some(jdk_path) = vlie_binary_archives::detect_jdk().path() {
        jars.push(JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]));
    }
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();

    let db = db.db();
    let view = vlie_declaration_index::ClassViewKey::of_file(db, sf.file_id(db));
    let mut resolved_params = Vec::new();
    for func in vlie_hir_queries::file_functions(db, sf) {
        let result = vlie_inference_bodies::inference(db, func);
        assert!(
            result.diagnostics.is_empty(),
            "expected no diagnostics for VisibleOverloads.pick, got {:?}",
            result.diagnostics
        );
        for (_, def) in result.call_resolutions.iter() {
            if let vlie_hir_queries::DefKind::Function(member) = def.kind {
                let decl = vlie_declaration_index::type_decl_in(db, view, member.owner);
                let params = decl.member_param_type_refs(db, member.index);
                if let Some(vlie_item_tree::TypeRef::Named { name, .. }) = params.first() {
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
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-binary-library-tests/tests/fixtures");
    let jar_path = fixtures.join("kotlin-java-overloads.jar");
    let content = std::fs::read(&jar_path).expect("kotlin-java-overloads.jar fixture");
    let hash = vlie_core::ContentHash::of_bytes(&content);
    let mut jars = vec![JarEntry::new(jar_path, *hash.as_bytes())];
    if let Some(jdk_path) = vlie_binary_archives::detect_jdk().path() {
        jars.push(JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]));
    }
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();

    let db = db.db();
    let view = vlie_declaration_index::ClassViewKey::of_file(db, sf.file_id(db));
    let mut selected_param_names = Vec::new();
    for func in vlie_hir_queries::file_functions(db, sf) {
        let result = vlie_inference_bodies::inference(db, func);
        assert!(
            result.diagnostics.is_empty(),
            "Kotlin call to EventSources.createFactory(client) must have no diagnostics, got {:?}",
            result.diagnostics
        );
        for (_, def) in result.call_resolutions.iter() {
            if let vlie_hir_queries::DefKind::Function(member) = def.kind {
                let decl = vlie_declaration_index::type_decl_in(db, view, member.owner);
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
        let hash = vlie_core::ContentHash::of_bytes(&content);
        jars.push(JarEntry::new(path.clone(), *hash.as_bytes()));
    }
    if let Some(jdk_path) = vlie_binary_archives::detect_jdk().path() {
        jars.push(JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]));
    }
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();

    let db = db.db();
    let view = vlie_declaration_index::ClassViewKey::of_file(db, sf.file_id(db));
    let mut selected_params = Vec::new();
    for func in vlie_hir_queries::file_functions(db, sf) {
        let result = vlie_inference_bodies::inference(db, func);
        assert!(
            result.diagnostics.is_empty(),
            "expected no diagnostics against okhttp-jvm/okhttp-sse 5.5.1, got {:?}",
            result.diagnostics
        );
        for (_, def) in result.call_resolutions.iter() {
            if let vlie_hir_queries::DefKind::Function(member) = def.kind {
                let decl = vlie_declaration_index::type_decl_in(db, view, member.owner);
                let params = decl.member_param_type_refs(db, member.index);
                if let Some(vlie_item_tree::TypeRef::Named { name, .. }) = params.first() {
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
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-binary-library-tests/tests/fixtures");
    let jar_path = fixtures.join("kotlin-multifile-overloads.jar");
    let content = std::fs::read(&jar_path).expect("kotlin-multifile-overloads.jar fixture");
    let hash = vlie_core::ContentHash::of_bytes(&content);
    let mut jars = vec![JarEntry::new(jar_path, *hash.as_bytes())];
    if let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() {
        let fp = vlie_binary_archives::archive_version_fingerprint(&stdlib);
        jars.push(JarEntry::new(stdlib, fp));
    }
    if let Some(jdk_path) = vlie_binary_archives::detect_jdk().path() {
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
    let view = vlie_declaration_index::ClassViewKey::of_file(db, sf.file_id(db));
    let mut selected_param_names = Vec::new();
    for func in vlie_hir_queries::file_functions(db, sf) {
        let result = vlie_inference_bodies::inference(db, func);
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
            if let vlie_hir_queries::DefKind::Function(member) = def.kind {
                let decl = vlie_declaration_index::type_decl_in(db, view, member.owner);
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

    let amb_diags: Vec<_> = vlie_hir_queries::file_functions(amb_db.db(), amb_sf)
        .into_iter()
        .flat_map(|func| {
            vlie_inference_bodies::inference(amb_db.db(), func)
                .diagnostics
                .clone()
        })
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
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-binary-library-tests/tests/fixtures");
    let jar_path = fixtures.join("kotlin-multifile-overloads.jar");
    let content = std::fs::read(&jar_path).expect("kotlin-multifile-overloads.jar fixture");
    let hash = vlie_core::ContentHash::of_bytes(&content);
    let mut jars = vec![JarEntry::new(jar_path, *hash.as_bytes())];
    if let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() {
        let fp = vlie_binary_archives::archive_version_fingerprint(&stdlib);
        jars.push(JarEntry::new(stdlib, fp));
    }
    if let Some(jdk_path) = vlie_binary_archives::detect_jdk().path() {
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
    let view = vlie_declaration_index::ClassViewKey::of_file(db, sf.file_id(db));
    let mut selected_param_names = Vec::new();
    for func in vlie_hir_queries::file_functions(db, sf) {
        let result = vlie_inference_bodies::inference(db, func);
        assert!(
            result.diagnostics.is_empty(),
            "expected no diagnostics for star/package-qualified multifile flowOf calls, got {:?}",
            result.diagnostics
        );
        for (_, def) in result.call_resolutions.iter() {
            if let vlie_hir_queries::DefKind::Function(member) = def.kind {
                let decl = vlie_declaration_index::type_decl_in(db, view, member.owner);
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

    let amb_diags: Vec<_> = vlie_hir_queries::file_functions(amb_db.db(), amb_sf)
        .into_iter()
        .flat_map(|func| {
            vlie_inference_bodies::inference(amb_db.db(), func)
                .diagnostics
                .clone()
        })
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

fn resolved_call_param_and_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    result: &vlie_hir_queries::InferenceResult<'db>,
    expr: vlie_hir_queries::ExprId<'db>,
    def: &vlie_hir_queries::DefId<'db>,
    expected_name: &str,
) -> Option<(String, String)> {
    let vlie_hir_queries::DefKind::Function(member) = def.kind else {
        return None;
    };
    let decl = vlie_declaration_index::type_decl_in(db, view, member.owner);
    let m = decl.member(db, member.index)?;
    if m.name.as_str() != expected_name {
        return None;
    }
    let vlie_declaration_types::MemberDeclKind::Method { params, .. } = m.kind else {
        return None;
    };
    let param_name = params.first()?.name.to_string();
    let ty = result.expr_types.get(expr)?;
    let ret = vlie_inference_bodies::TypePrinter::new(db).display_type(ty);
    Some((param_name, ret))
}

/// Passing a concrete Java SAM object to overloaded Kotlin `transform` methods
/// selects `transform(Sam<P, R>)` over `transform((P) -> Any)` on both explicit
/// and implicit receivers without reporting `K06008`.
#[test]
fn kotlin_selects_concrete_java_sam_callback_overload() {
    let mut db = TestDb::new();
    db.add_java(
        r#"
public interface Sam<P, R> {
    R apply(P value);
}
"#,
    );
    db.add_kotlin(
        r#"
open class Root
class Payload : Root()
class Output : Root()
class SpecResult
class CallbackResult

class TransformerDsl {
    inline fun <reified P : Root> transform(crossinline callback: (P) -> Root): CallbackResult = CallbackResult()
    fun <P : Root, R : Root> transform(callback: Sam<P, R>): SpecResult = SpecResult()
}
"#,
    );
    let (sf, _) = db.add_kotlin(
        r#"
fun <T, R> runOn(target: T, block: T.() -> R): R = target.block()

fun probeExplicit(dsl: TransformerDsl, sam: Sam<Payload, Output>): SpecResult {
    return dsl.transform(sam)
}

fun probeImplicit(dsl: TransformerDsl, sam: Sam<Payload, Output>): SpecResult {
    return runOn(dsl) {
        transform(sam)
    }
}
"#,
    );
    if let Some(jdk_path) = vlie_binary_archives::detect_jdk().path() {
        let classpath = ClasspathInput::new(
            db.db(),
            Arc::from([JarEntry::new(jdk_path.to_path_buf(), [0u8; 16])]),
        );
        db.db_mut().set_classpath(classpath);
    }
    db.seal_workspace();

    let db = db.db();
    let view = vlie_declaration_index::ClassViewKey::of_file(db, sf.file_id(db));
    let mut diagnostics = Vec::new();
    let mut selected_param_types = Vec::new();
    for func in vlie_hir_queries::file_functions(db, sf) {
        let result = vlie_inference_bodies::inference(db, func);
        diagnostics.extend(result.diagnostics.clone());
        for (expr, def) in result.call_resolutions.iter() {
            if let Some(selected) =
                resolved_call_param_and_type(db, view, &result, expr, def, "transform")
            {
                selected_param_types.push(selected);
            }
        }
    }
    assert!(
        !diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::KOverloadResolutionAmbiguity),
        "concrete Java SAM argument must select Sam<P, R> overload without K06008, got {diagnostics:?}"
    );
    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics for concrete Java SAM overload selection, got {diagnostics:?}"
    );
    assert_eq!(
        selected_param_types,
        vec![
            ("callback".to_string(), "SpecResult".to_string()),
            ("callback".to_string(), "SpecResult".to_string()),
        ]
    );
}

/// Passing a concrete generic `MessageHandlerSpec<*, H>` to overloaded Kotlin
/// `handle` methods selects the spec overload over `Root`/service, `MessageHandler`,
/// and `crossinline` function-callback overloads on both explicit and implicit
/// receivers without reporting `K06008`.
#[test]
fn kotlin_selects_concrete_handler_spec_overload() {
    let mut db = TestDb::new();
    db.add_java(
        r#"
public interface MessageHandler {
    void handleMessage(Object message);
}
"#,
    );
    db.add_java(
        r#"
import java.util.function.Supplier;
public abstract class MessageHandlerSpec<S extends MessageHandlerSpec<S, H>, H extends MessageHandler> implements Supplier<H> {
    public abstract H get();
}
"#,
    );
    db.add_java(
        r#"
public class EndpointSpec<H extends MessageHandler> {
}
"#,
    );
    db.add_kotlin(
        r#"
open class Root
class Headers
class SpecResult
class ServiceResult
class HandlerResult
class CallbackResult

class FlowDsl {
    fun <H : MessageHandler> handle(
        messageHandlerSpec: MessageHandlerSpec<*, H>,
        endpointConfigurer: (EndpointSpec<H>.() -> Unit)? = null
    ): SpecResult = SpecResult()

    fun handle(
        service: Root,
        methodName: Headers? = null,
        endpointConfigurer: (EndpointSpec<MessageHandler>.() -> Unit)? = null
    ): ServiceResult = ServiceResult()

    fun handle(
        messageHandler: MessageHandler,
        endpointConfigurer: (EndpointSpec<MessageHandler>.() -> Unit)? = null
    ): HandlerResult = HandlerResult()

    inline fun <reified P : Root> handle(
        crossinline function: (P, Headers) -> Root?,
        noinline endpointConfigurer: (EndpointSpec<MessageHandler>.() -> Unit)? = null
    ): CallbackResult = CallbackResult()
}
"#,
    );
    let (sf, _) = db.add_kotlin(
        r#"
fun <T, R> runOn(target: T, block: T.() -> R): R = target.block()

fun <H : MessageHandler> probeExplicit(dsl: FlowDsl, spec: MessageHandlerSpec<*, H>): SpecResult {
    return dsl.handle(spec)
}

fun <H : MessageHandler> probeImplicit(dsl: FlowDsl, spec: MessageHandlerSpec<*, H>): SpecResult {
    return runOn(dsl) {
        handle(spec)
    }
}
"#,
    );
    if let Some(jdk_path) = vlie_binary_archives::detect_jdk().path() {
        let classpath = ClasspathInput::new(
            db.db(),
            Arc::from([JarEntry::new(jdk_path.to_path_buf(), [0u8; 16])]),
        );
        db.db_mut().set_classpath(classpath);
    }
    db.seal_workspace();

    let db = db.db();
    let view = vlie_declaration_index::ClassViewKey::of_file(db, sf.file_id(db));
    let mut diagnostics = Vec::new();
    let mut selected_param_types = Vec::new();
    for func in vlie_hir_queries::file_functions(db, sf) {
        let result = vlie_inference_bodies::inference(db, func);
        diagnostics.extend(result.diagnostics.clone());
        for (expr, def) in result.call_resolutions.iter() {
            if let Some(selected) =
                resolved_call_param_and_type(db, view, &result, expr, def, "handle")
            {
                selected_param_types.push(selected);
            }
        }
    }
    assert!(
        !diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::KOverloadResolutionAmbiguity),
        "concrete MessageHandlerSpec<*, H> argument must select spec overload without K06008, got {diagnostics:?}"
    );
    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics for concrete handler spec overload selection, got {diagnostics:?}"
    );
    assert_eq!(
        selected_param_types,
        vec![
            ("messageHandlerSpec".to_string(), "SpecResult".to_string()),
            ("messageHandlerSpec".to_string(), "SpecResult".to_string()),
        ]
    );
}

/// Sibling coverage: function types of different arities do not collide in
/// overload resolution, while a genuinely ambiguous dual spec implementing two
/// unrelated handler-spec interfaces still reports `K06008`.
#[test]
fn kotlin_function_arity_and_ambiguous_spec_overloads() {
    let mut db = TestDb::new();
    db.add_java(
        r#"
public interface MessageHandler {
    void handleMessage(Object message);
}
"#,
    );
    db.add_kotlin(
        r#"
open class Root
class Payload : Root()
class Output : Root()
class UnaryResult
class BinaryResult

interface SpecA<H : MessageHandler>
interface SpecB<H : MessageHandler>
interface DualSpec<H : MessageHandler> : SpecA<H>, SpecB<H>

class OverloadHost {
    fun <A : Root> dispatch(fn: (A) -> Root): UnaryResult = UnaryResult()
    fun <A : Root, B : Root> dispatch(fn: (A, B) -> Root): BinaryResult = BinaryResult()

    fun <H : MessageHandler> handle(spec: SpecA<H>): UnaryResult = UnaryResult()
    fun <H : MessageHandler> handle(spec: SpecB<H>): BinaryResult = BinaryResult()
}
"#,
    );
    let (clean_sf, _) = db.add_kotlin(
        r#"
fun selectArity(host: OverloadHost, fn: (Payload) -> Output): UnaryResult = host.dispatch(fn)
"#,
    );
    let (ambig_sf, _) = db.add_kotlin(
        r#"
fun <H : MessageHandler> ambiguousDual(host: OverloadHost, dual: DualSpec<H>) {
    host.handle(dual)
}
"#,
    );
    if let Some(jdk_path) = vlie_binary_archives::detect_jdk().path() {
        let classpath = ClasspathInput::new(
            db.db(),
            Arc::from([JarEntry::new(jdk_path.to_path_buf(), [0u8; 16])]),
        );
        db.db_mut().set_classpath(classpath);
    }
    db.seal_workspace();

    let clean_diags: Vec<_> = vlie_hir_queries::file_functions(db.db(), clean_sf)
        .into_iter()
        .flat_map(|func| {
            vlie_inference_bodies::inference(db.db(), func)
                .diagnostics
                .clone()
        })
        .collect();
    assert!(
        clean_diags.is_empty(),
        "expected no diagnostics for arity-distinct function overloads, got {clean_diags:?}"
    );

    let ambig_diags: Vec<_> = vlie_hir_queries::file_functions(db.db(), ambig_sf)
        .into_iter()
        .flat_map(|func| {
            vlie_inference_bodies::inference(db.db(), func)
                .diagnostics
                .clone()
        })
        .collect();
    assert!(
        ambig_diags
            .iter()
            .any(|d| d.kind == DiagnosticKind::KOverloadResolutionAmbiguity),
        "expected K06008 when argument implements both SpecA and SpecB, got {ambig_diags:?}"
    );
}

/// With the Kotlin standard library on the classpath, verifies:
/// 1. `MessageHandlerSpec<*, H>` selects the spec overload over an applicable
///    `service: Any` default-argument overload and an inapplicable function
///    callback overload, checking the selected declaration's first parameter.
/// 2. A declared type parameter bounded by a class implementing `(String) -> String`
///    reduces through its nominal bound against `(A) -> Any`, infers `A = String`,
///    and selects the function-type overload, while a type parameter bounded by
///    a Java SAM interface selects the SAM overload.
#[test]
fn kotlin_handler_spec_beats_applicable_any_service_and_bounded_function_param() {
    let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() else {
        vlie_test_support::lacks("the Kotlin standard library jar", false);
        return;
    };
    let mut db = TestDb::new();
    db.add_java(
        r#"
public interface Sam<P, R> {
    R apply(P value);
}
"#,
    );
    db.add_java(
        r#"
public interface MessageHandler {
    void handleMessage(Object message);
}
"#,
    );
    db.add_java(
        r#"
import java.util.function.Supplier;
public abstract class MessageHandlerSpec<S extends MessageHandlerSpec<S, H>, H extends MessageHandler> implements Supplier<H> {
    public abstract H get();
}
"#,
    );
    db.add_java(
        r#"
public class EndpointSpec<H extends MessageHandler> {
}
"#,
    );
    db.add_kotlin(
        r#"
open class FnImpl : (String) -> String {
    override fun invoke(value: String): String = value
}

class FlowDsl {
    fun <H : MessageHandler> handle(
        messageHandlerSpec: MessageHandlerSpec<*, H>,
        endpointConfigurer: (EndpointSpec<H>.() -> Unit)? = null
    ): Int = 0

    fun handle(
        service: Any,
        methodName: String? = null,
        endpointConfigurer: (EndpointSpec<MessageHandler>.() -> Unit)? = null
    ): String = ""

    inline fun <reified P : Any> handle(
        crossinline function: (P, Map<String, Any>) -> Any?,
        noinline endpointConfigurer: (EndpointSpec<MessageHandler>.() -> Unit)? = null
    ): Double = 0.0
}

class CallbackDsl {
    fun <A : Any> take(callback: (A) -> Any): A = throw UnsupportedOperationException()
    fun <P : Any, R : Any> take(callback: Sam<P, R>): Int = 0
}
"#,
    );
    let (sf, _) = db.add_kotlin(
        r#"
fun <H : MessageHandler> explicitSpec(dsl: FlowDsl, spec: MessageHandlerSpec<*, H>): Int =
    dsl.handle(spec)

fun <H : MessageHandler> implicitSpec(dsl: FlowDsl, spec: MessageHandlerSpec<*, H>): Int =
    with(dsl) { handle(spec) }

fun <F : FnImpl> boundedFunction(dsl: CallbackDsl, fn: F): String =
    dsl.take(fn)

fun <F : Sam<String, String>> boundedSam(dsl: CallbackDsl, sam: F): Int =
    dsl.take(sam)
"#,
    );
    let stdlib_bytes = std::fs::read(&stdlib).expect("read kotlin-stdlib jar");
    let stdlib_hash = vlie_core::ContentHash::of_bytes(&stdlib_bytes);
    let mut jars = vec![JarEntry::new(stdlib, *stdlib_hash.as_bytes())];
    if let Some(jdk_path) = vlie_binary_archives::detect_jdk().path() {
        jars.push(JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]));
    }
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();

    let db = db.db();
    let view = vlie_declaration_index::ClassViewKey::of_file(db, sf.file_id(db));
    let mut selected_handle_params = Vec::new();
    let mut selected_take_returns = Vec::new();
    for func in vlie_hir_queries::file_functions(db, sf) {
        let result = vlie_inference_bodies::inference(db, func);
        assert!(
            result.diagnostics.is_empty(),
            "expected no diagnostics for stdlib-backed overload selection, got {:?}",
            result.diagnostics
        );
        for (expr, def) in result.call_resolutions.iter() {
            if let Some(selected) =
                resolved_call_param_and_type(db, view, &result, expr, def, "handle")
            {
                selected_handle_params.push(selected);
            }
            if let Some(selected) =
                resolved_call_param_and_type(db, view, &result, expr, def, "take")
            {
                selected_take_returns.push(selected);
            }
        }
    }
    assert_eq!(
        selected_handle_params,
        vec![
            ("messageHandlerSpec".to_string(), "Int".to_string()),
            ("messageHandlerSpec".to_string(), "Int".to_string()),
        ]
    );
    assert_eq!(
        selected_take_returns,
        vec![
            ("callback".to_string(), "String".to_string()),
            ("callback".to_string(), "Int".to_string()),
        ]
    );
}

#[test]
fn kotlin_vararg_and_overloaded_function_providers_violating_declared_bound_report_k10005() {
    let (mut db, sf) = TestDb::single_kotlin(
        r#"
open class Base
class App : Base()
class Web : Base()
class Other
class Mode

fun <T : Base> boot(vararg provider: () -> T): T = provider[0]()
fun <T : Base> boot(mode: Mode, vararg provider: () -> T): T = provider[0]()

fun <T : Base> bootRev(mode: Mode, vararg provider: () -> T): T = provider[0]()
fun <T : Base> bootRev(vararg provider: () -> T): T = provider[0]()

fun <T : Base> pick(x: () -> T, y: () -> T): T = x()
fun <T : Base> pick(mode: Mode, y: () -> T): T = y()

fun need(app: App) {}

fun checkExact(mode: Mode) {
    val app = { App() }
    val web = { Web() }
    val other = { Other() }
    boot(app, other)
    boot(mode, other, other)
    boot({ App() }, { Other() })
    need(boot(app, web))
}

fun checkSiblings(mode: Mode) {
    val app = { App() }
    val other = { Other() }
    bootRev(app, other)
    bootRev(other, app)
    bootRev(mode, other, other)
    pick(mode, other)
    boot(mode, { App() }, { Other() })
}
"#,
    );
    db.seal_workspace();

    let db = db.db();
    let tree = vlie_item_tree::queries::item_tree(db, sf);
    let diags_for = |name: &str| -> Vec<DiagnosticKind> {
        let func = vlie_hir_queries::file_functions(db, sf)
            .into_iter()
            .find(|f| {
                f.function_item(db, tree)
                    .is_some_and(|item| item.name.as_str() == name)
            })
            .unwrap_or_else(|| panic!("function `{name}` not found"));
        vlie_inference_bodies::inference(db, func)
            .diagnostics
            .iter()
            .map(|d| d.kind)
            .collect()
    };

    assert_eq!(
        diags_for("checkExact"),
        vec![
            DiagnosticKind::KInferredTypeViolatesBounds,
            DiagnosticKind::KInferredTypeViolatesBounds,
            DiagnosticKind::KInferredTypeViolatesBounds,
            DiagnosticKind::KInapplicableCandidate,
        ]
    );
    assert_eq!(
        diags_for("checkSiblings"),
        vec![
            DiagnosticKind::KInferredTypeViolatesBounds,
            DiagnosticKind::KInferredTypeViolatesBounds,
            DiagnosticKind::KInferredTypeViolatesBounds,
            DiagnosticKind::KInferredTypeViolatesBounds,
            DiagnosticKind::KInferredTypeViolatesBounds,
        ]
    );
}

#[test]
fn kotlin_sam_constructor_functions_and_references_are_valid() {
    use vlie_hir_queries::Expr;
    use vlie_type_model::TypeKind;

    let mut db = TestDb::new();
    db.add_java("package api; public interface First<T> { T get(); }");
    db.add_java("package api; public interface Second<T> { T get(); }");
    db.add_java("package api; public interface Provider<T> extends First<T>, Second<T> {}");
    db.add_java("package api; public interface Plain { int get(); void reset(); }");
    db.add_kotlin("package aliases; typealias Maker<T> = api.Provider<T>");
    let (sf, _) = db.add_kotlin(
        r#"
import api.Provider
import api.Provider as ImportedProvider
import api.Provider as Inherited
import api.First as Direct
import api.Plain
import aliases.Maker
import java.util.function.Supplier

fun interface Factory<T> { fun create(): T }
typealias LocalFactory<T> = Factory<T>
fun number(): Int = 5
fun consume(vararg values: Any) {}
fun use() {
    consume(Provider { 5 }, Provider { listOf("Hello") })
    val source: Provider<Int> = Provider { 5 }
    val inherited: Inherited<Unit> = Inherited { number() }
    val direct: Direct<Unit> = Direct { number() }
    val explicit = Provider<Int> { 5 }
    val qualified = api.Provider { 5 }
    val imported = ImportedProvider { 5 }
    val alias = Maker { 5 }
    val binary: Supplier<Int> = Supplier { 5 }
    val ref = Provider(::number)
    val cref = Supplier(::number)
    val k = Factory { 5 }
    val ka = LocalFactory { 5 }
    Plain { 5 }
}
"#,
    );
    let mut jars = Vec::new();
    if let Some(jdk_path) = vlie_binary_archives::detect_jdk().path() {
        jars.push(JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]));
    }
    if let Some(stdlib_path) = vlie_binary_archives::detect_kotlin_stdlib() {
        let bytes = std::fs::read(&stdlib_path).expect("Kotlin standard library");
        let hash = vlie_core::ContentHash::of_bytes(&bytes);
        jars.push(JarEntry::new(stdlib_path, *hash.as_bytes()));
    }
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();

    let diagnostics = vlie_inference_bodies::type_diagnostics(db.db(), sf);
    let reported: Vec<_> = diagnostics
        .iter()
        .map(|d| (d.kind, d.args.first().map(|a| a.as_str())))
        .collect();
    assert_eq!(
        reported,
        [(
            DiagnosticKind::KObjectOrInterfaceInstantiated,
            Some("Plain")
        )]
    );
    let mut constructed = 0;
    let mut inherited_lambda = None;
    let mut direct_lambda = None;
    for func in vlie_hir_queries::file_functions(db.db(), sf) {
        let body = vlie_hir_queries::function_body(db.db(), func);
        let inferred = vlie_inference_bodies::inference(db.db(), func);
        for (expr, node) in body.body.exprs.iter() {
            if let Expr::Call {
                method_name, args, ..
            } = node
                && let [lambda] = args.as_ref()
            {
                match method_name.as_str() {
                    "Inherited" => inherited_lambda = inferred.expr_types.get(*lambda),
                    "Direct" => direct_lambda = inferred.expr_types.get(*lambda),
                    _ => {}
                }
            }
            if !matches!(node, Expr::Call { method_name, .. } if method_name == "Provider") {
                continue;
            }
            let ty = inferred.expr_types.get(expr).expect("SAM constructor type");
            assert!(
                matches!(ty.kind(db.db()), TypeKind::Applied { base, args, .. }
                    if base.fqn(db.db()).class_path.last().is_some_and(|name| name == "Provider")
                    && args.len() == 1)
                    && !ty.has_error(db.db()),
                "expected an instantiated Provider, got {ty:?}"
            );
            constructed += 1;
        }
    }
    assert_eq!(constructed, 6);
    let direct = direct_lambda.expect("direct SAM lambda must be typed");
    assert!(
        matches!(direct.kind(db.db()), TypeKind::Function { .. }) && !direct.has_error(db.db()),
        "direct SAM lambda must have a resolved function type"
    );
    assert_eq!(
        inherited_lambda.expect("inherited SAM lambda must be typed"),
        direct,
        "equivalent inherited methods must give the same contextual lambda type"
    );
}
