// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::support::{assert_kinds, run};
use vlie_analysis_declarations_java::checked::{
    CatchParameterTypeCheck, OverrideThrowsCheck, resolve_fqn,
};
use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_test_mocks::TestDb;

pub(crate) fn exception_db(source: &str) -> (TestDb, vlie_salsa::SourceFile) {
    let (mut db, file) = TestDb::single_java(source);
    for stub in [
        "package java.lang; public class Object {}",
        "package java.lang; public class Throwable {}",
        "package java.lang; public class Exception extends Throwable {}",
        "package java.lang; public class RuntimeException extends Exception {}",
        "package java.lang; public class Error extends Throwable {}",
        "package java.lang; public class InterruptedException extends Exception {}",
        "package java.lang; public interface AutoCloseable { void close() throws Exception; }",
    ] {
        db.add_java(stub);
    }
    db.seal_workspace();
    (db, file)
}

#[test]
fn catch_requires_throwable_and_skips_unresolved_alternatives() {
    for (source, expected) in [
        (
            "class A { void f() { try {} catch (A e) {} } }",
            &[K::TypeMismatch][..],
        ),
        (
            "class A { void f() { try {} catch (Exception e) {} } }",
            &[][..],
        ),
        (
            "class A { void f() { try {} catch (Missing e) {} } }",
            &[][..],
        ),
        (
            "class A { void f() { try {} catch (A | Exception e) {} } }",
            &[K::TypeMismatch][..],
        ),
    ] {
        let (db, file) = exception_db(source);
        assert_kinds(&run(&db, file, CatchParameterTypeCheck), expected, source);
    }
    let (mut db, file) = TestDb::single_java("class A { void f() { try {} catch (A e) {} } }");
    db.seal_workspace();
    assert!(run(&db, file, CatchParameterTypeCheck).is_empty());
}

#[test]
fn override_throws_rejects_broader_checked_exception_only() {
    for (throws, expected) in [
        ("throws Exception", &[K::OverrideThrowsBroaderChecked][..]),
        ("throws InterruptedException", &[][..]),
        ("throws RuntimeException", &[][..]),
        ("throws Error", &[][..]),
        ("", &[][..]),
    ] {
        let source = format!(
            "class A {{ void f() throws InterruptedException {{}} }} class B extends A {{ void f() {throws} {{}} }}"
        );
        let (db, file) = exception_db(&source);
        assert_kinds(&run(&db, file, OverrideThrowsCheck), expected, &source);
    }
}

#[test]
fn qualified_exception_resolution_and_subtype_direction() {
    let source = "\
        class Base { void f() throws Exception {} } \
        class Same extends Base { void f() throws Exception {} } \
        class Sub extends Base { void f() throws InterruptedException {} } \
        class Super extends Base { void f() throws Throwable {} } \
        class Catcher { void g() { try {} catch (Throwable t) {} try {} catch (Exception e) {} try {} catch (Object o) {} } }";
    let (db, file) = exception_db(source);
    let cx = SemanticContext::new(db.db(), file);
    let throwable = resolve_fqn(&cx, &["java", "lang"], "Throwable").expect("source Throwable");
    let exception = resolve_fqn(&cx, &["java", "lang"], "Exception").expect("source Exception");
    assert_ne!(throwable, exception);
    assert_eq!(resolve_fqn(&cx, &["missing"], "Throwable"), None);

    let catches = run(&db, file, CatchParameterTypeCheck);
    assert_kinds(&catches, &[K::TypeMismatch], source);
    assert_eq!(catches[0].args[0], "Object");

    let overrides = run(&db, file, OverrideThrowsCheck);
    assert_kinds(&overrides, &[K::OverrideThrowsBroaderChecked], source);
    assert_eq!(overrides[0].args[0], "Throwable");
    assert!(usize::from(overrides[0].range.start()) > source.find("class Super").unwrap());
}

