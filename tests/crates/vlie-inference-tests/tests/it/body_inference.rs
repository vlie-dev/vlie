// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Body inference through its public API, including Java and Kotlin sources,
//! classpath members, type inference, and diagnostics.

use std::sync::Arc;
use vlie_hir_queries::{DefKind, FunctionLoc, file_functions, function_body};
use vlie_inference_bodies::*;
use vlie_salsa::{Db, TestDb};
use vlie_type_model::TypeKind;

fn func_loc<'db>(db: &'db dyn Db, sf: vlie_salsa::SourceFile) -> FunctionLoc<'db> {
    FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    )
}

fn func_loc_at<'db>(
    db: &'db dyn Db,
    sf: vlie_salsa::SourceFile,
    top_level: u32,
    member_index: u32,
) -> FunctionLoc<'db> {
    FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(top_level),
        member_index,
    )
}

/// `java-fixtures.jar` as a classpath entry hashed by its content. The stub
/// disk cache keys on the hash, so a fixed one would serve the stubs of
/// the jar before `mise run fixtures-jar` last rebuilt it.
fn fixture_jar_entry() -> vlie_salsa::JarEntry {
    content_hashed_jar_entry(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
            "../../../tests/crates/vlie-binary-library-tests/tests/fixtures/java-fixtures.jar",
        ),
    )
}

fn content_hashed_jar_entry(jar: std::path::PathBuf) -> vlie_salsa::JarEntry {
    use std::hash::{Hash, Hasher};
    let bytes = std::fs::read(&jar).unwrap();
    let mut hash = [0u8; 16];
    for (seed, half) in hash.chunks_mut(8).enumerate() {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        seed.hash(&mut hasher);
        bytes.hash(&mut hasher);
        half.copy_from_slice(&hasher.finish().to_le_bytes());
    }
    vlie_salsa::JarEntry::new(jar, hash)
}

/// A call through a classpath (bytecode-origin) receiver type must resolve
/// against the real `DeclProvider`, not silently fall through to
/// `UnresolvedMethod` — the receiver's member lookup used to bail with
/// `None` for any non-`Source` `DeclOrigin`, meaning *every* call on a JDK
/// or dependency type (`list.add(x)`, `connection.createStatement()`, …)
/// misreported as an unresolved method regardless of how correctly the
/// classpath itself was wired up.
#[test]
fn call_on_bytecode_type_resolves_without_unresolved_method() {
    let (mut db, sf) = TestDb::single_java(
        r#"class Client {
                String m(com.example.Animal a) { return a.getName(); }
            }"#,
    );
    let entry = fixture_jar_entry();
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();

    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let result = inference(db.db(), func);
    let has_unresolved = result.diagnostics.iter().any(|d| {
        matches!(
            d,
            vlie_diagnostics::Diagnostic {
                kind: vlie_diagnostics::DiagnosticKind::UnresolvedMethod,
                ..
            }
        )
    });
    assert!(
        !has_unresolved,
        "a.getName() on a classpath type must resolve, got {:?}",
        result.diagnostics
    );
}

/// A method reference argument to a classpath interface's static call
/// matches neither the static `Meter.builder`, which `Gauge` doesn't
/// inherit, nor the zero-parameter SAM of `Iterable`, which a one-argument
/// unbound reference can't implement.
#[test]
fn method_ref_skips_uninherited_interface_static_and_empty_sam() {
    let (mut db, sf) = TestDb::single_java(
        r#"class Client {
                void m(Stats s) { com.example.Gauge.builder("t", s, Stats::total); }
            }
            class Stats {
                int total() { return 0; }
            }"#,
    );
    // `Iterable` and `ToDoubleFunction` have to resolve, or no SAM is
    // matched and the call passes for the wrong reason.
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        return;
    };
    let jars: Arc<[vlie_salsa::JarEntry]> =
        Arc::from(vec![jdk.clone(), fixture_jar_entry()].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();

    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let result = inference(db.db(), func);
    assert!(
        result.diagnostics.is_empty(),
        "Gauge.builder(\"t\", s, Stats::total) must type-check, got {:?}",
        result.diagnostics
    );
}

/// javac compiles a module's tests against its main output, searching the
/// platform first, so a test compilation reads the platform
/// `com.sun.nio.sctp` classes wherever main's stub sources name them: in
/// main's member signatures and supertypes as in its own sources, while
/// main itself compiles against its stubs.
#[test]
fn a_test_compilation_reads_main_signatures_through_its_platform() {
    use std::collections::BTreeMap;

    use vlie_salsa::{Compilation, CompilationId, FileCompilations};

    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let mut db = TestDb::new();
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), Arc::from([jdk.clone()]));
    db.db_mut().set_classpath(classpath);
    let (_, association) = db.add_java("package com.sun.nio.sctp; public class Association {}");
    let (_, message_info) = db.add_java("package com.sun.nio.sctp; public class MessageInfo {}");
    let (_, channel) = db.add_java(
        "package io.sctp;
            import com.sun.nio.sctp.Association;
            import com.sun.nio.sctp.MessageInfo;
            public abstract class Channel {
                public abstract Association association();
                public abstract void send(MessageInfo info);
            }",
    );
    let (_, info) = db.add_java(
        "package io.sctp; public abstract class Info extends com.sun.nio.sctp.MessageInfo {}",
    );
    let (main_use, main_file) = db.add_java(
        "package io.sctp;
            class MainUse {
                int streams(Channel ch) { return ch.association().maxOutboundStreams(); }
            }",
    );
    let (test_use, test_file) = db.add_java(
        "package io.sctp;
            class TestUse {
                int streams(Channel ch) { return ch.association().maxOutboundStreams(); }
                void send(Channel ch, com.sun.nio.sctp.MessageInfo info) { ch.send(info); }
                int stream(Info info) { return info.streamNumber(); }
            }
            abstract class TestInfo extends Info {
                public int streamNumber() { return 0; }
            }
            abstract class TestChannel extends Channel {
                public com.sun.nio.sctp.Association association() { return null; }
            }",
    );
    db.seal_workspace();
    let id = |name: &str| CompilationId {
        module: "transport".into(),
        name: name.into(),
    };
    let compilation = |depends_on| Compilation {
        archives: None,
        depends_on,
        platform: Some(vlie_salsa::PlatformArchive {
            path: jdk.path.clone(),
            release: None,
        }),
        patches: Arc::default(),
        ..Default::default()
    };
    let main_files = [association, message_info, channel, info, main_file];
    let by_file = main_files
        .into_iter()
        .map(|file| (file, id("main")))
        .chain([(test_file, id("test"))])
        .collect();
    let compilations = FileCompilations::new(
        db.db(),
        by_file,
        BTreeMap::from([
            (id("main"), compilation(Vec::new())),
            (id("test"), compilation(vec![id("main")])),
        ]),
    );
    db.db_mut().set_file_compilations(compilations);
    let db = db.db();
    let kinds = |sf, member| -> Vec<vlie_diagnostics::DiagnosticKind> {
        inference(db, func_loc_at(db, sf, 0, member))
            .diagnostics
            .iter()
            .map(|d| d.kind)
            .collect()
    };
    for member in 0..3 {
        assert_eq!(kinds(test_use, member), [], "test member {member}");
    }
    assert_eq!(
        kinds(main_use, 0),
        [vlie_diagnostics::DiagnosticKind::UnresolvedMethod],
        "main compiles against its own `Association` stub"
    );
    let test_info =
        vlie_declaration_index::resolve_type_id_from(db, test_file, "io.sctp", "TestInfo")
            .expect("TestInfo resolves");
    let overridden =
        overridden_methods(db, test_file, test_info).expect("TestInfo supertype closure reads");
    assert!(
        overridden.get(&0).is_some_and(|v| !v.is_empty()),
        "TestInfo.streamNumber must override platform MessageInfo.streamNumber through main's Info"
    );
    let test_channel =
        vlie_declaration_index::resolve_type_id_from(db, test_file, "io.sctp", "TestChannel")
            .expect("TestChannel resolves");
    let channel_tid =
        vlie_declaration_index::resolve_type_id_from(db, test_file, "io.sctp", "Channel")
            .expect("Channel resolves");
    let test_channel_fim = vlie_name_resolution::file_import_map(db, test_use);
    assert_eq!(
        vlie_type_relations::member_parameters::implementation_return_substitutable(
            db,
            &test_channel_fim,
            test_channel,
            (test_channel, 0),
            (channel_tid, 0),
        ),
        Some(ReturnSubstitution::Substitutable),
        "TestChannel.association return must match Channel.association read through platform"
    );
}

#[test]
fn inherited_methods_track_supertype_signatures() {
    let mut db = TestDb::new();
    let (parent, _) = db.add_java("class Parent { void run(int n) {} }");
    let (_, child) = db.add_java("class Child extends Parent {}");
    db.seal_workspace();
    let check = |db: &dyn Db, expected: &str| {
        let view = vlie_declaration_index::ClassViewKey::of_file(db, child);
        let class = vlie_declaration_index::resolve_type_id_from(db, child, "", "Child").unwrap();
        let set = inherited_method_closure(db, view, class);
        assert!(set.complete);
        assert!(std::sync::Arc::ptr_eq(
            &set,
            &inherited_method_closure(db, view, class)
        ));
        assert!(set.methods.iter().any(|m| m.name.as_str() == expected));
    };
    check(db.db(), "run");
    db.set_file_text(parent, "class Parent { void stop(int n) {} }");
    check(db.db(), "stop");
}

#[test]
fn inherited_methods_track_missing_supertype_edges() {
    let mut db = TestDb::new();
    let (file, child) = db.add_java("class Child extends com.example.Animal {}");
    let jars = Arc::from([fixture_jar_entry()]);
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();
    let complete = |db: &dyn Db, method: &str| {
        let view = vlie_declaration_index::ClassViewKey::of_file(db, child);
        let class = vlie_declaration_index::resolve_type_id_from(db, child, "", "Child").unwrap();
        let set = inherited_method_closure(db, view, class);
        assert!(set.methods.iter().any(|m| m.name.as_str() == method));
        set.complete
    };
    assert!(
        !complete(db.db(), "getName"),
        "Animal's superclass is missing"
    );
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        return;
    };
    let jars = Arc::from([fixture_jar_entry(), jdk.clone()]);
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    assert!(complete(db.db(), "getName"));
    db.set_file_text(file, "class Child implements Missing {}");
    assert!(
        !complete(db.db(), "toString"),
        "implicit Object cannot fill a missing interface"
    );
}

/// A classpath inner class keeps its enclosing class's type arguments:
/// on `Pair<String>.Node<Integer>`, `first()`, typed by `Pair`'s `T`, is
/// a `String` and `value()`, typed by `Node`'s `U`, an `Integer`, whether
/// the type is written in source or read from the jar field `node`.
#[test]
fn classpath_inner_class_keeps_enclosing_type_arguments() {
    let (mut db, sf) = TestDb::single_java(
        r#"class Client {
                void ok(com.example.Pair<String> p, com.example.Pair<String>.Node<Integer> n) {
                    String a = p.node.first();
                    Integer b = p.node.value();
                    String c = n.first();
                    Integer d = n.value();
                }
                void wrong(com.example.Pair<String> p) {
                    Integer a = p.node.first();
                }
            }"#,
    );
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        return;
    };
    let jars: Arc<[vlie_salsa::JarEntry]> =
        Arc::from(vec![jdk.clone(), fixture_jar_entry()].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();

    let at = |member| {
        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            member,
        );
        inference(db.db(), func).diagnostics.clone()
    };
    let ok = at(0);
    assert!(ok.is_empty(), "javac accepts `ok`, got {ok:?}");
    let wrong = at(1);
    assert!(
        matches!(
            &*wrong,
            [vlie_diagnostics::Diagnostic {
                kind: vlie_diagnostics::DiagnosticKind::TypeMismatch,
                ..
            }]
        ),
        "javac rejects `Integer a = p.node.first()` once, got {wrong:?}"
    );
}

