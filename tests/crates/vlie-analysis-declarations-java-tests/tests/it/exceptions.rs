// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::checked::exception_db;
use crate::support::{assert_kinds, enable_lint, run};
use vlie_analysis_declarations_java::exceptions::{ExceptionOrderCheck, InterruptibleCloseCheck};
use vlie_diagnostics::DiagnosticKind as K;

#[test]
fn catch_dominance_uses_only_preceding_clauses() {
    for (clauses, expected) in [
        (
            "catch (Exception e) {} catch (InterruptedException e) {}",
            &[K::ExceptionAlreadyCaught][..],
        ),
        (
            "catch (InterruptedException e) {} catch (Exception e) {}",
            &[][..],
        ),
        (
            "catch (Exception e) {} catch (Exception e) {}",
            &[K::ExceptionAlreadyCaught][..],
        ),
        ("catch (Exception | InterruptedException e) {}", &[][..]),
        ("catch (Missing e) {} catch (Exception e) {}", &[][..]),
        (
            "catch (Exception e) {} catch (InterruptedException | Error e) {}",
            &[K::ExceptionAlreadyCaught][..],
        ),
    ] {
        let source = format!("class A {{ void f() {{ try {{}} {clauses} }} }}");
        let (db, file) = exception_db(&source);
        assert_kinds(&run(&db, file, ExceptionOrderCheck), expected, &source);
    }
}

#[test]
fn close_interrupt_lint_requires_the_option_and_an_interruptible_method() {
    for (throws, warned) in [
        ("throws InterruptedException", true),
        ("throws Exception", true),
        ("throws RuntimeException", false),
        ("", false),
    ] {
        let source =
            format!("class A implements AutoCloseable {{ public void close() {throws} {{}} }}");
        let (mut db, file) = exception_db(&source);
        assert!(run(&db, file, InterruptibleCloseCheck).is_empty());
        enable_lint(&mut db, "try");
        let expected = if warned {
            &[K::TryResourceCloseMayBeInterrupted][..]
        } else {
            &[][..]
        };
        assert_kinds(&run(&db, file, InterruptibleCloseCheck), expected, &source);
    }
}

#[test]
fn catch_order_ranges_distinguish_single_clause_and_alternatives() {
    let source = "class A { void f() { try {} catch (Throwable ex) {} catch (Exception ex) {} catch (InterruptedException | Error ex) {} } }";
    let (db, file) = exception_db(source);
    let found = run(&db, file, ExceptionOrderCheck);
    assert_kinds(&found, &[K::ExceptionAlreadyCaught; 3], source);
    for (diagnostic, name) in found
        .iter()
        .zip(["Exception", "InterruptedException", "Error"])
    {
        assert_eq!(diagnostic.args[0], name);
    }
    let selected: Vec<_> = found
        .iter()
        .map(|d| crate::support::diagnostic_text(source, d).trim())
        .collect();
    assert!(
        selected[0].starts_with("catch (Exception ex)"),
        "{selected:?}"
    );
    assert_eq!(&selected[1..], ["InterruptedException", "Error"]);
}

#[test]
fn close_interrupt_lint_follows_base_and_own_method_declarations() {
    let source = "class A implements AutoCloseable { public void close() throws Exception {} } class B extends A {} class C extends A { public void close() {} } class D { void close() throws Exception {} } class E extends A { void close(int x) {} }";
    let (mut db, file) = exception_db(source);
    enable_lint(&mut db, "try");
    let found = run(&db, file, InterruptibleCloseCheck);
    assert_kinds(&found, &[K::TryResourceCloseMayBeInterrupted; 3], source);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["A", "B", "E"]
    );
    for diagnostic in found.iter() {
        assert_eq!(
            crate::support::diagnostic_text(source, diagnostic).trim(),
            "class"
        );
    }
}

#[test]
fn close_interrupt_lint_visits_anonymous_creations_but_skips_unresolved_bases() {
    let source = "class C { Object a = new AutoCloseable() { public void close() throws Exception {} }; Object b = new AutoCloseable() { public void close() {} }; Object c = new Missing() {}; }";
    let (mut db, file) = exception_db(source);
    enable_lint(&mut db, "try");
    let found = run(&db, file, InterruptibleCloseCheck);
    assert_kinds(&found, &[K::TryResourceCloseMayBeInterrupted], source);
    assert_eq!(found[0].args[0], "anonymous AutoCloseable");
    assert_eq!(crate::support::diagnostic_text(source, &found[0]), "{");
}