#[test]
fn catch_reports_each_nonthrowable_alternative_with_its_own_name_and_range() {
    let source =
        "class A {} class B {} class C { void f() { try {} catch (A | Exception | B e) {} } }";
    let (db, file) = exception_db(source);
    let found = run(&db, file, CatchParameterTypeCheck);
    assert_kinds(&found, &[K::TypeMismatch, K::TypeMismatch], source);
    for (diagnostic, name) in found.iter().zip(["A", "B"]) {
        assert_eq!(diagnostic.args[0], name);
        assert_eq!(diagnostic.args[1], "Throwable");
        assert_eq!(
            crate::support::diagnostic_text(source, diagnostic).trim(),
            name
        );
    }
}

#[test]
fn independently_overridden_methods_each_constrain_the_throws_clause() {
    let source = "interface Broad { void run() throws Exception; } interface Narrow { void run() throws InterruptedException; } class C implements Broad, Narrow { public void run() throws Exception {} }";
    let (db, file) = exception_db(source);
    let diagnostics = run(&db, file, OverrideThrowsCheck);
    assert_kinds(&diagnostics, &[K::OverrideThrowsBroaderChecked], source);
    assert_eq!(diagnostics[0].args[0], "Exception");
    let text = crate::support::diagnostic_text(source, &diagnostics[0]);
    assert_eq!(text.trim(), "public void run");
    assert!(usize::from(diagnostics[0].range.start()) > source.find("class C").unwrap());
}

#[test]
fn generic_override_distinguishes_erased_coverage_and_real_errors() {
    use crate::support::enable_lint;
    let source = "class Base { <E extends Exception> void run() throws E {} } class C extends Base { void run() throws Exception {} }";
    let (mut db, file) = exception_db(source);
    assert!(run(&db, file, OverrideThrowsCheck).is_empty());
    enable_lint(&mut db, "unchecked");
    let diagnostics = run(&db, file, OverrideThrowsCheck);
    assert_kinds(&diagnostics, &[K::UncheckedOverrideThrows], source);
    assert_eq!(diagnostics[0].args[0], "run");
    assert_eq!(diagnostics[0].args[1], "Exception");
    assert_eq!(
        crate::support::diagnostic_text(source, &diagnostics[0]).trim(),
        "run"
    );

    let source = "class Base { <E extends InterruptedException> void run() throws E {} } class C extends Base { void run() throws Exception {} }";
    db.set_file_text(file, source);
    assert_kinds(
        &run(&db, file, OverrideThrowsCheck),
        &[K::OverrideThrowsBroaderChecked],
        source,
    );
}

#[test]
fn override_contract_recomputes_after_editing_the_inherited_declaration() {
    let source = "class C extends Base { void call() throws Exception {} }";
    let (mut db, file) = exception_db(source);
    let (base, _) = db.add_java("class Base { void call() throws Exception {} }");
    db.seal_workspace();
    assert!(run(&db, file, OverrideThrowsCheck).is_empty());
    db.set_file_text(
        base,
        "class Base { void call() throws InterruptedException {} }",
    );
    let first = run(&db, file, OverrideThrowsCheck);
    assert_kinds(&first, &[K::OverrideThrowsBroaderChecked], source);
    db.set_file_text(
        base,
        "class Base { void call(int value) throws InterruptedException {} }",
    );
    assert!(run(&db, file, OverrideThrowsCheck).is_empty());
    db.set_file_text(
        base,
        "class Base { void call() throws InterruptedException {} }",
    );
    assert_eq!(run(&db, file, OverrideThrowsCheck), first);
}

#[test]
fn substituted_class_exception_parameter_constrains_override() {
    for (param, expected) in [
        ("Exception", &[][..]),
        (
            "InterruptedException",
            &[K::OverrideThrowsBroaderChecked][..],
        ),
    ] {
        let source = format!(
            "class Base<E extends Exception> {{ void run() throws E {{}} }} class C extends Base<{param}> {{ void run() throws Exception {{}} }}"
        );
        let (db, file) = exception_db(&source);
        assert_kinds(&run(&db, file, OverrideThrowsCheck), expected, &source);
    }
}