/// An explicitly typed lambda's parameter fixes the call's variable
/// whatever its body returns (JLS 18.2.1), so a boolean-valued body boxes
/// to `Boolean` for `B extends Comparable<? super B>` as an `int` one
/// boxes to `Integer`: jenkins' `Comparator.comparing((SearchResult r) ->
/// !r.exactMatch())` is a `Comparator<SearchResult>`.
#[test]
fn a_boolean_lambda_result_meets_a_comparable_bound() {
    let (mut db, sf) = TestDb::single_java(
        r#"import java.util.Comparator;
            import java.util.function.Function;
            class T {
                record Result(boolean exactMatch, int matchedTokens) {}
                static <A, B extends Comparable<? super B>> Comparator<A> mine(Function<? super A, ? extends B> f) { return null; }
                Comparator<Result> negated() {
                    var c = mine((Result r) -> !r.exactMatch());
                    return c;
                }
                Comparator<Result> literal() {
                    var c = mine((Result r) -> true);
                    return c;
                }
                Comparator<Result> number() {
                    var c = mine((Result r) -> 1);
                    return c;
                }
            }"#,
    );
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        return;
    };
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![jdk.clone()].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();
    for member in [2, 3, 4] {
        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            member,
        );
        let diags = inference(db.db(), func).diagnostics.clone();
        assert!(
            diags.is_empty(),
            "member {member}: javac accepts it, got {diags:?}"
        );
    }
}

/// A method's signature names the member types of its declaring class
/// before the file's own types (JLS 6.4.1), whether or not a call knows
/// the class's type arguments: jetty's `Blocker.blockWithPromise(
/// Consumer<Promise<R>>)` means `Blocker.Promise`, an `Invocable`, so a
/// static call's lambda may pass it where an `Invocable` is required.
#[test]
fn a_static_calls_signature_sees_its_classs_member_types() {
    let (mut db, sf) = TestDb::single_java(
        r#"package u;
            import java.util.function.Consumer;
            class Use {
                static void connect(Promise.Invocable<String> promise) {}
                String run() {
                    return Blocker.blockWithPromise(p -> connect(p));
                }
            }
            interface Promise<C> {
                interface Invocable<C> extends Promise<C> {}
            }
            class Blocker {
                interface Promise<C> extends u.Promise.Invocable<C> {}
                static <R> R blockWithPromise(Consumer<Promise<R>> consumer) { return null; }
            }"#,
    );
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        return;
    };
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![jdk.clone()].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0),
        1,
    );
    let diags = inference(db.db(), func).diagnostics.clone();
    assert!(diags.is_empty(), "javac accepts it, got {diags:?}");
}

/// An exact method reference fixes the call's variable through its
/// receiver type (JLS 18.2.1), so a standalone `Comparator.comparing(
/// Stats::getLastUseDate, ..)` is a `Comparator<Stats>`: jenkins'
/// `ApiTokenStats.SingleTokenStats` comparator.
#[test]
fn an_exact_method_reference_fixes_a_standalone_calls_variable() {
    let (mut db, sf) = TestDb::single_java(
        r#"import java.util.Comparator;
            import java.util.Date;
            class T {
                static class Stats {
                    Date getLastUseDate() { return null; }
                    int getUseCounter() { return 0; }
                }
                Comparator<Stats> order() {
                    var c = Comparator.comparing(Stats::getLastUseDate, Comparator.nullsFirst(Comparator.naturalOrder()));
                    return c.thenComparing(Stats::getUseCounter);
                }
            }"#,
    );
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        return;
    };
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![jdk.clone()].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0),
        1,
    );
    let diags = inference(db.db(), func).diagnostics.clone();
    assert!(diags.is_empty(), "javac accepts it, got {diags:?}");
}

/// A class file whose superclass `Signature` names an inner class through
/// its enclosing type, `Pair<Animal>.Node<Dog>`, gives the inherited
/// `first()` the enclosing class's argument: `NodeOfDogs` reads it as an
/// `Animal`, which no `Dog` variable takes without a cast.
#[test]
fn classpath_qualified_inner_superclass_keeps_enclosing_type_arguments() {
    let (mut db, sf) = TestDb::single_java(
        r#"class Client {
                void ok(com.example.NodeOfDogs n) {
                    com.example.Animal a = n.first();
                    com.example.Dog d = n.value();
                }
                void wrong(com.example.NodeOfDogs n) {
                    com.example.Dog d = n.first();
                }
            }"#,
    );
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        return;
    };
    let jars: Arc<[vlie_salsa::JarEntry]> =
        Arc::from(vec![jdk.clone(), fixture_jar_entry()].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();

    let at = |member| {
        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            member,
        );
        inference(db.db(), func).diagnostics.clone()
    };
    let ok = at(0);
    assert!(ok.is_empty(), "javac accepts `ok`, got {ok:?}");
    let wrong = at(1);
    assert!(
        matches!(
            &*wrong,
            [vlie_diagnostics::Diagnostic {
                kind: vlie_diagnostics::DiagnosticKind::TypeMismatch,
                ..
            }]
        ),
        "javac rejects `Dog d = n.first()` once, got {wrong:?}"
    );
}

/// A classpath field is reachable from another package only as javac
/// allows: `Box.secret` is private and `Box.shared` package-private, so
/// both are refused, as is a member reached through the private member
/// type `Box.Seal`, while the public `Box.items` is reached (REQ-9771).
#[test]
fn classpath_members_are_reached_only_as_javac_allows() {
    let (mut db, sf) = TestDb::single_java(
        r#"class Client {
                Object m(com.example.Box<String> b) {
                    int x = b.secret;
                    int y = b.shared;
                    int z = com.example.Box.Seal.count;
                    return b.items;
                }
            }"#,
    );
    let entry = fixture_jar_entry();
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();

    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let result = inference(db.db(), func);
    let refused: Vec<&str> = result
        .diagnostics
        .iter()
        .filter(|d| {
            matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::InaccessibleMember
                    | vlie_diagnostics::DiagnosticKind::InaccessibleEnclosingType
            )
        })
        .map(|d| d.args.first().map_or("<enclosing>", |a| a.as_str()))
        .collect();
    assert_eq!(
        refused,
        ["secret", "shared", "<enclosing>"],
        "got {:?}",
        result.diagnostics
    );
}

/// A classpath field typed by an inner class of a generic class,
/// `Pair<String>.Node<Integer>`, has the inner class's type, so the inner
/// class's own method resolves on it with its own argument (ADR-0405
/// step 1). The outer class's argument is lost, so `first()`, typed by
/// the outer `T`, must stay accepted rather than reported.
#[test]
fn classpath_field_of_an_inner_class_type_has_that_type() {
    let (mut db, sf) = TestDb::single_java(
        r#"class Client {
                Integer m(com.example.Pair<String> p) {
                    String s = p.node.first();
                    return p.node.value();
                }
            }"#,
    );
    let entry = fixture_jar_entry();
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();

    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let result = inference(db.db(), func);
    assert!(
        result.diagnostics.is_empty(),
        "got {:?}",
        result.diagnostics
    );
}

/// A classpath constructor's thrown types come from its class file: the
/// only constructor of `Gate` throws `IOException`, so a try block
/// creating one can't throw `TimeoutException` (J23003) but can throw
/// `IOException`, and of `Box`'s constructors overload selection picks
/// `Box(T)`, which throws `IOException` too (REQ-9772, REQ-5100).
#[test]
fn classpath_constructor_throws_come_from_the_class_file() {
    // The analysis classifies exceptions against `java.lang.Throwable`, so
    // it needs the JDK beside the fixture jar.
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        return;
    };
    let (mut db, sf) = TestDb::single_java(
        r#"class Client {
                void m() {
                    try { new com.example.Gate(); }
                    catch (java.util.concurrent.TimeoutException e) {}
                    catch (java.io.IOException e) {}
                    try { new com.example.Box<String>("x"); }
                    catch (java.util.concurrent.TimeoutException e) {}
                    catch (java.io.IOException e) {}
                }
            }"#,
    );
    let entries = [
        vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]),
        fixture_jar_entry(),
    ];
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(entries.as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();

    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let result = inference(db.db(), func);
    let never_thrown: Vec<&str> = result
        .diagnostics
        .iter()
        .filter(|d| d.kind == vlie_diagnostics::DiagnosticKind::ExceptionNeverThrownInTry)
        .map(|d| d.args[0].as_str())
        .collect();
    assert_eq!(
        never_thrown,
        ["TimeoutException", "TimeoutException"],
        "got {:?}",
        result.diagnostics
    );
}

/// Regression test: `SourceTypeDecl::superclass()` giving every
/// extends-clause-less Java class an implicit `java.lang.Object`
/// ancestor (JLS 8.1.4) meant `supertypes_fully_resolved` — which used
/// to treat *any* bytecode ancestor as an unconditional "unknown gap" —
/// returned `false` for nearly every class once a real JDK classpath
/// made `Object` resolve to an actual bytecode `TypeId`. That silently
/// suppressed `UnresolvedName` (J06004) almost everywhere, since the
/// guard on its emission requires the enclosing type's supertype chain
/// to be fully resolved. A genuinely undeclared bare name must still be
/// reported even though the enclosing class implicitly extends the
/// (bytecode) `Object`.
#[test]
fn unresolved_name_still_reported_with_implicit_bytecode_object_superclass() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        // No JDK on this machine (CI or dev box without one) — nothing to
        // verify against; skip rather than fail.
        return;
    };

    let (mut db, sf) = TestDb::single_java("class F { void f() { x++; } }");
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();

    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let result = inference(db.db(), func);
    let unresolved: Vec<_> = result
        .diagnostics
        .iter()
        .filter(|d| {
            matches!(
                d,
                vlie_diagnostics::Diagnostic {
                    kind: vlie_diagnostics::DiagnosticKind::UnresolvedName,
                    ..
                }
            )
        })
        .collect();
    assert!(
        !unresolved.is_empty(),
        "undeclared name 'x' must still be reported as unresolved"
    );
}

/// Regression test: an F-bounded generic builder ancestor
/// (`Summary$Builder extends SimpleCollector$Builder<Summary$Builder,
/// Summary>` — Prometheus's fluent builder pattern, where the subclass
/// has *no* type parameters of its own and instead supplies concrete/
/// self-referencing type arguments to its generic superclass) used to
/// have those type arguments discarded entirely by both the bytecode
/// parser (kept only the erased superclass name) and
/// `parameterized_supertypes`'s positional-substitution fallback
/// (assumed the subclass's own — here nonexistent — type parameters map
/// 1:1 to the superclass's), poisoning every inherited fluent method's
/// return type and cascading an unresolved-method false positive down
/// the whole call chain.
#[test]
fn f_bounded_builder_superclass_type_args_thread_through_fluent_chain() {
    let m2 = std::env::var("HOME").map(|h| format!("{h}/.m2")).ok();
    let Some(jar_path) = m2
        .map(|m2| {
            format!("{m2}/repository/io/prometheus/simpleclient/0.16.0/simpleclient-0.16.0.jar")
        })
        .map(std::path::PathBuf::from)
        .filter(|p| p.exists())
    else {
        // No local Maven repo with this dependency cached — nothing to
        // verify against; skip rather than fail.
        return;
    };

    let (mut db, sf) = TestDb::single_java(
        r#"import io.prometheus.client.Summary;
            class Client {
                void m() {
                    Summary.build()
                        .name("pool")
                        .labelNames("pool")
                        .help("h")
                        .quantile(0.5, 0.05)
                        .register();
                }
            }"#,
    );
    let entry = vlie_salsa::JarEntry::new(jar_path, [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();

    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let result = inference(db.db(), func);
    let unresolved: Vec<_> = result
        .diagnostics
        .iter()
        .filter(|d| {
            matches!(
                d,
                vlie_diagnostics::Diagnostic {
                    kind: vlie_diagnostics::DiagnosticKind::UnresolvedMethod,
                    ..
                }
            )
        })
        .collect();
    assert!(
        unresolved.is_empty(),
        "the whole Summary.build()...register() fluent chain must resolve, got {unresolved:?}"
    );
}

/// A lambda passed to a class-file functional-interface parameter
/// (`Stream<T>.filter(Predicate<? super T>)`) takes its implicit
/// parameter's type from the parameter's function type once the
/// invocation is selected (JLS 15.27.3, 18.5.2.2): `c` is a
/// `Constructor<?>`, so member accesses on it inside the body resolve.
/// A Java lambda's `param_types` has one entry per parameter (see
/// `vlie_hir_queries`'s `java_lambda_param_types_has_one_entry_per_parameter`),
/// so the lambda is implicitly typed.
#[test]
fn lambda_param_type_infers_from_bytecode_stream_filter_sam_signature() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        // No JDK on this machine (CI or dev box without one) — nothing to
        // verify against; skip rather than fail.
        return;
    };

    let (mut db, sf) = TestDb::single_java(
        r#"import java.lang.reflect.Constructor;
            import java.util.Arrays;

            class Client {
                static void m(Class<?> loaded) {
                    Constructor<?>[] ctors = loaded.getConstructors();
                    Arrays.stream(ctors)
                        .filter(c -> c.getParameterCount() == 0)
                        .findFirst();
                }
            }"#,
    );
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();

    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let result = inference(db.db(), func);
    let unresolved: Vec<_> = result
        .diagnostics
        .iter()
        .filter(|d| {
            matches!(
                d,
                vlie_diagnostics::Diagnostic {
                    kind: vlie_diagnostics::DiagnosticKind::UnresolvedMethod,
                    ..
                }
            )
        })
        .collect();
    assert!(
        unresolved.is_empty(),
        "c.getParameterCount() inside the filter lambda must resolve, got {unresolved:?}"
    );
}