#[test]
fn close_intersections_consider_most_specific_method_and_actual_bound_count() {
    let source = "interface Narrow extends AutoCloseable { void close(); } class Plain { public void close() {} } class C<T extends Object & AutoCloseable, U extends AutoCloseable & Narrow, V extends AutoCloseable, W extends Plain & AutoCloseable> { Object value = (Object & AutoCloseable) null; }";
    let (mut db, file) = exception_db(source);
    crate::support::set_release(&mut db, vlie_core::JavaVersion(25));
    enable_lint(&mut db, "try");
    let found = run(&db, file, InterruptibleCloseCheck);
    assert_kinds(&found, &[K::TryResourceCloseMayBeInterrupted; 2], source);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["java.lang.Object&java.lang.AutoCloseable"; 2]
    );
    assert_eq!(
        crate::support::diagnostic_text(source, &found[0]).trim(),
        "T"
    );
    assert_eq!(
        crate::support::diagnostic_text(source, &found[1]).trim(),
        "("
    );
}

#[test]
fn close_interrupt_lint_revalidates_inherited_clause_after_input_edit() {
    let source = "class C extends A {}";
    let (mut db, file) = exception_db(source);
    let (parent, _) =
        db.add_java("class A implements AutoCloseable { public void close() throws Exception {} }");
    db.seal_workspace();
    enable_lint(&mut db, "try");
    assert_kinds(
        &run(&db, file, InterruptibleCloseCheck),
        &[K::TryResourceCloseMayBeInterrupted],
        source,
    );
    db.set_file_text(
        parent,
        "class A implements AutoCloseable { public void close() {} }",
    );
    assert!(run(&db, file, InterruptibleCloseCheck).is_empty());
    db.set_file_text(
        parent,
        "class A implements AutoCloseable { public void close() throws InterruptedException {} }",
    );
    assert_kinds(
        &run(&db, file, InterruptibleCloseCheck),
        &[K::TryResourceCloseMayBeInterrupted],
        source,
    );
}

#[test]
fn catch_dominance_resolves_body_local_exception_classes() {
    let source = "class A { void f() { class Base extends Exception {} class Child extends Base {} try {} catch (Base e) {} catch (Child e) {} } }";
    let (db, file) = exception_db(source);
    let found = run(&db, file, ExceptionOrderCheck);
    assert_kinds(&found, &[K::ExceptionAlreadyCaught], source);
    assert_eq!(found[0].args[0], "Child");
    assert!(
        crate::support::diagnostic_text(source, &found[0])
            .trim()
            .starts_with("catch (Child e)")
    );
}

#[test]
fn close_receiver_is_not_an_argument_and_local_anonymous_base_is_resolved() {
    let source = "class A implements AutoCloseable { public void close(A this) {} void f() { class Base implements AutoCloseable { public void close() throws Exception {} } Object resource = new Base() {}; } }";
    let (mut db, file) = exception_db(source);
    enable_lint(&mut db, "try");
    let found = run(&db, file, InterruptibleCloseCheck);
    assert_kinds(&found, &[K::TryResourceCloseMayBeInterrupted; 2], source);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["Base", "anonymous Base"]
    );
}

#[test]
fn catch_order_revalidates_when_a_preceding_catch_changes_its_supertype() {
    let source = "class C { void f() { try {} catch (Base e) {} catch (Child e) {} } }";
    let (mut db, file) = exception_db(source);
    db.add_java("class Base extends Exception {}");
    let (child, _) = db.add_java("class Child extends Base {}");
    db.seal_workspace();
    assert_kinds(
        &run(&db, file, ExceptionOrderCheck),
        &[K::ExceptionAlreadyCaught],
        source,
    );
    db.set_file_text(child, "class Child extends Exception {}");
    assert!(run(&db, file, ExceptionOrderCheck).is_empty());
    db.set_file_text(child, "class Child extends Base {}");
    assert_kinds(
        &run(&db, file, ExceptionOrderCheck),
        &[K::ExceptionAlreadyCaught],
        source,
    );
}

#[test]
fn close_lint_reads_instantiated_inherited_throws_for_named_and_anonymous_classes() {
    let source = "class Resource<E extends Exception> implements AutoCloseable { public void close() throws E {} } class Interrupt extends Resource<InterruptedException> {} class Broad extends Resource<Exception> {} class Safe extends Resource<RuntimeException> {} class Use { Object a = new Resource<InterruptedException>() {}; Object b = new Resource<RuntimeException>() {}; }";
    let (mut db, file) = exception_db(source);
    enable_lint(&mut db, "try");
    let found = run(&db, file, InterruptibleCloseCheck);
    assert_kinds(&found, &[K::TryResourceCloseMayBeInterrupted; 3], source);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["Interrupt", "Broad", "anonymous Resource"]
    );
}

