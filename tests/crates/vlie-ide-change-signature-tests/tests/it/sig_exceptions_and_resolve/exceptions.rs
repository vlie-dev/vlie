// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests for `signature/exceptions.rs`: checked vs unchecked
//! exceptions, `throws` additions/removals/reordering/narrowing/widening,
//! caller `try-catch` and enclosing `throws` checks, body throw checks,
//! try-with-resources, initializers, lambdas, method references, and Kotlin
//! interoperability.

use vlie_ide_change_signature::refactor_signature::{ChangeSignatureOptions, OPT_THROWS};
use vlie_ide_edit::code_action_api::Refusal;
use vlie_ide_edit::transaction::TransactionError;

use super::{apply_answers, apply_options, assert_changes, assert_refuses};

#[test]
fn add_checked_exception_succeeds_with_no_callers_or_handled_callers() {
    let src = "\
import java.io.IOException;
class Service {
    void work() {}
}
class Callers {
    void exact(Service s) throws IOException { s.work(); }
    void wider(Service s) throws Exception { s.work(); }
    void caughtExact(Service s) {
        try { s.work(); } catch (IOException e) {}
    }
    void caughtMulti(Service s) {
        try { s.work(); } catch (IllegalStateException | IOException e) {}
    }
    void caughtGeneral(Service s) {
        try { s.work(); } catch (Throwable t) {}
    }
}";
    assert_changes(
        "Service.java",
        src,
        "work()",
        &[(OPT_THROWS, "IOException")],
        &["void work() throws IOException {}"],
    );
}

#[test]
fn add_checked_exception_refused_for_unhandled_caller_and_catch_or_finally_blocks() {
    let base = "import java.io.IOException;\nclass Service { void work() {} }\n";
    let cases = [
        "class C { void run(Service s) { s.work(); } }",
        "class C { void run(Service s) { try { } catch (RuntimeException e) { s.work(); } } }",
        "class C { void run(Service s) { try { } finally { s.work(); } } }",
        "class C { void run(Service s) { try { throw new IOException(); } catch (IOException e) { s.work(); } } }",
        "class C { static Service S = new Service(); static { S.work(); } }",
        "class C { static int X = init(); static int init() { new Service().work(); return 1; } }",
    ];
    for caller in cases {
        let src = format!("{base}{caller}");
        let err = apply_answers(
            "Service.java",
            &src,
            "work()",
            &[(OPT_THROWS, "IOException")],
        )
        .unwrap_err();
        assert_eq!(
            err,
            TransactionError::Refused(Refusal::UnhandledException("IOException".into())),
            "caller must be refused: {caller}"
        );
    }
}

#[test]
fn add_checked_exception_in_instance_field_and_initializer_requires_all_non_this_ctors() {
    let ok_src = "\
import java.io.IOException;
class Service {
    int compute() { return 1; }
}
class Holder {
    int value = new Service().compute();
    { new Service().compute(); }
    Holder() throws IOException {}
    Holder(int a) throws Exception {}
    Holder(String s) throws IOException { this(); }
}";
    assert_changes(
        "Service.java",
        ok_src,
        "compute()",
        &[(OPT_THROWS, "IOException")],
        &["int compute() throws IOException { return 1; }"],
    );

    let missing_one_ctor = "\
import java.io.IOException;
class Service { int compute() { return 1; } }
class Holder {
    int value = new Service().compute();
    Holder() throws IOException {}
    Holder(int a) {}
}";
    assert_refuses(
        "Service.java",
        missing_one_ctor,
        "compute()",
        &[(OPT_THROWS, "IOException")],
        "IOException",
    );

    let default_ctor_only = "\
import java.io.IOException;
class Service { int compute() { return 1; } }
class Holder {
    int value = new Service().compute();
}";
    assert_refuses(
        "Service.java",
        default_ctor_only,
        "compute()",
        &[(OPT_THROWS, "IOException")],
        "IOException",
    );
}

#[test]
fn add_checked_exception_in_anonymous_class_initializer_delegates_to_enclosing_creation() {
    let handled = "\
import java.io.IOException;
class Service { int compute() { return 1; } }
class Caller {
    Object make(Service s) throws IOException {
        return new Object() {
            int x = s.compute();
            { s.compute(); }
        };
    }
    Object makeCaught(Service s) {
        try {
            return new Object() { int x = s.compute(); };
        } catch (IOException e) {
            return null;
        }
    }
}";
    assert_changes(
        "Service.java",
        handled,
        "compute()",
        &[(OPT_THROWS, "IOException")],
        &["int compute() throws IOException { return 1; }"],
    );

    let unhandled = "\
import java.io.IOException;
class Service { int compute() { return 1; } }
class Caller {
    Object make(Service s) {
        return new Object() { int x = s.compute(); };
    }
}";
    assert_refuses(
        "Service.java",
        unhandled,
        "compute()",
        &[(OPT_THROWS, "IOException")],
        "IOException",
    );
}