/// `Stream<T>.map`'s own method type parameter `R` (`<R> Stream<R>
/// map(Function<? super T,? extends R> mapper)`) takes the lambda's
/// result as a lower bound (JLS 18.2.1), so the body's explicit cast
/// makes `.map(...)` a `Stream<String>`, and `.forEach(s -> s.length())`
/// on it resolves `s.length()`: the shape of javaparser's fluent
/// `.stream().filter(...).map(m -> (Cast) m).<next-call>` chains.
#[test]
fn stream_map_lambda_return_type_infers_through_bytecode_generic_method_type_param() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        // No JDK on this machine (CI or dev box without one) — nothing to
        // verify against; skip rather than fail.
        return;
    };

    let (mut db, sf) = TestDb::single_java(
        r#"import java.util.List;

            class Client {
                static void m(List<Object> objs) {
                    objs.stream()
                        .map(x -> (String) x)
                        .forEach(s -> s.length());
                }
            }"#,
    );
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();

    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let result = inference(db.db(), func);
    let unresolved: Vec<_> = result
        .diagnostics
        .iter()
        .filter(|d| {
            matches!(
                d,
                vlie_diagnostics::Diagnostic {
                    kind: vlie_diagnostics::DiagnosticKind::UnresolvedMethod,
                    ..
                }
            )
        })
        .collect();
    assert!(
        unresolved.is_empty(),
        "s.length() after .map(x -> (String) x) must resolve via R = String, got {unresolved:?}"
    );
}

#[test]
fn java_lambda_argument_selects_bytecode_functional_interface_overload_over_bare_type_param_sibling()
 {
    // vavr's `Value.toLeft(R right)` / `toLeft(Supplier<? extends R>
    // right)` pair: a lambda argument must select the functional-
    // interface overload (JLS: a lambda is only compatible with a
    // functional-interface target type, never a plain type variable).
    // A source-declared functional-interface sibling already resolves
    // this correctly (see `java_lambda_argument_prefers_functional_
    // interface_overload_over_bare_type_param_sibling` in walk::tests) —
    // this is the same shape against a *bytecode* one
    // (`java.util.function.Supplier`), which needs a real JDK classpath.
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        return;
    };

    let (mut db, sf) = TestDb::single_java(
        r#"import java.util.function.Supplier;

            class Box<T> {}
            class Client {
                static <R> Box<R> f(R r) { return null; }
                static <R> Box<R> f(Supplier<? extends R> s) { return null; }
                static void g() {
                    Box<String> b = f(() -> "x");
                }
            }"#,
    );
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();

    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(1),
        2,
    );
    let result = inference(db.db(), func);
    assert!(
        !result
            .diagnostics
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::TypeMismatch)),
        "f(() -> \"x\") must resolve to the Supplier<? extends R> overload with R = String, got {:?}",
        result.diagnostics
    );
}

/// A candidate method's own declared parameter types resolve against
/// the imports of the file that declares it, not the calling file's: a
/// parameter type imported only in the declaring file (here,
/// `BlockingQueue`, visible in `Util.java` but not in `C.java`, which
/// calls `createThreadPoolExecutor` through a `import static
/// util.Util.*;` wildcard) is a `BlockingQueue`, so that overload takes
/// no `int` argument and the call isn't J11006
/// `AmbiguousMethodInvocation`.
#[test]
fn overload_param_types_resolve_against_the_declaring_files_imports() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        // No JDK on this machine (CI or dev box without one) — nothing to
        // verify against; skip rather than fail.
        return;
    };

    let mut db = TestDb::new();
    db.add_java(
            r#"package util;
            import java.util.concurrent.BlockingQueue;
            import java.util.concurrent.RejectedExecutionHandler;
            import java.util.concurrent.ThreadFactory;
            import java.util.concurrent.ThreadPoolExecutor;
            import java.util.concurrent.LinkedBlockingQueue;

            public final class Util {
                public static class CustomDiscardPolicy implements RejectedExecutionHandler {
                    public void rejectedExecution(Runnable r, ThreadPoolExecutor executor) {}
                }
                public static ThreadPoolExecutor createThreadPoolExecutor(final int queueSize, final String threadName, ThreadFactory threadFactory, final RejectedExecutionHandler policy) {
                    return createThreadPoolExecutor(new LinkedBlockingQueue<Runnable>(queueSize), threadName, threadFactory, policy);
                }
                public static ThreadPoolExecutor createThreadPoolExecutor(final BlockingQueue<Runnable> queue, final String threadName, ThreadFactory threadFactory, final RejectedExecutionHandler policy) {
                    return null;
                }
            }"#,
        );
    let (sf, _) = db.add_java(
            r#"package c;
            import static util.Util.*;
            import java.util.concurrent.ThreadFactory;

            class C {
                static void g(int maxPoolSize, ThreadFactory threadFactory) {
                    createThreadPoolExecutor(maxPoolSize, "x", threadFactory, new CustomDiscardPolicy());
                }
            }"#,
        );
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();

    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let result = inference(db.db(), func);
    assert!(
        !result.diagnostics.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation
                | vlie_diagnostics::DiagnosticKind::NoApplicableOverload
        )),
        "an int argument must not resolve against a BlockingQueue overload just because the caller doesn't import BlockingQueue, got {:?}",
        result.diagnostics
    );
}

/// Regression test: JLS §15.12.2's phase 1 (strict, no boxing) is tried
/// first — if any candidate is strict-applicable, phase 2 (loose,
/// boxing-allowed) candidates are never even considered for
/// most-specific selection. `diagnose_call_application`'s own ambiguity
/// check used `is_applicable_loose` unconditionally for every
/// candidate, without the phase separation `select_best_candidate`'s
/// actual resolution already applies — so a primitive-exact overload
/// (`f(int)`) next to boxed/widened siblings that only apply via
/// boxing (`f(Integer)`, `f(Object)`) read as tied instead of `f(int)`
/// uniquely winning, reporting a real, unambiguous call as J11006.
/// Needs a real JDK classpath: a locally-declared `Integer`/`Object`
/// wouldn't be recognized as a boxing target at all, so neither sibling
/// would even be loose-applicable and the ambiguity could never arise
/// in the first place, regardless of this fix.
#[test]
fn overload_ambiguity_check_respects_strict_phase_before_loose_siblings() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        return;
    };

    let mut db = TestDb::new();
    let (sf, _) = db.add_java(
        r#"class T {
                static void f(int x) {}
                static void f(Integer x) {}
                static void f(Object x) {}
                void g() { f(1); }
            }"#,
    );
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();

    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0),
        3,
    );
    let result = inference(db.db(), func);
    assert!(
        !result.diagnostics.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation
        )),
        "f(1) must resolve to the strict-applicable f(int), not tie with the boxing-only siblings, got {:?}",
        result.diagnostics
    );
}

/// A class-file overload set, such as `Math.max`'s primitive overloads,
/// is diagnosed as a source one is: every candidate is read whatever
/// declares it, so a call with the wrong number of arguments reports
/// J11001 `InvalidArgumentCount`.
#[test]
fn bytecode_overload_set_reports_wrong_argument_count() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        return;
    };

    let mut db = TestDb::new();
    // A static-imported, receiver-less call resolves through the scope
    // and `diagnose_call_application`, the path this test exercises.
    // `max` has only 2-arg overloads (int/long/float/double); no 3-arg
    // overload and no vararg sibling exists to absorb the extra
    // argument.
    let (sf, _) = db.add_java(
        r#"import static java.lang.Math.max;
            class C {
                static void g() {
                    max(1, 2, 3);
                }
            }"#,
    );
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();

    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let result = inference(db.db(), func);
    // javac 25 reports `cant.apply.symbols` for a failure among several
    // candidates, whatever each one's reason, which is J11002.
    assert!(
        result.diagnostics.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::NoApplicableOverload
        )),
        "Math.max(1, 2, 3) — no 2-arg overload accepts 3 args — must emit J11002, got {:?}",
        result.diagnostics
    );
}

/// Regression test: a Java type-parameter binding must always be a
/// reference type — `mapOf(1, 2)` against `<K extends Comparable<K>, V>
/// mapOf(K key, V value)` (vavr's `AbstractMultimapTest` shape) must
/// bind `K` to `Integer`, never the bare primitive `int`. Before the
/// fix, `extract_type_param_bindings` pushed the argument's own
/// (unboxed) type straight through: `int` doesn't satisfy `K`'s bound
/// `Comparable<K>` at all (only its boxed form `Integer` does,
/// `Comparable<Integer>`), so a genuinely well-typed call's own bound
/// check spuriously failed and the solved type fell back to `Object`,
/// reporting the assignment to the correctly-typed local as a real
/// J08001 `TypeMismatch`.
#[test]
fn generic_method_binds_type_param_from_primitive_argument_boxed() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        return;
    };

    let mut db = TestDb::new();
    let (sf, _) = db.add_java(
        r#"class Multimap<K, V> {}
            class C {
                static <K extends Comparable<K>, V> Multimap<K, V> mapOf(K key, V value) {
                    return null;
                }
                void f() {
                    Multimap<Integer, Integer> m = mapOf(1, 2);
                }
            }"#,
    );
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();

    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(1),
        1,
    );
    let result = inference(db.db(), func);
    assert!(
        !result
            .diagnostics
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::TypeMismatch)),
        "mapOf(1, 2) must bind K = Integer (boxed), not fall back to Object, got {:?}",
        result.diagnostics
    );
}

/// A bytecode generic method's return type used to carry an unrefined
/// (and often flatly wrong) type: `member_type_ref` converts a bytecode
/// signature's type-variable reference (`List<E>.get(int)`'s `E`) into a
/// plain named type indistinguishable from a real class called `E`,
/// which never resolves — poisoning the receiver's element type and
/// every subsequent call on it (`list.get(0).toUpperCase()` reporting
/// `toUpperCase` itself as unresolved, not just a missing `E`).
#[test]
fn generic_bytecode_method_return_type_is_substituted_from_receiver_args() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        // No JDK on this machine (CI or dev box without one) — nothing to
        // verify against; skip rather than fail.
        return;
    };
    let (mut db, sf) = TestDb::single_java(
        r#"class Client {
                String m(java.util.List<String> xs) {
                    return xs.get(0).toUpperCase();
                }
            }"#,
    );
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();

    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let result = inference(db.db(), func);
    let unresolved: Vec<_> = result
        .diagnostics
        .iter()
        .filter(|d| {
            matches!(
                d,
                vlie_diagnostics::Diagnostic {
                    kind: vlie_diagnostics::DiagnosticKind::UnresolvedMethod,
                    ..
                }
            )
        })
        .collect();
    assert!(
        unresolved.is_empty(),
        "xs.get(0).toUpperCase() on a List<String> must resolve, got {unresolved:?}"
    );
}

/// A bytecode generic *method's own* type parameter (`java.sql.Wrapper`'s
/// `<T> T unwrap(Class<T> iface)` — the same shape as Mockito's `<T> T
/// mock(Class<T> classToMock)`/`verify(T mock)`) used to resolve
/// unsubstituted, because a class-type signature's own `<...>` type
/// argument list (`Ljava/lang/Class<TT;>;`) was discarded entirely during
/// bytecode signature parsing — there was nothing left to bind the
/// call's actual `Class<Connection>` argument against, so the solved
/// return type fell back to `Object` and every subsequent use of the
/// (wrongly widened) result misreported as `J08001 IncompatibleTypes`.
#[test]
fn generic_bytecode_method_own_type_param_is_solved_from_class_literal_argument() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        return;
    };
    let (mut db, sf) = TestDb::single_java(
        r#"class Client {
                java.sql.Wrapper m(java.sql.Wrapper w) throws Exception {
                    return w.unwrap(java.sql.Wrapper.class);
                }
            }"#,
    );
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();

    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let result = inference(db.db(), func);
    let bad: Vec<_> = result
        .diagnostics
        .iter()
        .filter(|d| {
            matches!(
                d,
                vlie_diagnostics::Diagnostic {
                    kind: vlie_diagnostics::DiagnosticKind::UnresolvedMethod
                        | vlie_diagnostics::DiagnosticKind::TypeMismatch,
                    ..
                }
            )
        })
        .collect();
    assert!(
        bad.is_empty(),
        "w.unwrap(Wrapper.class) must resolve to Wrapper, got {bad:?}"
    );
}