#[test]
fn close_lint_selects_effective_inherited_contract_independent_of_interface_order() {
    let source = "interface Narrow extends AutoCloseable { void close(); } interface Broad extends AutoCloseable { void close() throws Exception; } abstract class First implements AutoCloseable, Narrow {} abstract class Second implements Narrow, AutoCloseable {} abstract class Third implements Broad, Narrow {} abstract class Fourth implements Narrow, Broad {} abstract class Plain implements AutoCloseable {} abstract class Warn implements Broad {}";
    let (mut db, file) = exception_db(source);
    enable_lint(&mut db, "try");
    let found = run(&db, file, InterruptibleCloseCheck);
    assert_kinds(&found, &[K::TryResourceCloseMayBeInterrupted; 2], source);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["Broad", "Warn"]
    );
}

#[test]
fn close_lint_revalidates_substituted_exception_type_when_superclass_changes() {
    let source = "class Child extends Parent {}";
    let (mut db, file) = exception_db(source);
    db.add_java("class Resource<E extends Exception> implements AutoCloseable { public void close() throws E {} }");
    let (parent, _) = db.add_java("class Parent extends Resource<InterruptedException> {}");
    db.seal_workspace();
    enable_lint(&mut db, "try");
    let found = run(&db, file, InterruptibleCloseCheck);
    assert_kinds(&found, &[K::TryResourceCloseMayBeInterrupted], source);
    db.set_file_text(parent, "class Parent extends Resource<RuntimeException> {}");
    assert!(run(&db, file, InterruptibleCloseCheck).is_empty());
    db.set_file_text(
        parent,
        "class Parent extends Resource<InterruptedException> {}",
    );
    assert_eq!(run(&db, file, InterruptibleCloseCheck), found);
}

#[test]
fn close_lint_applies_compiler_version_and_generic_intersection_member_types() {
    let source = "interface Generic<E extends Exception> extends AutoCloseable { void close() throws E; } class C<T extends Object & Generic<InterruptedException>, U extends Object & Generic<RuntimeException>, V extends Object & AutoCloseable> {}";
    let (mut db, file) = exception_db(source);
    enable_lint(&mut db, "try");
    let found = run(&db, file, InterruptibleCloseCheck);
    assert_kinds(&found, &[K::TryResourceCloseMayBeInterrupted], source);
    assert_eq!(
        crate::support::diagnostic_text(source, &found[0]).trim(),
        "T"
    );
    crate::support::set_release(&mut db, vlie_core::JavaVersion(25));
    let found = run(&db, file, InterruptibleCloseCheck);
    assert_kinds(&found, &[K::TryResourceCloseMayBeInterrupted; 2], source);
    assert_eq!(
        crate::support::diagnostic_text(source, &found[1]).trim(),
        "V"
    );
}

#[test]
fn close_lint_uses_binary_generic_signature_as_member_of_source_class() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };
    let source = "class Interrupt extends p.Resource<InterruptedException> {} class Safe extends p.Resource<RuntimeException> {}";
    let (mut db, file) = exception_db(source);
    let bytes = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Resource",
        signature: Some("<E:Ljava/lang/Exception;>Ljava/lang/Object;Ljava/lang/AutoCloseable;"),
        interfaces: &["java/lang/AutoCloseable"],
        methods: &[ClassMemberSpec {
            name: "close",
            descriptor: "()V",
            signature: Some("()V^TE;"),
            ..Default::default()
        }],
        ..Default::default()
    });
    install_class_archive(&mut db, "generic-close", &[("p/Resource.class", &bytes)]);
    enable_lint(&mut db, "try");
    let found = run(&db, file, InterruptibleCloseCheck);
    assert_kinds(&found, &[K::TryResourceCloseMayBeInterrupted], source);
    assert_eq!(found[0].args[0], "Interrupt");
}

#[test]
fn close_intersections_apply_raw_erasure_and_transitive_generic_bound_substitutions() {
    let source = "interface Generic<E extends Exception> extends AutoCloseable { void close() throws E; } interface Narrow<X extends Exception> extends Generic<X> {} class C<T extends Object & Generic, U extends Object & Narrow<InterruptedException>, V extends Object & Narrow<RuntimeException>> {}";
    let (mut db, file) = exception_db(source);
    enable_lint(&mut db, "try");
    let found = run(&db, file, InterruptibleCloseCheck);
    assert_kinds(&found, &[K::TryResourceCloseMayBeInterrupted; 2], source);
    assert_eq!(
        found
            .iter()
            .map(|d| crate::support::diagnostic_text(source, d).trim())
            .collect::<Vec<_>>(),
        ["T", "U"]
    );
}