#[test]
fn catch_local_classes_use_their_lexically_declared_throwable_identity() {
    let source = "class A { void f() { class Local {} class LocalException extends Exception {} try {} catch (Local e) {} catch (LocalException e) {} } }";
    let (db, file) = exception_db(source);
    let found = run(&db, file, CatchParameterTypeCheck);
    assert_kinds(&found, &[K::TypeMismatch], source);
    assert_eq!(found[0].args[0], "Local");
    assert_eq!(crate::support::diagnostic_text(source, &found[0]), "Local");
}

#[test]
fn checked_override_uses_local_and_anonymous_method_declarations() {
    let source = "interface I { void run() throws InterruptedException; } class C { void f() { class Local implements I { public void run(int n) throws Exception {} public void run() throws Exception {} } I other = new I() { public void run() throws Exception {} }; } }";
    let (db, file) = exception_db(source);
    let found = run(&db, file, OverrideThrowsCheck);
    assert_kinds(&found, &[K::OverrideThrowsBroaderChecked; 2], source);
    assert_eq!(
        found
            .iter()
            .map(|d| crate::support::diagnostic_text(source, d).trim())
            .collect::<Vec<_>>(),
        ["public void run"; 2]
    );
    assert!(usize::from(found[0].range.start()) > source.find("run(int n)").unwrap());
    assert!(usize::from(found[1].range.start()) > source.find("new I()").unwrap());
}

#[test]
fn checked_override_of_enum_constant_body_uses_the_constant_class() {
    let source = "enum E { VALUE { void run() throws Exception {} }; abstract void run() throws InterruptedException; }";
    let (mut db, file) = exception_db(source);
    db.add_java("package java.lang; public abstract class Enum<E> {}");
    db.seal_workspace();
    let found = run(&db, file, OverrideThrowsCheck);
    assert_kinds(&found, &[K::OverrideThrowsBroaderChecked], source);
    assert_eq!(found[0].args[0], "Exception");
    assert_eq!(
        crate::support::diagnostic_text(source, &found[0]).trim(),
        "void run"
    );
}

#[test]
fn local_override_member_indexes_survive_field_insertion_and_method_order() {
    let source = "interface I { void run() throws InterruptedException; } class C { void f() { class Local implements I { int field; public void run(int n) throws Exception {} int other; public void run() throws Exception {} } } }";
    let (mut db, file) = exception_db(source);
    let initial = run(&db, file, OverrideThrowsCheck);
    assert_kinds(&initial, &[K::OverrideThrowsBroaderChecked], source);
    assert!(usize::from(initial[0].range.start()) > source.find("int other").unwrap());
    let corrected = source.replace(
        "public void run() throws Exception",
        "public void run() throws InterruptedException",
    );
    db.set_file_text(file, &corrected);
    assert!(run(&db, file, OverrideThrowsCheck).is_empty());
    db.set_file_text(file, source);
    assert_eq!(run(&db, file, OverrideThrowsCheck), initial);
}

#[test]
fn checked_override_revalidates_when_a_binary_generic_throws_clause_changes() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };

    let source =
        "class C extends p.Base<InterruptedException> { public void run() throws Exception {} }";
    let (mut db, file) = exception_db(source);
    for (signature, expected) in [
        (Some("()V^TE;"), &[K::OverrideThrowsBroaderChecked][..]),
        (Some("()V^Ljava/lang/Exception;"), &[][..]),
        (Some("()V^TE;"), &[K::OverrideThrowsBroaderChecked][..]),
    ] {
        let bytes = class_file_bytes(&ClassFileSpec {
            internal_name: "p/Base",
            signature: Some("<E:Ljava/lang/Exception;>Ljava/lang/Object;"),
            methods: &[ClassMemberSpec {
                name: "run",
                descriptor: "()V",
                signature,
                ..Default::default()
            }],
            ..Default::default()
        });
        install_class_archive(&mut db, "override-throws-edit", &[("p/Base.class", &bytes)]);
        assert_kinds(&run(&db, file, OverrideThrowsCheck), expected, source);
    }
}