/// JLS §15.12.2.1: explicit type arguments are not inferred — they *are*
/// the method's type arguments, whatever declares the method, so
/// `Collections.<Marker>emptyList()` from a class file is a
/// `List<Marker>` and the members reached through its elements resolve.
/// byte-buddy writes this shape throughout
/// (`ElementMatchers.<FieldDescription>none()`).
#[test]
fn explicit_type_argument_on_a_bytecode_generic_call_is_honoured() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        return;
    };
    let (mut db, sf) = TestDb::single_java(
        r#"interface Marker { String marker(); }
            class Client {
                String m() {
                    return java.util.Collections.<Marker>emptyList().get(0).marker();
                }
            }"#,
    );
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();

    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(1),
        0,
    );
    let result = inference(db.db(), func);
    let bad: Vec<_> = result
        .diagnostics
        .iter()
        .filter(|d| {
            matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::UnresolvedMethod
                    | vlie_diagnostics::DiagnosticKind::TypeMismatch
            )
        })
        .collect();
    assert!(
        bad.is_empty(),
        "Collections.<Marker>emptyList() must type as List<Marker>, got {bad:?}"
    );
}

#[test]
fn unify_rejects_distinct_resolved_types() {
    // G8 unit: unify(Resolved(Int), Resolved(Boolean)) returns false so the
    // caller can emit a TypeMismatch diagnostic.  The table-level contract
    // is tested here rather than through the full HIR pipeline (which
    // requires LocalRef resolution that Java HIR lowering defers to the
    // semantic layer).
    use vlie_type_model::PrimitiveType;
    let db = vlie_salsa::TestDb::default();
    let mut table = vlie_inference_context::table::InferenceTable::new(
        vlie_declaration_index::ClassViewKey::POOL,
    );
    let int_ty = vlie_type_model::InferTy::Resolved(vlie_type_model::Type::new_primitive(
        db.db(),
        PrimitiveType::Int,
    ));
    let bool_ty = vlie_type_model::InferTy::Resolved(vlie_type_model::Type::new_primitive(
        db.db(),
        PrimitiveType::Boolean,
    ));
    assert!(
        !table.unify(db.db(), int_ty, bool_ty),
        "Int and Boolean must not unify — drives TypeMismatch diagnostic"
    );
}

/// Regression test: a primitive class literal (`boolean.class`) has
/// type `Class<Boolean>` (JLS §15.8.2) — a primitive can never itself
/// be a generic type argument, so `Class`'s own invariant type
/// parameter is always the *boxed* wrapper. Before this fix,
/// `boolean.class` typed as `Class<boolean>` (the bare primitive used
/// directly as the type argument), structurally distinct from the
/// `Class<Boolean>` any other expression producing a boxed `Boolean`'s
/// class token has — so comparing the two with `==` (an ordinary,
/// always-legal reference comparison — `Class`'s invariance makes both
/// sides the exact same real class at runtime) spuriously reported
/// `J08005 IncomparableTypes` (vavr's `VectorPropertyTest` comparing
/// `actualBoolean.trie.type.type() == boolean.class`, `.type()` itself
/// declared to return `Class<Boolean>`, boxed).
#[test]
fn primitive_class_literal_types_as_the_boxed_wrapper() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        return;
    };
    let (mut db, sf) = TestDb::single_java(
        r#"class C {
                Class<Boolean> f() { return null; }
                boolean m() {
                    return f() == boolean.class;
                }
            }"#,
    );
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::IncomparableTypes)),
        "Class<Boolean> == boolean.class must not be flagged incomparable — \
             boolean.class is itself Class<Boolean>, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: `new TreeSet<>(aSetOfString)`'s diamond left `E`
/// unresolved (the class-level type argument list stayed empty, since a
/// diamond has nothing written to resolve), so iterating the result
/// bound the loop variable to `Error` and every member call on it read as
/// unresolved — even though the constructor argument's own element type
/// (`String`) fully determines `E` per JLS §15.9.3's diamond inference.
#[test]
fn diamond_constructor_infers_type_argument_from_bytecode_constructor_param() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        return;
    };
    let (mut db, sf) = TestDb::single_java(
        r#"class Client {
                void m(java.util.Set<String> names) {
                    var sorted = new java.util.TreeSet<>(names);
                    for (var name : sorted) {
                        name.trim();
                    }
                }
            }"#,
    );
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
        "a diamond TreeSet<>(Set<String>)'s element type must resolve to String, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: `resolve_new_expr_type`'s enclosing-nested-type
/// fallback (`local_class_type_id`/`resolve_name_as_type_id`) fires for
/// *any* bare simple name, including an ordinary import-resolved
/// top-level class — `resolve_name_as_type_id` tries plain import
/// resolution before its enclosing-nested-type special case, so it
/// already succeeds for `TreeSet` reached via `import java.util.TreeSet`.
/// An earlier version of the diamond-constructor solving above only ran
/// on the *other* (`resolve_type_ref_impl`) branch, so this exact
/// import-based shape (as opposed to a fully-qualified
/// `new java.util.TreeSet<>(...)`) silently skipped it and kept
/// resolving to a bare, argument-less `TreeSet`.
#[test]
fn diamond_constructor_inference_applies_to_import_resolved_simple_names_too() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        return;
    };
    let (mut db, sf) = TestDb::single_java(
        r#"import java.util.Set;
            import java.util.TreeSet;
            class Client {
                void m(Set<String> names) {
                    var sorted = new TreeSet<>(names);
                    for (var name : sorted) {
                        name.trim();
                    }
                }
            }"#,
    );
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
        "an import-resolved diamond TreeSet<>(Set<String>)'s element type must resolve to String, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: `new AtomicReference<>(null)`'s only constructor
/// argument is `null` — Java's bottom type (`Type::null_type`,
/// `TypeKind::Never`) — which must contribute no diamond-inference
/// binding (JLS §18.2.1 excludes `null` from the constraint set); binding
/// it structurally solved `E = Never`, which then failed the declared
/// LHS type's own assignability check (`AtomicReference<Exception>`)
/// even though the assignment is perfectly legal Java. `E` must instead
/// come from that same declared/expected type.
#[test]
fn diamond_constructor_ignores_null_argument_and_uses_expected_context() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        return;
    };
    let (mut db, sf) = TestDb::single_java(
        r#"class Client {
                void m() {
                    final java.util.concurrent.atomic.AtomicReference<Exception> ref =
                        new java.util.concurrent.atomic.AtomicReference<>(null);
                }
            }"#,
    );
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        diags.is_empty(),
        "AtomicReference<Exception> ref = new AtomicReference<>(null) must stay silent, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: `new LinkedBlockingQueue<>(capacity)`'s matching
/// single-arg constructor is `LinkedBlockingQueue(int capacity)`, which
/// doesn't reference the class's own type parameter `E` at all — there is
/// genuinely no information anywhere to solve `E` from. Defaulting it to
/// `Object` (rather than leaving the diamond's own type argument list
/// empty, its pre-existing behavior) fabricated a concrete type argument
/// the source never specified, which then failed an unrelated
/// invariant-generics assignability check downstream
/// (`BlockingQueue<Runnable> q = new LinkedBlockingQueue<>(5)`, a
/// perfectly legal Java assignment).
#[test]
fn diamond_constructor_with_no_type_param_information_stays_silent() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        return;
    };
    let (mut db, sf) = TestDb::single_java(
        r#"class Client {
                void m() {
                    java.util.concurrent.BlockingQueue<Runnable> q =
                        new java.util.concurrent.LinkedBlockingQueue<>(5);
                }
            }"#,
    );
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        diags.is_empty(),
        "BlockingQueue<Runnable> q = new LinkedBlockingQueue<>(5) must stay silent, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// A zero-argument generic factory from a class file
/// (`Collectors.toList()`'s own `<T> Collector<T, ?, List<T>>`) takes
/// its type argument from its target (JLS 18.5.2.1), here through the
/// enclosing `collect`'s inference, so `List<String> ys =
/// xs.stream().collect(Collectors.toList())` is a `List<String>`.
#[test]
fn bytecode_generic_method_with_no_arguments_infers_type_param_from_expected_context() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        return;
    };
    let (mut db, sf) = TestDb::single_java(
        r#"import java.util.List;
            import java.util.stream.Collectors;
            class Client {
                void m(List<String> xs) {
                    List<String> ys = xs.stream().collect(Collectors.toList());
                    for (String y : ys) {
                        y.trim();
                    }
                }
            }"#,
    );
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::TypeMismatch)),
        "List<String> ys = xs.stream().collect(Collectors.toList())'s RHS must infer \
             List<String>, not List<Object>, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a bytecode class declaring two same-arity overloads
/// that differ only in their last parameter being a plain type vs. a
/// varargs array of it (`Stream.of(T)` vs. `Stream.of(T...)`, both one
/// declared parameter at the class-file level) always resolved to
/// whichever the classfile listed first, regardless of the call's own
/// argument shape — `MemberDeclKind::Method.params` (what the old arity
/// check read) is never populated for a bytecode provider, so the arity
/// comparison silently never matched and the "exact match" search always
/// fell through to the first same-name candidate. Passing an array
/// directly to `of` must resolve to the varargs overload (`T` bound to
/// the array's *element* type), matching real Java overload resolution —
/// not a single-element `Stream` of the array itself.
#[test]
fn stream_of_an_array_resolves_the_varargs_overload_not_the_single_element_one() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        return;
    };
    let (mut db, sf) = TestDb::single_java(
        r#"class Client {
                void m(java.lang.reflect.Method[] methods) {
                    java.util.stream.Stream.of(methods)
                        .filter(m -> m.getName().equals("x"));
                }
            }"#,
    );
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
        "Stream.of(Method[]) must resolve to a Stream<Method>, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a generic varargs method called with several loose
/// (non-array) arguments (`Arrays.asList("a", "b", "c")`) only matched
/// the first argument against the declared `T[]` parameter positionally
/// — a bare `String` never structurally matches an array shape, so no
/// binding was extracted for `T` at all and it defaulted to `Object`,
/// misreporting the perfectly legal `List<String> xs = Arrays.asList(...)`
/// as a type mismatch.
#[test]
fn varargs_call_with_loose_arguments_binds_the_element_type() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        return;
    };
    let (mut db, sf) = TestDb::single_java(
        r#"class Client {
                void m() {
                    java.util.List<String> xs = java.util.Arrays.asList("a", "b", "c");
                }
            }"#,
    );
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        diags.is_empty(),
        "List<String> xs = Arrays.asList(\"a\", \"b\", \"c\") must stay silent, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: `Arrays.stream` overloads plain `stream` with
/// several array-shaped candidates at once (`int[]`, `long[]`,
/// `double[]`, `T[]`), all matching the "array-shaped last param" shape
/// the `Stream.of(T)`/`Stream.of(T...)` tiebreak looks for — this must
/// stay narrow enough to back off to the original first-candidate
/// behavior here rather than pick an unrelated primitive-array overload
/// (`Constructor<?>[]` is not assignable to any primitive array type).
#[test]
fn arrays_stream_of_a_reference_array_resolves_the_generic_overload() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        return;
    };
    let (mut db, sf) = TestDb::single_java(
        r#"class Client {
                java.lang.reflect.Constructor<?> m(java.lang.reflect.Constructor<?>[] ctors) {
                    return java.util.Arrays.stream(ctors).findFirst().orElseThrow();
                }
            }"#,
    );
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::TypeMismatch
                | vlie_diagnostics::DiagnosticKind::UnresolvedMethod
        )),
        "Arrays.stream(Constructor<?>[]) must resolve to Stream<Constructor<?>>, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

#[test]
fn bytecode_method_return_type_naming_the_class_param_is_not_confused_with_the_methods_own_param() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        return;
    };
    let (mut db, sf) = TestDb::single_java(
        r#"class Client {
                java.lang.reflect.Constructor<?> m(java.lang.reflect.Constructor<?>[] ctors) {
                    return java.util.Arrays.stream(ctors)
                        .findFirst()
                        .orElseThrow(() -> new RuntimeException("none"));
                }
            }"#,
    );
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::TypeMismatch)),
        "Optional<Constructor<?>>.orElseThrow(supplier) must return Constructor<?>, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a `SELF`-returning bytecode method (AssertJ's own