#[test]
fn add_unchecked_exceptions_bypass_caller_and_lambda_checks() {
    let src = "\
class CustomRuntime extends RuntimeException {}
class Service {
    void run() {}
}
class Callers {
    static { new Service().run(); }
    void plain(Service s) { s.run(); }
    Runnable lam(Service s) { return () -> s.run(); }
    Runnable mref(Service s) { return s::run; }
}";
    for unchecked in [
        "RuntimeException",
        "IllegalArgumentException",
        "Error",
        "AssertionError",
        "CustomRuntime",
    ] {
        assert_changes(
            "Service.java",
            src,
            "run()",
            &[(OPT_THROWS, unchecked)],
            &[&format!("void run() throws {unchecked} {{}}")],
        );
    }
}

#[test]
fn remove_checked_exception_succeeds_when_body_does_not_throw_or_catches_or_recurses() {
    let src = "\
import java.io.IOException;
class Service {
    void noop() throws IOException {}
    void caught() throws IOException {
        try {
            throw new IOException();
        } catch (IOException e) {
        }
    }
    void recursive(int n) throws IOException {
        if (n > 0) {
            recursive(n - 1);
        }
    }
    void throwsUnchecked() throws IOException {
        throw new IllegalStateException();
    }
}";
    assert_changes(
        "Service.java",
        src,
        "noop()",
        &[(OPT_THROWS, "")],
        &["void noop() {}"],
    );
    assert_changes(
        "Service.java",
        src,
        "caught()",
        &[(OPT_THROWS, "")],
        &["void caught() {"],
    );
    assert_changes(
        "Service.java",
        src,
        "recursive(int n)",
        &[(OPT_THROWS, "")],
        &["void recursive(int n) {"],
    );
    assert_changes(
        "Service.java",
        src,
        "throwsUnchecked()",
        &[(OPT_THROWS, "")],
        &["void throwsUnchecked() {"],
    );
}