#[test]
fn close_interrupt_lint_revalidates_when_a_binary_throws_signature_changes() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };
    let source = "class C extends p.Resource {}";
    let (mut db, file) = exception_db(source);
    enable_lint(&mut db, "try");
    for (signature, expected) in [
        (
            "()V^Ljava/lang/InterruptedException;",
            &[K::TryResourceCloseMayBeInterrupted][..],
        ),
        ("()V^Ljava/lang/RuntimeException;", &[][..]),
        (
            "()V^Ljava/lang/Exception;",
            &[K::TryResourceCloseMayBeInterrupted][..],
        ),
    ] {
        let bytes = class_file_bytes(&ClassFileSpec {
            internal_name: "p/Resource",
            interfaces: &["java/lang/AutoCloseable"],
            methods: &[ClassMemberSpec {
                name: "close",
                descriptor: "()V",
                signature: Some(signature),
                ..Default::default()
            }],
            ..Default::default()
        });
        install_class_archive(
            &mut db,
            "close-signature-edit",
            &[("p/Resource.class", &bytes)],
        );
        assert_kinds(&run(&db, file, InterruptibleCloseCheck), expected, source);
    }
}

#[test]
fn close_lint_exempts_autocloseable_itself_and_positions_modern_direct_close() {
    let auto_src =
        "package java.lang; public interface AutoCloseable { void close() throws Exception; }";
    let (mut db, auto_file) = vlie_test_mocks::TestDb::single_java(auto_src);
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class Throwable {}");
    db.add_java("package java.lang; public class Exception extends Throwable {}");
    db.add_java("package java.lang; public class InterruptedException extends Exception {}");
    let forms_src = "\
        class Direct implements AutoCloseable { public void close() throws InterruptedException {} } \
        interface SubClose extends AutoCloseable { void close() throws InterruptedException; } \
        enum EnumClose implements AutoCloseable { ONE; public void close() throws InterruptedException {} } \
        record RecClose() implements AutoCloseable { public void close() throws InterruptedException {} }";
    let (forms_file, _) = db.add_java(forms_src);
    db.seal_workspace();
    enable_lint(&mut db, "try");

    assert!(run(&db, auto_file, InterruptibleCloseCheck).is_empty());

    let modern = run(&db, forms_file, InterruptibleCloseCheck);
    assert_kinds(
        &modern,
        &[K::TryResourceCloseMayBeInterrupted; 4],
        forms_src,
    );
    assert_eq!(
        modern
            .iter()
            .map(|d| d.args[0].as_str())
            .collect::<Vec<_>>(),
        ["Direct", "SubClose", "EnumClose", "RecClose"]
    );
    let reported_offset = usize::from(modern[0].reported_at());
    assert!(forms_src[reported_offset..].starts_with("close()"));

    crate::support::set_release(&mut db, vlie_core::JavaVersion(25));
    let legacy = run(&db, forms_file, InterruptibleCloseCheck);
    assert_kinds(
        &legacy,
        &[K::TryResourceCloseMayBeInterrupted; 4],
        forms_src,
    );
    assert!(
        legacy[0]
            .context
            .as_ref()
            .and_then(|c| c.reported_at)
            .is_none()
    );
}

#[test]
fn close_intersection_casts_and_wildcard_generic_bounds_handle_modern_compiler_rules() {
    let source = "\
        class C< \
            A extends Object & Generic<? extends InterruptedException>, \
            B extends Object & Missing, \
            D extends NonClose & InterruptClose \
        > { \
            Object castWarn = (Object & InterruptClose) null; \
            Object castPlain = (Object) null; \
        }";
    let (mut db, file) = vlie_test_mocks::TestDb::single_java(source);
    for stub in [
        "package java.lang; public class Object {}",
        "package java.lang; public class Throwable {}",
        "package java.lang; public class Exception extends Throwable {}",
        "package java.lang; public class RuntimeException extends Exception {}",
        "package java.lang; public class Error extends Throwable {}",
        "package java.lang; public class InterruptedException extends Exception {}",
        "package java.lang; public interface AutoCloseable { void close() throws Exception; }",
        "public interface InterruptClose extends AutoCloseable { void close() throws InterruptedException; }",
        "public interface Generic<E extends Exception> extends AutoCloseable { void close() throws E; }",
        "public class NonClose { public void close() throws InterruptedException {} }",
    ] {
        db.add_java(stub);
    }
    db.seal_workspace();
    enable_lint(&mut db, "try");
    let found = run(&db, file, InterruptibleCloseCheck);
    assert_kinds(&found, &[K::TryResourceCloseMayBeInterrupted], source);
    assert_eq!(found[0].args[0], "java.lang.Object&InterruptClose");
    assert_eq!(crate::support::diagnostic_text(source, &found[0]), "(");
}

#[test]
fn catch_dominance_handles_multi_catch_self_independence_and_disabled_check() {
    let source = "\
        class SubRuntime extends RuntimeException {} \
        class C { \
            void f() { \
                try {} \
                catch (InterruptedException | RuntimeException e) {} \
                catch (SubRuntime e) {} \
                try {} catch () {} \
            } \
        }";
    let (db, file) = exception_db(source);
    let found = run(&db, file, ExceptionOrderCheck);
    assert_kinds(&found, &[K::ExceptionAlreadyCaught], source);
    assert_eq!(found[0].args[0], "SubRuntime");
}