/// self-typed builder pattern) called on a receiver whose class-level
/// type argument is a wildcard — `Assertions.assertThat(String)` itself
/// really does declare `AbstractStringAssert<?>` as its return type —
/// must resolve to the receiver's own wildcard-carrying type, not
/// `Object`. Before the fix, `Star` had no real `Type` to substitute a
/// bare class-level `SELF` type parameter with, so the *entire* return
/// type collapsed to `Object`, and every subsequent chained call (here,
/// `.isEqualToIgnoringCase` on `.isNotEmpty()`'s own `SELF`-typed
/// result) reported unresolved.
#[test]
fn assertj_self_typed_chain_through_a_wildcard_receiver_resolves_past_object() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        return;
    };
    let Some(assertj_path) = find_local_maven_jar("org/assertj/assertj-core") else {
        return;
    };
    let (mut db, sf) = TestDb::single_java(
        r#"class Client {
                void f(java.security.MessageDigest md) throws Exception {
                    org.assertj.core.api.Assertions.assertThat(md.getAlgorithm()).isNotEmpty().isEqualToIgnoringCase("MD5");
                }
            }"#,
    );
    let entries: Vec<vlie_salsa::JarEntry> = vec![
        vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]),
        vlie_salsa::JarEntry::new(assertj_path, [1u8; 16]),
    ];
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(entries.as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
        "isEqualToIgnoringCase must resolve past isNotEmpty()'s SELF-typed \
             return on a wildcard receiver, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a generic method with no argument to constrain its
/// own type parameter and no expected-context (called in receiver
/// position, not directly assigned) resolves that parameter to
/// `TypeKind::Error`, which then flows into a further chained generic
/// call's return type. A type-mismatch check comparing that poisoned
/// return type against the correctly-declared variable type must not
/// fire — the two can even *print* identically once the mismatch is
/// nested deep enough for the printer's own truncation to hide the
/// `<error>` a level down, but a real mismatch can't be told apart from
/// this poisoned-but-fine case from the surface text, so it must be
/// suppressed structurally instead (vavr's `AbstractMapTest
/// .shouldZipNils`-shaped false positive).
#[test]
fn type_mismatch_is_suppressed_when_either_side_carries_a_nested_error_type() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        return;
    };
    let (mut db, sf) = TestDb::single_java(
        r#"class Tuple2<A, B> { }
            class Seq<T> {
                <U> Seq<Tuple2<T, U>> zip(Seq<U> other) { return null; }
            }
            class Client {
                static <T> Seq<Tuple2<Integer, T>> emptyInt() { return null; }
                static <U> Seq<U> emptySeq() { return null; }
                void f() {
                    Seq<Tuple2<Tuple2<Integer, Object>, Object>> actual =
                        emptyInt().zip(emptySeq());
                }
            }
            "#,
    );
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::TypeMismatch)),
        "an unconstrained generic method type param's Error-poisoned return \
             must not be reported as a type mismatch against a correctly-declared \
             variable type, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a `@NonNull` annotation nested *inside* an invariant
/// generic type argument (`Tuple2<@NonNull Integer, Integer>`, buried
/// inside `Box<...>`) must not, by itself, make an otherwise-identical
/// declared type read as a type mismatch. The Java nullability theme-12
/// specification (`project/specs/SPC-1260-java-nullability-diagnostics.md`)
/// states Java reports no nullability diagnostic, because nothing in
/// Java's own type system is nullability-sensitive, so a bare nullability-annotation
/// difference must never surface as `J08001 TypeMismatch` (vavr's own
/// `HashSet<Tuple2<Integer, String>> actual = of(1, 2).zip(of("a", "b",
/// "c"));`-shaped false positive, JSpecify `@NonNull` on `Tuple2`'s
/// component fields).
#[test]
fn nested_nonnull_annotation_difference_is_not_a_type_mismatch() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        return;
    };
    let (mut db, sf) = TestDb::single_java(
        r#"@interface NonNull {}
            class Tuple2<A, B> {}
            class HashSet<T> {
                static <T> HashSet<T> of(@NonNull T... elements) { return null; }
                <U> HashSet<Tuple2<T, U>> zip(HashSet<U> other) { return null; }
            }
            class Client {
                void m() {
                    HashSet<Tuple2<Integer, Integer>> actual = of(1, 2).zip(of(3, 4));
                }
                static <T> HashSet<T> of(@NonNull T... elements) { return null; }
            }
            "#,
    );
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::TypeMismatch)),
        "a nested @NonNull annotation difference alone must not be reported as \
             a type mismatch — Java has no nullability-sensitive generic type \
             system, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a bytecode class implementing a *nested* JDK
/// interface (`AbstractMap.SimpleEntry` implementing `Map.Entry`) must
/// resolve to the same canonical `TypeId` a source-side dotted
/// reference to that same nested interface (`Map.Entry<Integer,
/// Integer>` as a declared variable type) resolves to — `SimpleEntry`'s
/// own `implements` entry, parsed from its raw JVM binary name
/// (`Map$Entry`), previously kept the `$` as part of one flat simple
/// name instead of splitting it into nested `class_path` segments like a
/// dotted reference does, minting a *different*, structurally-equal-but-
/// not-`==` `TypeId` that a nominal-subtype walk could never match
/// against (`new AbstractMap.SimpleEntry<>(1, 2)` assigned to a
/// declared `Map.Entry<Integer, Integer>` variable).
#[test]
fn bytecode_class_implementing_a_nested_jdk_interface_matches_a_dotted_source_reference() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        return;
    };
    let (mut db, sf) = TestDb::single_java(
        r#"import java.util.AbstractMap;
            import java.util.Map;
            class Client {
                void m() {
                    Map.Entry<Integer, Integer> entry = new AbstractMap.SimpleEntry<>(1, 2);
                }
            }
            "#,
    );
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::TypeMismatch)),
        "AbstractMap.SimpleEntry implementing the nested interface Map.Entry \
             must resolve to the same TypeId a dotted source reference to \
             Map.Entry does, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// An unbound U::compareTo supplies the receiver of the comparator.
#[test]
fn method_ref_on_a_bound_type_param_sam_converts_through_its_bound() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        return;
    };
    let (mut db, sf) = TestDb::single_java(
        r#"class Client {
                Client sortBy(java.util.Comparator<Object> comparator) { return this; }
                Client sortBy(java.util.function.Function<Object, Object> mapper) { return this; }
                <U extends Comparable<? super U>> Client call() {
                    return sortBy(U::compareTo);
                }
            }
            "#,
    );
    let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::UnresolvedMethod
                | vlie_diagnostics::DiagnosticKind::NoApplicableOverload
        )),
        "U::compareTo must SAM-convert to Comparator<Object> through U's own bound, \
             got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: `common_supertype`'s "least common ancestor" search
/// must not let the trivial universal ancestor `Object` win over a real,
/// more specific shared ancestor just because it happens to appear
/// earlier in one side's supertype-chain iteration order (a class's own
/// short `extends` hop to `Object` vs. a longer walk through several
/// shared interfaces) — vavr's `Queue.dropWhile`-shaped false positive,
/// `ofAll(dropped.length() == length() ? this : dropped)`, where `this`
/// (`Queue<T>`, reaching `Object` in 2 hops via its own superclass) and
/// `dropped` (`List<T>`) share `LinearSeq<T>`/`Seq<T>`/`Traversable<T>`/
/// `Iterable<T>` several hops deeper.
#[test]
fn common_supertype_prefers_a_specific_shared_ancestor_over_object() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (sf, _) = db.add_java(
        r#"package test;
            interface Common<T> {}
            abstract class Base<T, SELF extends Base<T, SELF>> {}
            class A<T> extends Base<T, A<T>> implements Common<T> {}
            class B<T> implements Common<T> {}
            "#,
    );
    db.seal_workspace();
    let file_id = sf.file_id(db.db());
    let type_id = |name: &str| {
        vlie_salsa::TypeId::new(
            db.db(),
            vlie_salsa::DeclOrigin::Source(file_id),
            vlie_salsa::FqName::from_segments("test", &[name]),
        )
    };
    let applied = |name: &str| {
        vlie_type_model::Type::new(
            db.db(),
            TypeKind::Applied {
                base: type_id(name),
                args: Box::new([]),
                outer: None,
            },
            vlie_type_model::Nullability::NotNull,
        )
    };
    let mut checker = vlie_type_relations::SubtypeChecker::new(
        db.db(),
        vlie_declaration_index::ClassViewKey::POOL,
    );
    let common = checker.common_supertype(applied("A"), applied("B"));
    let common_base = match common.kind(db.db()) {
        TypeKind::Applied { base, .. } => *base,
        other => panic!("expected an Applied type, got {other:?}"),
    };
    assert_eq!(
        common_base,
        type_id("Common"),
        "expected the specific shared interface ancestor (Common), not Object — got {:?}",
        common.kind(db.db())
    );
}

/// Regression test: a chained call reached only via a supertype walk
/// (`isInstanceOf` is declared on `AbstractAssert`, several levels above
/// the actual `AbstractThrowableAssert` receiver `assertThatThrownBy`
/// returns) must resolve its `SELF` return to the *original* receiver's
/// own type, not the ancestor class the method happened to be found on
/// — otherwise a further call declared only on the real receiver (like
/// `hasMessage`, which `AbstractAssert` doesn't have) spuriously fails
/// to resolve.
#[test]
fn assertj_self_typed_chain_through_a_supertype_walk_keeps_the_real_receiver_type() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        return;
    };
    let Some(assertj_path) = find_local_maven_jar("org/assertj/assertj-core") else {
        return;
    };
    let (mut db, sf) = TestDb::single_java(
        r#"class Client {
                Runnable r;
                void f() {
                    org.assertj.core.api.Assertions.assertThatThrownBy(() -> r.run())
                        .isInstanceOf(NullPointerException.class)
                        .hasMessage("x");
                }
            }"#,
    );
    let entries: Vec<vlie_salsa::JarEntry> = vec![
        vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]),
        vlie_salsa::JarEntry::new(assertj_path, [1u8; 16]),
    ];
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(entries.as_slice());
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
        "hasMessage must resolve past isInstanceOf()'s supertype-walked SELF return, \
             got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// `source` over the JDK and the real `kotlin-stdlib`, each as its own
/// classpath entry. `None` when either is absent.
fn over_stdlib(db: &mut TestDb, stdlib: std::path::PathBuf) -> Option<()> {
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return None;
    };
    let jars: Arc<[vlie_salsa::JarEntry]> =
        Arc::from([jdk.clone(), content_hashed_jar_entry(stdlib)]);
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();
    Some(())
}

fn stdlib_jar() -> Option<std::path::PathBuf> {
    let jar = vlie_binary_archives::detect_kotlin_stdlib();
    if vlie_test_support::lacks("the Kotlin standard library jar", jar.is_some()) {
        return None;
    }
    jar
}

#[test]
fn comparable_extrema_choose_fixed_library_overloads() {
    let Some(stdlib) = stdlib_jar() else {
        return;
    };
    for (ty, callee, arguments, arity) in [
        ("String", "maxOf", "a, b", 2),
        ("String", "minOf", "a, b, \"x\"", 3),
        ("Choice", "maxOf", "a, b, Choice.C", 3),
        ("Choice", "minOf", "a, b", 2),
    ] {
        let source = format!(
            "fun check(a: {ty}, b: {ty}) = {callee}({arguments})\nenum class Choice {{ A, B, C }}"
        );
        let (mut test_db, file) = TestDb::single_kotlin(&source);
        if over_stdlib(&mut test_db, stdlib.clone()).is_none() {
            return;
        }
        let db = test_db.db();
        let result = inference(db, func_loc(db, file));
        assert!(
            result.diagnostics.is_empty(),
            "{source}: {:?}",
            result.diagnostics
        );
        let view = vlie_declaration_index::ClassViewKey::of_file(db, file.file_id(db));
        let selected = result.call_resolutions.iter().find_map(|(_, def)| {
            let DefKind::Function(member) = def.kind else {
                return None;
            };
            let declaration = vlie_declaration_index::type_decl_in(db, view, member.owner);
            let function = declaration.kotlin_member(member.index)?.function()?;
            (function.name == callee).then(|| {
                (
                    function.value_parameters.len(),
                    function
                        .value_parameters
                        .iter()
                        .any(|p| p.vararg_element_type.is_some()),
                )
            })
        });
        assert_eq!(
            selected,
            Some((arity, false)),
            "wrong overload for {source}"
        );
    }
}