#[test]
fn catch_parameter_check_revalidates_when_a_source_type_becomes_throwable() {
    let source = "class C { void f() { try {} catch (Custom e) {} } }";
    let (mut db, file) = exception_db(source);
    let (custom, _) = db.add_java("class Custom {}");
    db.seal_workspace();
    let initial = run(&db, file, CatchParameterTypeCheck);
    assert_kinds(&initial, &[K::TypeMismatch], source);
    assert_eq!(
        crate::support::diagnostic_text(source, &initial[0]),
        "Custom"
    );
    db.set_file_text(custom, "class Custom extends Exception {}");
    assert!(run(&db, file, CatchParameterTypeCheck).is_empty());
    db.set_file_text(custom, "class Custom {}");
    assert_eq!(run(&db, file, CatchParameterTypeCheck), initial);
}

#[test]
fn override_throws_ignores_static_private_and_non_overriding_methods() {
    let source = "\
        class Base { \
            static void stat() throws InterruptedException {} \
            private void secret() throws InterruptedException {} \
            void overloaded(int x) throws InterruptedException {} \
        } \
        class Sub extends Base { \
            static void stat() throws Exception {} \
            void secret() throws Exception {} \
            void overloaded(long x) throws Exception {} \
            void fresh() throws Exception { new Base(); } \
        }";
    let (db, file) = exception_db(source);
    assert!(run(&db, file, OverrideThrowsCheck).is_empty(), "{source}");
}

#[test]
fn generic_method_override_preserves_own_type_variable_and_skips_unresolved_throws() {
    let source = "\
        class Base { \
            <E extends Exception> void exact() throws E {} \
            void narrow() throws InterruptedException {} \
            <E extends Exception> void erased() throws E {} \
            void second() throws InterruptedException {} \
        } \
        class Sub extends Base { \
            <F extends Exception> void exact() throws F {} \
            <R extends RuntimeException> void narrow() throws R, Missing {} \
            void erased() throws InterruptedException {} \
            void second() throws Exception {} \
        }";
    let (mut db, file) = exception_db(source);
    let found = run(&db, file, OverrideThrowsCheck);
    assert_kinds(&found, &[K::OverrideThrowsBroaderChecked], source);
    assert_eq!(found[0].args[0], "Exception");
    assert!(usize::from(found[0].range.start()) > source.find("class Sub").unwrap());

    let enabled = vlie_salsa::DiagnosticsConfig::new(
        db.db(),
        Default::default(),
        Default::default(),
        [(
            K::UncheckedOverrideThrows.code().to_owned(),
            vlie_diagnostics::Severity::Warning,
        )]
        .into_iter()
        .collect(),
        Default::default(),
        true,
        None,
        None,
    );
    db.db_mut().set_diagnostics_config(enabled);
    assert_kinds(
        &run(&db, file, OverrideThrowsCheck),
        &[K::UncheckedOverrideThrows, K::OverrideThrowsBroaderChecked],
        source,
    );
    let default_cfg = vlie_salsa::DiagnosticsConfig::new(
        db.db(),
        Default::default(),
        Default::default(),
        Default::default(),
        Default::default(),
        true,
        None,
        None,
    );
    db.db_mut().set_diagnostics_config(default_cfg);
    assert_eq!(run(&db, file, OverrideThrowsCheck), found);
}

#[test]
fn catch_parameter_handles_qualified_types_and_missing_runtime_hierarchy() {
    let source = "\
        class Outer { static class NotThrowable {} static class BadEx extends Throwable {} } \
        class Use { void f() { try {} catch (Outer.NotThrowable | Outer.BadEx e) {} try {} catch () {} } }";
    let (mut db, file) = TestDb::single_java(source);
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class Throwable {}");
    db.seal_workspace();
    let found = run(&db, file, CatchParameterTypeCheck);
    assert_kinds(&found, &[K::TypeMismatch], source);
    assert_eq!(found[0].args[0], "NotThrowable");

    let override_src = "class A { void f() {} } class B extends A { void f() throws Throwable {} }";
    let (file2, _) = db.add_java(override_src);
    db.seal_workspace();
    let ov = run(&db, file2, OverrideThrowsCheck);
    assert_kinds(&ov, &[K::OverrideThrowsBroaderChecked], override_src);
}