#[test]
fn remove_checked_exception_refused_when_body_throws_directly_or_via_call_or_new() {
    let direct = "\
import java.io.IOException;
class Service {
    void f() throws IOException {
        throw new IOException();
    }
}";
    assert_refuses(
        "Service.java",
        direct,
        "f()",
        &[(OPT_THROWS, "")],
        "the body throws",
    );

    let via_call = "\
import java.io.IOException;
class Service {
    void helper() throws IOException {}
    void f() throws IOException {
        helper();
    }
}";
    assert_refuses(
        "Service.java",
        via_call,
        "f()",
        &[(OPT_THROWS, "")],
        "the body throws",
    );

    let via_new = "\
import java.io.FileReader;
import java.io.IOException;
class Service {
    void f() throws IOException {
        new FileReader(\"a\");
    }
}";
    assert_refuses(
        "Service.java",
        via_new,
        "f()",
        &[(OPT_THROWS, "")],
        "FileNotFoundException",
    );
}

#[test]
fn remove_checked_exception_refused_when_try_with_resources_close_throws() {
    let src = "\
import java.io.IOException;
class Res implements AutoCloseable {
    @Override
    public void close() throws IOException {}
}
class Service {
    void f() throws IOException {
        try (Res r = new Res()) {
        }
    }
}";
    assert_refuses(
        "Service.java",
        src,
        "f()",
        &[(OPT_THROWS, "")],
        "the body throws the checked exception `IOException`",
    );

    let caught_close = "\
import java.io.IOException;
class Res implements AutoCloseable {
    @Override
    public void close() throws IOException {}
}
class Service {
    void f() throws IOException {
        try (Res r = new Res()) {
        } catch (IOException e) {
        }
    }
}";
    assert_changes(
        "Service.java",
        caught_close,
        "f()",
        &[(OPT_THROWS, "")],
        &["void f() {"],
    );
}

#[test]
fn remove_checked_exception_refused_when_anonymous_class_initializer_in_body_throws() {
    let src = "\
import java.io.IOException;
class Service {
    Object f() throws IOException {
        return new Object() {
            {
                if (true) {
                    throw new IOException();
                }
            }
        };
    }
}";
    assert_refuses(
        "Service.java",
        src,
        "f()",
        &[(OPT_THROWS, "")],
        "the body throws",
    );
}

#[test]
fn remove_checked_exception_ignores_exception_thrown_inside_nested_lambda() {
    let src = "\
import java.io.IOException;
interface IoTask {
    void run() throws IOException;
}
class Service {
    IoTask f() throws IOException {
        return () -> {
            throw new IOException();
        };
    }
}";
    assert_changes(
        "Service.java",
        src,
        "f()",
        &[(OPT_THROWS, "")],
        &["IoTask f() {"],
    );
}

#[test]
fn narrowing_and_widening_throws_rules_across_bodies_and_callers() {
    let narrow_ok = "\
import java.io.FileNotFoundException;
import java.io.IOException;
class Service {
    void read() throws IOException {
        throw new FileNotFoundException();
    }
}
class Caller {
    void run(Service s) {
        try { s.read(); } catch (IOException e) {}
    }
}";
    assert_changes(
        "Service.java",
        narrow_ok,
        "read()",
        &[(OPT_THROWS, "FileNotFoundException")],
        &["void read() throws FileNotFoundException {"],
    );

    let narrow_refused = "\
import java.io.FileNotFoundException;
import java.io.IOException;
class Service {
    void read() throws IOException {
        throw new IOException();
    }
}";
    assert_refuses(
        "Service.java",
        narrow_refused,
        "read()",
        &[(OPT_THROWS, "FileNotFoundException")],
        "the body throws the checked exception `IOException`",
    );

    let widen_refused = "\
import java.io.FileNotFoundException;
import java.io.IOException;
class Service {
    void read() throws FileNotFoundException {}
}
class Caller {
    void run(Service s) {
        try { s.read(); } catch (FileNotFoundException e) {}
    }
}";
    assert_refuses(
        "Service.java",
        widen_refused,
        "read()",
        &[(OPT_THROWS, "IOException")],
        "IOException",
    );

    let widen_ok = "\
import java.io.FileNotFoundException;
import java.io.IOException;
class Service {
    void read() throws FileNotFoundException {}
}
class Caller {
    void run(Service s) throws IOException {
        s.read();
    }
}";
    assert_changes(
        "Service.java",
        widen_ok,
        "read()",
        &[(OPT_THROWS, "IOException")],
        &["void read() throws IOException {}"],
    );
}

#[test]
fn reordering_throws_clause_updates_declaration_without_triggering_checked_errors() {
    let src = "\
import java.io.IOException;
import java.sql.SQLException;
class Service {
    void query() throws IOException, SQLException {
        if (System.nanoTime() == 0) throw new IOException();
        throw new SQLException();
    }
}
class Caller {
    void run(Service s) {
        try {
            s.query();
        } catch (IOException | SQLException e) {
        }
    }
}";
    assert_changes(
        "Service.java",
        src,
        "query()",
        &[(OPT_THROWS, "SQLException, IOException")],
        &["void query() throws SQLException, IOException {"],
    );
}

#[test]
fn override_family_throws_updates_all_members_and_checks_overrider_bodies() {
    let ok_src = "\
import java.io.IOException;
interface Api {
    void run() throws IOException;
    void other();
}
class Impl implements Api {
    @Override
    public void run() throws IOException {}
    @Override
    public void other() {}
}";
    assert_changes(
        "Api.java",
        ok_src,
        "run()",
        &[(OPT_THROWS, "")],
        &["void run();", "public void run() {}"],
    );

    let overrider_throws = "\
import java.io.IOException;
interface Api {
    void run() throws IOException;
    void other();
}
class Impl implements Api {
    @Override
    public void run() throws IOException {
        throw new IOException();
    }
    @Override
    public void other() {}
}";
    assert_refuses(
        "Api.java",
        overrider_throws,
        "run()",
        &[(OPT_THROWS, "")],
        "the body throws the checked exception `IOException`",
    );
}

#[test]
fn removing_throws_checks_caller_catch_reachability_and_allows_general_or_other_sources() {
    let unreachable = "\
import java.io.IOException;
class Service { void f() throws IOException {} }
class Caller {
    void run(Service s) {
        try { s.f(); } catch (IOException e) {}
    }
}";
    assert_refuses(
        "Service.java",
        unreachable,
        "f()",
        &[(OPT_THROWS, "")],
        "would catch nothing",
    );

    let general_exception = "\
import java.io.IOException;
class Service { void f() throws IOException {} }
class Caller {
    void run(Service s) {
        try { s.f(); } catch (Exception e) {}
    }
    void runThrowable(Service s) {
        try { s.f(); } catch (Throwable t) {}
    }
    void runRuntime(Service s) {
        try { s.f(); } catch (RuntimeException e) {}
    }
}";
    assert_changes(
        "Service.java",
        general_exception,
        "f()",
        &[(OPT_THROWS, "")],
        &["void f() {}"],
    );

    let other_source_in_try = "\
import java.io.IOException;
class Service {
    void f() throws IOException {}
    void other() throws IOException {}
}
class Caller {
    void run(Service s) {
        try {
            s.f();
            s.other();
        } catch (IOException e) {}
    }
}";
    assert_changes(
        "Service.java",
        other_source_in_try,
        "f()",
        &[(OPT_THROWS, "")],
        &["void f() {}"],
    );

    let call_in_finally = "\
import java.io.IOException;
class Service {
    void f() throws IOException {}
    void g() throws IOException {}
}
class Caller {
    void run(Service s) throws IOException {
        try {
            s.g();
        } catch (IOException e) {
        } finally {
            s.f();
        }
    }
}";
    assert_changes(
        "Service.java",
        call_in_finally,
        "f()",
        &[(OPT_THROWS, "")],
        &["void f() {}"],
    );
}

#[test]
fn kotlin_caller_and_kotlin_overrider_are_unaffected_by_java_checked_throws() {
    let kt_caller = "\
import java.io.IOException;
public class Service {
    public void ping() {}
}
// file: Caller.kt
fun callService(s: Service) {
    s.ping()
}";
    assert_changes(
        "Service.java",
        kt_caller,
        "ping()",
        &[(OPT_THROWS, "IOException")],
        &["public void ping() throws IOException {}", "s.ping()"],
    );

    let kt_catch_remove = "\
import java.io.IOException;
public class Service {
    public void ping() throws IOException {}
}
// file: Caller.kt
import java.io.IOException
fun callService(s: Service) {
    try {
        s.ping()
    } catch (e: IOException) {
    }
}";
    assert_changes(
        "Service.java",
        kt_catch_remove,
        "ping()",
        &[(OPT_THROWS, "")],
        &["public void ping() {}", "catch (e: IOException)"],
    );

    let kt_overrider = "\
import java.io.IOException;
public class Base {
    public void ping() {}
}
// file: Sub.kt
class Sub : Base() {
    override fun ping() {}
}";
    assert_changes(
        "Base.java",
        kt_overrider,
        "ping()",
        &[(OPT_THROWS, "IOException")],
        &[
            "public void ping() throws IOException {}",
            "override fun ping() {}",
        ],
    );
}

#[test]
fn record_canonical_constructor_and_accessor_refuse_adding_throws() {
    let src = "\
import java.io.IOException;
record Pair(int x) {
    Pair(int x) { this.x = x; }
    public int x() { return x; }
}";
    assert_refuses(
        "Pair.java",
        src,
        "Pair(int x) { this",
        &[(OPT_THROWS, "IOException")],
        "canonical constructor",
    );
    assert_refuses(
        "Pair.java",
        src,
        "x()",
        &[(OPT_THROWS, "IOException")],
        "accessor",
    );
}

#[test]
fn typed_options_replace_and_clear_throws_clause() {
    let src = "\
import java.io.IOException;
class Service {
    void f() throws IOException {}
}";
    let clear = ChangeSignatureOptions {
        throws: Some(Vec::new()),
        ..Default::default()
    };
    let cleared = apply_options("Service.java", src, "f()", &clear).unwrap();
    assert!(cleared.contains("void f() {}"), "{cleared}");

    let add_unchecked = ChangeSignatureOptions {
        throws: Some(vec!["IllegalArgumentException".into()]),
        ..Default::default()
    };
    let added = apply_options("Service.java", src, "f()", &add_unchecked).unwrap();
    assert!(
        added.contains("void f() throws IllegalArgumentException {}"),
        "{added}"
    );
}

#[test]
fn functional_interface_method_refuses_removing_checked_exception() {
    let src = "\
import java.io.IOException;
interface IoAction {
    void run() throws IOException;
}";
    let opts = ChangeSignatureOptions {
        throws: Some(Vec::new()),
        ..Default::default()
    };
    assert_eq!(
        apply_options("IoAction.java", src, "run()", &opts),
        Err(TransactionError::Refused(Refusal::Lambda))
    );
}