#[test]
fn iterable_extrema_select_declarations_with_correct_nullability() {
    let Some(stdlib) = stdlib_jar() else {
        return;
    };
    let mut actual = Vec::new();
    for (receiver, callee) in [
        ("List<Long>", "min"),
        ("Iterable<Long>", "max"),
        ("Iterable<Long>", "minOrNull"),
        ("List<Long>", "maxOrNull"),
    ] {
        let source = format!("fun check(values: {receiver}) = values.{callee}()");
        let (mut test_db, file) = TestDb::single_kotlin(&source);
        if over_stdlib(&mut test_db, stdlib.clone()).is_none() {
            return;
        }
        let db = test_db.db();
        let func = func_loc(db, file);
        let result = inference(db, func);
        let expr = function_body(db, func)
            .body
            .body_expr
            .expect("function body");
        let ty = result.expr_types.get(expr).expect("extremum type");
        let view = vlie_declaration_index::ClassViewKey::of_file(db, file.file_id(db));
        let nullable = result.call_resolutions.iter().find_map(|(_, def)| {
            let DefKind::Function(member) = def.kind else {
                return None;
            };
            let declaration = vlie_declaration_index::type_decl_in(db, view, member.owner);
            let function = declaration.kotlin_member(member.index)?.function()?;
            (function.name == callee).then_some(function.return_type.nullable)
        });
        actual.push((callee, TypePrinter::new(db).display_type(ty), nullable));
    }
    assert_eq!(
        actual,
        [
            ("min", "Long".to_string(), Some(false)),
            ("max", "Long".to_string(), Some(false)),
            ("minOrNull", "Long?".to_string(), Some(true)),
            ("maxOrNull", "Long?".to_string(), Some(true)),
        ]
    );
}

#[test]
fn iterable_extrema_skip_the_hidden_compatibility_declaration() {
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};
    let Some(stdlib) = stdlib_jar() else {
        return;
    };
    let (mut test_db, file) =
        TestDb::single_kotlin("fun check(values: Iterable<Long>) = values.minBy { it }");
    if over_stdlib(&mut test_db, stdlib).is_none() {
        return;
    }
    let file_id = file.file_id(test_db.db());
    let id = CompilationId {
        module: "m".into(),
        name: "main".into(),
    };
    for api_version in [Some(vlie_core::KotlinVersion::MIN), None] {
        let compilation = Compilation {
            kotlinc: Some(std::sync::Arc::new(KotlincOptions {
                language_version: Some(vlie_core::KotlinVersion::V2_1),
                api_version,
                ..KotlincOptions::default()
            })),
            ..Compilation::default()
        };
        let input = FileCompilations::new(
            test_db.db(),
            std::collections::BTreeMap::from([(file_id, id.clone())]),
            std::collections::BTreeMap::from([(id.clone(), compilation)]),
        );
        test_db.db_mut().set_file_compilations(input);
        let db = test_db.db();
        let result = inference(db, func_loc(db, file));
        let view = vlie_declaration_index::ClassViewKey::of_file(db, file_id);
        let nullable = result.call_resolutions.iter().find_map(|(_, def)| {
            let DefKind::Function(member) = def.kind else {
                return None;
            };
            let declaration = vlie_declaration_index::type_decl_in(db, view, member.owner);
            let function = declaration.kotlin_member(member.index)?.function()?;
            (function.name == "minBy").then_some(function.return_type.nullable)
        });
        assert_eq!(nullable, Some(false));
    }
}

#[test]
fn string_contains_resolves_to_the_matching_library_extension() {
    let Some(stdlib) = stdlib_jar() else {
        return;
    };
    for (argument, parameter, defaulted) in [
        (r#""b""#, "kotlin.CharSequence", true),
        (
            r#"ignoreCase = false, other = "b""#,
            "kotlin.CharSequence",
            true,
        ),
        ("'b'", "kotlin.Char", true),
        (r#"Regex("b")"#, "kotlin.text.Regex", false),
    ] {
        let source = format!(r#"fun check(): Boolean = "a".contains({argument})"#);
        let (mut test_db, file) = TestDb::single_kotlin(&source);
        if over_stdlib(&mut test_db, stdlib.clone()).is_none() {
            return;
        }
        let db = test_db.db();
        let result = inference(db, func_loc(db, file));
        assert!(
            result.diagnostics.is_empty(),
            "unexpected diagnostics for contains({argument}): {:?}",
            result.diagnostics
        );
        let view = vlie_declaration_index::ClassViewKey::of_file(db, file.file_id(db));
        let selected = result.call_resolutions.iter().find_map(|(_, def)| {
            let DefKind::Function(member) = def.kind else {
                return None;
            };
            let declaration = vlie_declaration_index::type_decl_in(db, view, member.owner);
            let function = declaration.kotlin_member(member.index)?.function()?;
            if function.name != "contains" {
                return None;
            }
            let receiver = function.receiver.as_ref()?.classifier.clone();
            let first = function.value_parameters.first()?.ty.classifier.clone();
            let takes_default = function.value_parameters.iter().any(|p| p.declares_default);
            Some((receiver, first, takes_default))
        });
        use vlie_binary_declarations::kotlin_model::KotlinClassifier::Class;
        assert_eq!(
            selected,
            Some((
                Class("kotlin.CharSequence".into()),
                Class(parameter.into()),
                defaulted
            )),
            "wrong extension for contains({argument})"
        );
    }
}

#[test]
fn collection_bounded_receiver_intersect_selects_iterable_extension() {
    let Some(stdlib) = stdlib_jar() else {
        return;
    };
    let source =
        "fun <T, C : Collection<T>> C?.f(vararg expected: T) = this!!.intersect(setOf(expected))";
    let (mut test_db, file) = TestDb::single_kotlin(source);
    if over_stdlib(&mut test_db, stdlib).is_none() {
        return;
    }
    let db = test_db.db();
    let func = func_loc(db, file);
    let result = inference(db, func);
    assert!(
        result.diagnostics.is_empty(),
        "unexpected diagnostics for {source}: {:?}",
        result.diagnostics
    );
    let view = vlie_declaration_index::ClassViewKey::of_file(db, file.file_id(db));
    let (call_expr, selected) = result
        .call_resolutions
        .iter()
        .find_map(|(expr, def)| {
            let DefKind::Function(member) = def.kind else {
                return None;
            };
            let declaration = vlie_declaration_index::type_decl_in(db, view, member.owner);
            let function = declaration.kotlin_member(member.index)?.function()?;
            if function.name != "intersect" {
                return None;
            }
            let receiver = function.receiver.as_ref()?.classifier.clone();
            let first = function.value_parameters.first()?.ty.classifier.clone();
            Some((
                expr,
                (member.owner.fqn(db).class_path.join("."), receiver, first),
            ))
        })
        .expect("intersect call should resolve to a stdlib extension");
    use vlie_binary_declarations::kotlin_model::KotlinClassifier::Class;
    assert_eq!(
        selected,
        (
            "CollectionsKt___CollectionsKt".to_string(),
            Class("kotlin.collections.Iterable".into()),
            Class("kotlin.collections.Iterable".into()),
        ),
        "wrong intersect overload selected for {source}"
    );
    let inferred = result
        .expr_types
        .get(call_expr)
        .expect("intersect call should have an inferred type");
    assert_eq!(
        TypePrinter::new(db).display_type(inferred),
        "Set<Any?>",
        "expected common element type Set<Any?> for {source}"
    );
}

/// `Result.getOrNull` is a member of a value class, which the class file
/// holds as a static `getOrNull-impl`. A Kotlin call finds the member by
/// its Kotlin name, and its result is no `Unit`: passing it to a
/// `String?` parameter reports nothing.
#[test]
fn a_value_class_member_is_found_by_its_kotlin_name() {
    let Some(stdlib) = stdlib_jar() else {
        return;
    };
    let (mut db, sf) = TestDb::single_kotlin(
        "fun g(r: Result<String>) { take(r.getOrNull()) }\nfun take(s: String?) {}",
    );
    if over_stdlib(&mut db, stdlib).is_none() {
        return;
    }
    let result = inference(db.db(), func_loc(db.db(), sf));
    assert!(
        result.diagnostics.is_empty(),
        "r.getOrNull() must resolve and take a String?, got {:?}",
        result.diagnostics
    );
}

/// A Kotlin `const val` of a companion has no JVM getter or field of its
/// own on the companion: the field is the outer class's. A Java read of
/// `Uuid.Companion.SIZE_BYTES` finds no field, as javac does, where a
/// Kotlin read finds the property.
#[test]
fn a_java_read_of_a_metadata_only_property_finds_no_field() {
    let Some(stdlib) = stdlib_jar() else {
        return;
    };
    let (mut db, sf) = TestDb::single_java(
        "class A { int m() { return kotlin.uuid.Uuid.Companion.SIZE_BYTES; } }",
    );
    if over_stdlib(&mut db, stdlib).is_none() {
        return;
    }
    let result = inference(db.db(), func_loc(db.db(), sf));
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedField)),
        "javac finds no field SIZE_BYTES on the companion, got {:?}",
        result.diagnostics
    );
}

/// A bytecode `suspend` function-type parameter is modeled as
/// `TypeKind::Function { suspend: true, .. }` with an extension function
/// type's receiver kept separate from its positional parameters (REQ-2264).
#[test]
fn bytecode_suspend_lambda_parameters_are_suspend_function_types_with_separate_receiver() {
    let Some(stdlib) = stdlib_jar() else {
        return;
    };
    let source = "\
fun check() {
    val plain = suspend { 42 }
    val seq: Sequence<Int> = sequence { yield(1) }
    val rec = DeepRecursiveFunction<Int, Int> { n ->
        if (n <= 1) 1 else n * callRecursive(n - 1)
    }
}";
    let (mut db, sf) = TestDb::single_kotlin(source);
    if over_stdlib(&mut db, stdlib).is_none() {
        return;
    }
    let db = db.db();
    let func = func_loc(db, sf);
    let body = vlie_hir_queries::function_body(db, func);
    let result = inference(db, func);
    assert!(
        result.diagnostics.is_empty(),
        "expected no diagnostics for stdlib suspend calls, got {:?}",
        result.diagnostics
    );

    let fim = vlie_name_resolution::file_import_map(db, sf);
    let view = vlie_declaration_index::ClassViewKey::of_file(db, sf.file_id(db));

    // Check `DeepRecursiveFunction`'s bytecode constructor parameter directly:
    // `suspend DeepRecursiveScope<T, R>.(T) -> R`.
    let deep_recursive = vlie_declaration_index::resolve_type_id_in_view(
        db,
        view,
        "kotlin",
        "DeepRecursiveFunction",
    )
    .expect("kotlin.DeepRecursiveFunction");
    let ctor_idx = vlie_declaration_index::type_decl_in(db, view, deep_recursive)
        .members(db)
        .iter()
        .find(|m| {
            matches!(
                m.kind,
                vlie_declaration_types::MemberDeclKind::Constructor { .. }
            )
        })
        .expect("DeepRecursiveFunction constructor")
        .member_index;
    let ctor_params = member_parameters(db, &fim, deep_recursive, deep_recursive, ctor_idx)
        .expect("DeepRecursiveFunction constructor parameters");
    assert_eq!(ctor_params.types.len(), 1);
    let TypeKind::Function {
        receiver: Some(ctor_recv),
        params: ctor_fn_params,
        ret: ctor_ret,
        suspend: true,
    } = ctor_params.types[0].kind(db)
    else {
        panic!(
            "expected suspend extension function type, got {:?}",
            ctor_params.types[0].kind(db)
        );
    };
    assert!(
        matches!(
            ctor_recv.kind(db),
            TypeKind::Applied { base, .. }
                if base.fqn(db).class_path.last().map(|s| s.as_str())
                    == Some("DeepRecursiveScope")
        ),
        "expected DeepRecursiveScope receiver, got {:?}",
        ctor_recv.kind(db)
    );
    assert_eq!(
        ctor_fn_params.len(),
        1,
        "receiver must stay separate from positional parameter T"
    );
    assert!(
        matches!(
            ctor_ret.kind(db),
            TypeKind::TypeParam { owner, index: 1 } if *owner == deep_recursive
        ),
        "expected return type R (type param 1 of DeepRecursiveFunction), got {:?}",
        ctor_ret.kind(db)
    );

    // Check each lambda expression's inferred type in source order:
    // 1) `suspend { 42 }` -> `suspend () -> Int`
    // 2) `sequence { yield(1) }` -> `suspend SequenceScope<Int>.() -> Unit`
    // 3) `DeepRecursiveFunction<Int, Int> { n -> ... }` -> `suspend DeepRecursiveScope<Int, Int>.(Int) -> Int`
    let mut lambdas: Vec<_> = body
        .body
        .exprs
        .iter()
        .filter(|(_, expr)| matches!(expr, vlie_hir_queries::Expr::Lambda { .. }))
        .filter_map(|(expr, _)| {
            let range = body.source_map.expr_source(expr)?.as_ref()?.range_in_body();
            Some((range.start(), expr))
        })
        .collect();
    lambdas.sort_by_key(|(start, _)| *start);
    assert_eq!(lambdas.len(), 3, "expected 3 lambdas in fixture");

    let printer = TypePrinter::new(db);
    let lambda_tys: Vec<_> = lambdas
        .into_iter()
        .map(|(_, expr)| result.expr_types.get(expr).expect("lambda type"))
        .collect();

    // 1) plain suspend lambda
    assert!(
        matches!(
            lambda_tys[0].kind(db),
            TypeKind::Function {
                receiver: None,
                params,
                ret,
                suspend: true,
            } if params.is_empty() && printer.display_type(*ret) == "Int"
        ),
        "expected suspend () -> Int, got {}",
        printer.display_type(lambda_tys[0])
    );

    // 2) suspend extension lambda with no positional parameters
    assert!(
        matches!(
            lambda_tys[1].kind(db),
            TypeKind::Function {
                receiver: Some(recv),
                params,
                ret,
                suspend: true,
            } if params.is_empty()
                && matches!(
                    recv.kind(db),
                    TypeKind::Applied { base, .. }
                        if base.fqn(db).class_path.last().map(|s| s.as_str())
                            == Some("SequenceScope")
                )
                && printer.display_type(*ret) == "Unit"
        ),
        "expected suspend SequenceScope<Int>.() -> Unit, got {}",
        printer.display_type(lambda_tys[1])
    );

    // 3) suspend extension lambda with receiver and positional parameter
    assert!(
        matches!(
            lambda_tys[2].kind(db),
            TypeKind::Function {
                receiver: Some(recv),
                params,
                ret,
                suspend: true,
            } if params.len() == 1
                && matches!(
                    recv.kind(db),
                    TypeKind::Applied { base, .. }
                        if base.fqn(db).class_path.last().map(|s| s.as_str())
                            == Some("DeepRecursiveScope")
                )
                && printer.display_type(*ret) == "Int"
        ),
        "expected suspend DeepRecursiveScope<Int, Int>.(Int) -> Int, got {}",
        printer.display_type(lambda_tys[2])
    );
}

/// A bytecode Kotlin class whose supertype argument is a `suspend`
/// function type (`abstract class S0 : Handler<suspend () -> Int>`,
/// `abstract class S2 : Handler<suspend (Int, Int) -> String>`,
/// `abstract class SExt : Handler<suspend Box.(Int) -> String>`) must
/// surface the substituted parameter as `TypeKind::Function { suspend: true, .. }`
/// with any extension receiver separate from positional parameters (REQ-2264).
#[test]
fn bytecode_supertype_suspend_function_type_arguments_surface_as_suspend_functions() {
    let Some(stdlib) = stdlib_jar() else {
        return;
    };
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let has_kotlinc = std::process::Command::new("kotlinc")
        .arg("-version")
        .output()
        .is_ok_and(|out| out.status.success());
    if vlie_test_support::lacks("kotlinc", has_kotlinc) {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let lib_src = dir.path().join("Lib.kt");
    let lib_jar = dir.path().join("lib.jar");
    std::fs::write(
        &lib_src,
        "\
package lib
class Box(val value: Int)
interface Handler<F> { fun on(f: F) }
abstract class S0 : Handler<suspend () -> Int>
abstract class S2 : Handler<suspend (Int, Int) -> String>
abstract class SExt : Handler<suspend Box.(Int) -> String>
",
    )
    .expect("write lib source");
    let status = std::process::Command::new("kotlinc")
        .arg("-d")
        .arg(&lib_jar)
        .arg(&lib_src)
        .status()
        .expect("invoke kotlinc");
    assert!(status.success(), "kotlinc failed with {status}");

    let source = "\
import lib.S0
import lib.S2
import lib.SExt

fun check(s0: S0, s2: S2, sext: SExt) {
    5.let { s0.on { it + 1 } }
    s2.on { a, b -> \"x\" + (a + b) }
    sext.on { n -> \"x\" + (value + n) }
}";
    let (mut db, sf) = TestDb::single_kotlin(source);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from([
        jdk.clone(),
        content_hashed_jar_entry(stdlib),
        content_hashed_jar_entry(lib_jar),
    ]);
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();

    let db = db.db();
    let func = func_loc(db, sf);
    let body = vlie_hir_queries::function_body(db, func);
    let result = inference(db, func);
    assert!(
        result.diagnostics.is_empty(),
        "expected no diagnostics for bytecode supertype suspend lambdas, got {:?}",
        result.diagnostics
    );

    let mut lambdas: Vec<_> = body
        .body
        .exprs
        .iter()
        .filter(|(_, expr)| matches!(expr, vlie_hir_queries::Expr::Lambda { .. }))
        .filter_map(|(expr, _)| {
            let range = body.source_map.expr_source(expr)?.as_ref()?.range_in_body();
            Some((range.start(), expr))
        })
        .collect();
    lambdas.sort_by_key(|(start, _)| *start);
    // 0: outer `5.let { ... }`, 1: `s0.on { it + 1 }`, 2: `s2.on { a, b -> ... }`, 3: `sext.on { n -> ... }`
    assert_eq!(lambdas.len(), 4, "expected 4 lambdas in fixture");
    let printer = TypePrinter::new(db);
    let ty = |idx: usize| result.expr_types.get(lambdas[idx].1).expect("lambda type");

    assert!(
        matches!(
            ty(1).kind(db),
            TypeKind::Function {
                receiver: None,
                params,
                ret,
                suspend: true,
            } if params.is_empty() && printer.display_type(*ret) == "Int"
        ),
        "expected suspend () -> Int for S0, got {}",
        printer.display_type(ty(1))
    );
    assert!(
        matches!(
            ty(2).kind(db),
            TypeKind::Function {
                receiver: None,
                params,
                ret,
                suspend: true,
            } if params.len() == 2 && printer.display_type(*ret) == "String"
        ),
        "expected suspend (Int, Int) -> String for S2, got {}",
        printer.display_type(ty(2))
    );
    assert!(
        matches!(
            ty(3).kind(db),
            TypeKind::Function {
                receiver: Some(recv),
                params,
                ret,
                suspend: true,
            } if params.len() == 1
                && printer.display_type(*recv) == "Box"
                && printer.display_type(*ret) == "String"
        ),
        "expected suspend Box.(Int) -> String for SExt, got {}",
        printer.display_type(ty(3))
    );
}

#[test]
fn java_sam_nullable_param_tostring_resolves_without_unsafe_call() {
    let Some(stdlib) = stdlib_jar() else {
        return;
    };
    let mut test_db = TestDb::new();
    test_db.add_java(
        "package org.jspecify.annotations;\n\
             import java.lang.annotation.*;\n\
             @Target(ElementType.TYPE_USE)\n\
             @Retention(RetentionPolicy.RUNTIME)\n\
             public @interface Nullable {}",
    );
    test_db.add_java(
        "import org.jspecify.annotations.Nullable;\n\
             public class Api {\n\
                 public interface After {\n\
                     void apply(String ctx, @Nullable Object value, @Nullable Throwable failure);\n\
                 }\n\
                 public Api after(After callback) { return this; }\n\
             }",
    );
    let (use_sf, _) = test_db.add_kotlin(
        "class Scope\n\
             class Use : Api() {\n\
                 fun after(handler: Scope.() -> Unit): Use = this\n\
                 fun check() {\n\
                     after { ctx, value, failure -> println(value.toString()) }\n\
                 }\n\
             }",
    );
    if over_stdlib(&mut test_db, stdlib).is_none() {
        return;
    }
    let db = test_db.db();
    let file_id = use_sf.file_id(db);
    // `Use` is item 1 (`Scope` is item 0); `check` is member 1 (`after` is member 0).
    let check_loc = FunctionLoc::of_member(
        db,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(1),
        1,
    );
    let result = inference(db, check_loc);
    assert!(
        !result
            .diagnostics
            .iter()
            .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::KUnsafeCall),
        "expected Any?.toString() on nullable Java SAM lambda parameter without K12004, got: {:?}",
        result.diagnostics
    );
    // Verify call attribution: `value.toString()` must select the stdlib
    // nullable-receiver extension (`Any?.toString()`), not `Any.toString()`
    // or `Object.toString()`, with receiver `Any?` and result `String`.
    let bwsm = vlie_hir_queries::function_body(db, check_loc);
    let (tostring_expr, recv_expr) = bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            vlie_hir_queries::Expr::Call {
                receiver: Some(r),
                method_name,
                ..
            } if method_name == "toString" => Some((id, *r)),
            _ => None,
        })
        .expect("expected `value.toString()` call in check()");
    let view = vlie_declaration_index::ClassViewKey::of_file(db, file_id);
    let printer = TypePrinter::new(db);
    let recv_ty = result
        .expr_types
        .get(recv_expr)
        .expect("expected inferred receiver type");
    let call_ty = result
        .expr_types
        .get(tostring_expr)
        .expect("expected inferred call type");
    assert_eq!(
        printer.display_type(recv_ty),
        "Any?",
        "expected nullable receiver type `Any?`"
    );
    assert_eq!(
        printer.display_type(call_ty),
        "String",
        "expected `toString()` result type `String`"
    );
    let def = result
        .call_resolutions
        .get(tostring_expr)
        .expect("expected resolved declaration for `value.toString()`");
    let DefKind::Function(member) = def.kind else {
        panic!("expected facade extension function for `value.toString()`");
    };
    let decl = vlie_declaration_index::type_decl_in(db, view, member.owner);
    assert!(
        decl.is_kotlin_file_facade(db),
        "expected Kotlin stdlib facade extension `Any?.toString()`, got member of {:?}",
        member.owner.fqn(db)
    );
    assert!(
        decl.kotlin_receiver_type(member.index).is_some(),
        "expected nullable-receiver extension `Any?.toString()`"
    );
}

#[test]
fn nullable_type_parameter_tostring_selects_stdlib_extension() {
    let Some(stdlib) = stdlib_jar() else {
        return;
    };
    let (mut test_db, file) = TestDb::single_kotlin(include_str!(
        "../../../../diagnostics/kotlin/12-nullability/UnsafeCall_nullable-type-parameter-to-string-safe-let.kt"
    ));
    if over_stdlib(&mut test_db, stdlib).is_none() {
        return;
    }
    let db = test_db.db();
    let view = vlie_declaration_index::ClassViewKey::of_file(db, file.file_id(db));
    let printer = TypePrinter::new(db);
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let vlie_item_tree::Item::Class(editor) = &tree.items[0] else {
        panic!("expected Editor class");
    };
    let parse_member = (0..)
            .zip(editor.members.iter())
            .find_map(|(index, member)| {
                matches!(member, vlie_item_tree::MemberItem::Method(method) if method.name.as_str() == "parse")
                    .then_some(index)
            })
            .expect("parse method");
    // Editor.parse and the top-level format function exercise two
    // different expression contexts with nullable receivers.
    for (item, member, expected_receiver) in [(0, parse_member, "T?"), (1, 0, "Any?")] {
        let loc = func_loc_at(db, file, item, member);
        let result = inference(db, loc);
        assert!(
            !result
                .diagnostics
                .iter()
                .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::KUnsafeCall),
            "unexpected unsafe call: {:?}",
            result.diagnostics
        );
        let body = function_body(db, loc);
        let (call, receiver) = body
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| match expr {
                vlie_hir_queries::Expr::Call {
                    receiver: Some(receiver),
                    method_name,
                    ..
                } if method_name == "toString" => Some((id, *receiver)),
                _ => None,
            })
            .expect("toString call");
        let receiver_type = result.expr_types.get(receiver).expect("receiver type");
        assert_eq!(printer.display_type(receiver_type), expected_receiver);
        let call_type = result.expr_types.get(call).expect("call result type");
        assert_eq!(printer.display_type(call_type), "String");
        let resolved = result.call_resolutions.get(call).expect("resolved call");
        let DefKind::Function(member) = resolved.kind else {
            panic!("expected a stdlib extension function");
        };
        let declaration = vlie_declaration_index::type_decl_in(db, view, member.owner);
        assert!(declaration.is_kotlin_file_facade(db));
        assert!(matches!(
            declaration.kotlin_receiver_type(member.index),
            Some(vlie_item_tree::TypeRef::Named {
                name,
                nullable: vlie_type_model::Nullability::Nullable,
                ..
            }) if name.as_str() == "Any"
        ));
    }
}

/// Finds the newest jar under `<local repo>/<group_path>/<artifact>/*/`.
/// `None` when no local Maven repository or matching jar exists — callers
/// skip the test entirely in that case, the same convention
/// `vlie_binary_archives::detect_jdk` already uses for an unavailable JDK.
fn find_local_maven_jar(group_artifact_path: &str) -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME")?;
    let base = std::path::Path::new(&home)
        .join(".m2/repository")
        .join(group_artifact_path);
    let mut versions: Vec<std::path::PathBuf> = std::fs::read_dir(&base)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    versions.sort();
    let newest = versions.last()?;
    let artifact = group_artifact_path.rsplit('/').next()?;
    std::fs::read_dir(newest)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| {
            p.extension().is_some_and(|e| e == "jar")
                && p.file_stem().is_some_and(|s| {
                    let s = s.to_string_lossy();
                    s.starts_with(artifact) && !s.contains("sources") && !s.contains("javadoc")
                })
        })
}

#[test]
fn capture_cycle_invalidation_clears_oscillating_member_write_only() {
    let (mut db, file) = TestDb::single_kotlin(
        "fun f() {\n\
                 var x: Any? = 1\n\
                 var y: Any? = 1\n\
                 class Local {\n\
                     fun m() {\n\
                         x = 1\n\
                         y = 2\n\
                     }\n\
                 }\n\
             }",
    );
    db.seal_workspace();
    let db = db.db();
    let func = vlie_hir_queries::FunctionLoc::of_member(
        db,
        file.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let bwsm = vlie_hir_queries::function_body(db, func);
    let mut captures =
        vlie_inference_context::refinements::compute_captured_mutated_locals(db, func, &bwsm);
    let entries = captures.entries_for_lowering();
    assert_eq!(entries.len(), 2);
    let (body_x, expr_x) = (entries[0].writes[0].body, entries[0].writes[0].expr);
    let (body_y, expr_y) = (entries[1].writes[0].body, entries[1].writes[0].expr);

    let int_ty = vlie_type_model::Type::new_primitive(db, vlie_type_model::PrimitiveType::Int);
    let long_ty = vlie_type_model::Type::new_primitive(db, vlie_type_model::PrimitiveType::Long);

    // 2-cycle: `x` alternates Int <-> Long across S1 and S2; `y` stays Int.
    captures.record_type(body_x, expr_x, Some(int_ty));
    captures.record_type(body_y, expr_y, Some(int_ty));
    let s1 = captures.value_types();

    captures.record_type(body_x, expr_x, Some(long_ty));
    captures.record_type(body_y, expr_y, Some(int_ty));
    let s2 = captures.value_types();

    // Restore S1 as the repeated state and invalidate against [S1, S2].
    captures.record_type(body_x, expr_x, Some(int_ty));
    captures.record_type(body_y, expr_y, Some(int_ty));
    captures.invalidate_cyclic_members(&[s1, s2]);

    let settled = captures.value_types();
    assert!(
        settled
            .iter()
            .all(|&(b, e, _)| !(b == body_x && e == expr_x)),
        "oscillating member write must be invalidated to Unknown: {settled:?}"
    );
    assert!(
        settled
            .iter()
            .any(|&(b, e, t)| b == body_y && e == expr_y && t == int_ty),
        "constant member write must keep its proven type across a 2-cycle: {settled:?}"
    );
}

#[test]
fn anonymous_class_preserves_enclosing_type_arguments_of_member_classes() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (sf, _) = db.add_java(
        r#"interface Cursor<E> {
                E next();
            }
            class Container<T> {
                class Entry {
                    T value;
                }

                Cursor<Entry> entries;
                Entry[] slots;

                Cursor<T> fromCursor() {
                    return new Cursor<T>() {
                        final Cursor<Entry> cursor = entries;

                        public T next() {
                            return cursor.next().value;
                        }
                    };
                }

                Cursor<T> fromArray() {
                    return new Cursor<T>() {
                        final Entry[] array = slots;

                        public T next() {
                            return array[0].value;
                        }
                    };
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        diags.is_empty(),
        "JLS 8.1.3 and 6.5.5.1: Entry in both anonymous classes captures Container<T>, got {diags:?}"
    );
}

#[test]
fn object_expression_preserves_enclosing_type_arguments_of_inner_classes() {
    let (mut db, sf) = TestDb::single_kotlin(
        r#"interface Reader<T> {
                fun read(): T
            }
            class Container<T> {
                inner class Cell(val value: T)

                fun reader(cell: Cell): Reader<T> = object : Reader<T> {
                    val current: Cell = cell

                    override fun read(): T = current.value
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        diags.is_empty(),
        "object member signature loses enclosing arguments: {diags:?}"
    );
}

#[test]
fn body_class_signatures_keep_kotlin_alias_expansions() {
    let (mut db, sf) = TestDb::single_kotlin(
        r#"class Left
            class Right
            class Duo<A, B>(val first: A, val second: B)
            typealias Swapped<A, B> = Duo<B, A>
            typealias Handler = (Left) -> Right
            interface Marker
            class Owner {
                typealias TextPair = Duo<Right, Left>
                fun make(): Marker = object : Marker {
                    fun read(pair: Swapped<Left, Right>, handler: Handler): Right {
                        val local: Swapped<Left, Right> = pair
                        val callback: Handler = handler
                        val text: Right = local.first
                        return callback(local.second)
                    }
                    fun member(pair: TextPair): Right {
                        val local: TextPair = pair
                        return local.first
                    }
                }
            }"#,
    );
    db.seal_workspace();
    let db = db.db();
    let fim = vlie_name_resolution::file_import_map(db, sf);
    let view = vlie_declaration_index::ClassViewKey::of_file(db, sf.file_id(db));
    let mut checked = 0;
    for func in file_functions(db, sf) {
        let Some(class) = vlie_hir_queries::inner_class_type_id(db, func) else {
            continue;
        };
        let Some(vlie_item_tree::MemberItem::Method(method)) =
            vlie_hir_queries::inner_member_item(db, func)
        else {
            continue;
        };
        if !matches!(method.name.as_str(), "read" | "member") {
            continue;
        }
        let printer = vlie_type_display::TypePrinter::new(db);
        let resolve = |ty: &vlie_item_tree::TypeRef| {
            vlie_type_hierarchy::supertypes::resolve_body_class_member_type(
                db, view, &fim, class, ty,
            )
        };
        let pair = resolve(&method.params[0].type_ref);
        let TypeKind::Applied { args, .. } = pair.kind(db) else {
            panic!("alias must resolve to a parameterized class: {pair:?}");
        };
        assert_eq!(args.len(), 2, "both alias arguments must be retained");
        assert!(
            matches!(&args[0], vlie_type_model::TypeArg::Invariant(ty) if printer.display_type(*ty) == "Right")
        );
        assert!(
            matches!(&args[1], vlie_type_model::TypeArg::Invariant(ty) if printer.display_type(*ty) == "Left")
        );
        if method.name.as_str() == "read" {
            let handler = resolve(&method.params[1].type_ref);
            assert!(
                matches!(handler.kind(db), TypeKind::Function { .. }),
                "function alias lost its function type: {handler:?}"
            );
        }
        let result = inference(db, func);
        let body = function_body(db, func);
        let binding = |name| {
            result
                .binding_types
                .iter()
                .find_map(|(id, ty)| (body.body.bindings[id].name.as_str() == name).then_some(*ty))
                .expect("expected the local binding")
        };
        assert_eq!(
            printer.display_type(binding("local")),
            printer.display_type(pair)
        );
        if method.name.as_str() == "read" {
            assert!(matches!(
                binding("callback").kind(db),
                TypeKind::Function { .. }
            ));
        }
        let mut fields = 0;
        for (expr, ty) in result.expr_types.iter() {
            if let vlie_hir_queries::Expr::FieldAccess { name, .. } = &body.body.exprs[expr] {
                match name.as_str() {
                    "first" => assert_eq!(printer.display_type(ty), "Right"),
                    "second" => assert_eq!(printer.display_type(ty), "Left"),
                    _ => continue,
                }
                fields += 1;
            }
        }
        assert!(fields > 0, "alias member accesses must be attributed");
        checked += 1;
    }
    assert_eq!(checked, 2, "both alias member signatures must be analyzed");
    let diags = type_diagnostics(db, sf);
    assert!(
        diags.is_empty(),
        "alias signatures and bodies must type-check: {diags:?}"
    );
}

#[test]
fn body_class_signatures_respect_kotlin_non_inner_capture_boundary() {
    let (mut db, sf) = TestDb::single_kotlin(
        r#"package sample
            class T
            class Duo<A, B>(val first: A, val second: B)
            class Outer<T> {
                class Nested {
                    fun make() = object {
                        fun read(pair: Duo<T, T>): sample.T {
                            val local: Duo<T, T> = pair
                            return local.first
                        }
                    }
                }
            }"#,
    );
    db.seal_workspace();
    let db = db.db();
    let fim = vlie_name_resolution::file_import_map(db, sf);
    let view = vlie_declaration_index::ClassViewKey::of_file(db, sf.file_id(db));
    let mut checked = false;
    for func in file_functions(db, sf) {
        let Some(class) = vlie_hir_queries::inner_class_type_id(db, func) else {
            continue;
        };
        let Some(vlie_item_tree::MemberItem::Method(method)) =
            vlie_hir_queries::inner_member_item(db, func)
        else {
            continue;
        };
        if method.name.as_str() != "read" {
            continue;
        }
        let ty = vlie_type_hierarchy::supertypes::resolve_body_class_member_type(
            db,
            view,
            &fim,
            class,
            &method.params[0].type_ref,
        );
        let TypeKind::Applied { args, .. } = ty.kind(db) else {
            panic!("expected Duo<T,T>: {ty:?}");
        };
        assert_eq!(args.len(), 2);
        for arg in args.iter() {
            assert!(
                matches!(arg, vlie_type_model::TypeArg::Invariant(ty) if matches!(ty.kind(db), TypeKind::Applied { base, .. } if base.fqn(db).class_path.last().is_some_and(|name| name.as_str() == "T"))),
                "the file's T must be a classifier: {arg:?}"
            );
        }
        checked = true;
    }
    assert!(checked, "read must be analyzed");
    let diags = type_diagnostics(db, sf);
    assert!(
        diags.is_empty(),
        "the nested class cannot capture Outer.T: {diags:?}"
    );
}

#[test]
fn body_class_array_creations_keep_inherited_member_component_types() {
    let (mut db, sf) = TestDb::single_java(
        r#"class Token {}
            class Parent<T> {
                class Cell { T item; }
            }
            class Use {
                Object make() {
                    return new Parent<Token>() {
                        Cell current;
                        Token read() {
                            Cell[] sized = new Cell[1];
                            Cell[] initialized = new Cell[] { current };
                            return initialized[0].item;
                        }
                    };
                }
            }"#,
    );
    db.seal_workspace();
    let db = db.db();
    let mut arrays = 0;
    for func in file_functions(db, sf) {
        let body = function_body(db, func);
        let inferred = inference(db, func);
        for (expr, ty) in inferred.expr_types.iter() {
            if !matches!(
                body.body.exprs[expr],
                vlie_hir_queries::Expr::ArrayNew { .. } | vlie_hir_queries::Expr::ArrayInit { .. }
            ) {
                continue;
            }
            let TypeKind::Array(component) = ty.kind(db) else {
                panic!("array has no array type: {ty:?}");
            };
            let TypeKind::Applied {
                outer: Some(outer), ..
            } = component.kind(db)
            else {
                panic!("array component lost its enclosing type: {component:?}");
            };
            let TypeKind::Applied { args, .. } = outer.kind(db) else {
                panic!("missing parameterized enclosing class: {outer:?}");
            };
            assert!(
                matches!(&args[..], [vlie_type_model::TypeArg::Invariant(arg)] if matches!(arg.kind(db), TypeKind::Applied { base, .. } if base.fqn(db).class_path.last().is_some_and(|name| name.as_str() == "Token"))),
                "wrong outer arguments: {args:?}"
            );
            arrays += 1;
        }
    }
    assert!(arrays >= 2, "both array creation shapes must be attributed");
}
