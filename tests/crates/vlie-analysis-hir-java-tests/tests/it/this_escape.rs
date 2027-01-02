// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::checks::{OBJECT, enable, file_check, fixture};
use vlie_diagnostics::{Diagnostic, DiagnosticKind as K};

const CHECK: &str = "ThisEscapeCheck";
const SINK: &str = "package p; public class Sink { public static void take(Object o) {} }";

fn analyze(source: &str, stubs: &[&str]) -> Vec<Diagnostic> {
    let (mut db, file) = fixture(source, stubs);
    enable(&mut db, &[K::PossibleThisEscape]);
    let found = file_check(&db, file, CHECK);
    assert!(found.iter().all(|d| d.kind == K::PossibleThisEscape));
    found
}

#[test]
fn only_extensible_public_classes_and_accessible_constructors_start_analysis() {
    for (header, constructor, count) in [
        ("public class Subject", "public Subject", 1),
        ("public class Subject", "protected Subject", 1),
        ("public class Subject", "Subject", 0),
        ("public class Subject", "private Subject", 0),
        ("public final class Subject", "public Subject", 0),
        ("class Subject", "public Subject", 0),
    ] {
        let source = format!(
            "package p; {header} {{ {constructor}() {{ open(); }} public void open() {{}} }}"
        );
        assert_eq!(analyze(&source, &[OBJECT]).len(), count, "{source}");
    }
}

#[test]
fn a_private_call_is_followed_and_reports_the_escape_with_a_related_site() {
    let source = "package p; public class Subject { public Subject() { helper(); } private void helper() { open(); } protected void open() {} }";
    let found = analyze(source, &[OBJECT]);
    assert_eq!(found.len(), 1, "{found:?}");
    let related = &found[0].context.as_ref().expect("call chain").related;
    assert_eq!(related.len(), 1, "{found:?}");
    assert!(usize::from(found[0].range.start()) < usize::from(related[0].range.start()));
}

#[test]
fn field_and_instance_block_initializers_are_distinct_warning_units() {
    let source = "package p; public class Subject { int first = number(); { number(); } public Subject() {} public Subject(int n) {} public int number() { return 0; } }";
    let found = analyze(source, &[OBJECT]);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_ne!(found[0].range, found[1].range);
}

#[test]
fn array_references_and_return_values_propagate_escape_to_external_call() {
    let source = "package p; public class Subject { public Subject() { Sink.take(wrap()); } private Object[] wrap() { return new Object[] { this }; } }";
    let found = analyze(source, &[OBJECT, SINK]);
    assert_eq!(found.len(), 1, "{found:?}");
}

#[test]
fn a_deferred_lambda_leaks_only_if_invoked_or_passed_to_external_code() {
    let runnable = "package java.lang; public interface Runnable { void run(); }";
    let source = "package p; public class Subject { public Subject() { Runnable r = () -> open(); r.run(); } public Subject(int n) { Runnable r = () -> open(); } public Subject(boolean b) { Sink.take((Runnable) this::open); } public void open() {} }";
    let found = analyze(source, &[OBJECT, SINK, runnable]);
    assert_eq!(found.len(), 2, "{found:?}");
}

#[test]
fn final_and_private_methods_and_an_unrelated_receiver_do_not_escape() {
    let source = "package p; public class Subject { public Subject(Subject other) { fixed(); helper(); other.open(); } public final void fixed() {} private void helper() {} public void open() {} }";
    assert!(analyze(source, &[OBJECT]).is_empty());
}

#[test]
fn a_recursive_private_method_does_not_repeat_a_call_chain() {
    let source = "package p; public class Subject { public Subject() { helper(true); } private void helper(boolean b) { if (b) helper(false); else open(); } public void open() {} }";
    let found = analyze(source, &[OBJECT]);
    assert_eq!(found.len(), 1, "{found:?}");
}

#[test]
fn disabled_lint_does_not_analyze_a_constructor_that_would_escape() {
    let source =
        "package p; public class Subject { public Subject() { open(); } public void open() {} }";
    let (db, file) = fixture(source, &[OBJECT]);
    assert!(file_check(&db, file, CHECK).is_empty());
    assert_eq!(analyze(source, &[OBJECT]).len(), 1);
}

#[test]
fn local_aliases_propagate_before_the_escape_and_across_loop_iterations() {
    let source = "package p; public class Subject { public Subject(Object other) { Object alias = other; Sink.take(alias); alias = this; } public Subject(Object other, boolean b) { Object alias = other; if (b) alias = this; Sink.take(alias); } public Subject(Object other, int n) { Object alias = other; while (n-- > 0) { Sink.take(alias); alias = this; } } }";
    let found = analyze(source, &[OBJECT, SINK]);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(usize::from(found[0].range.start()) > source.find("boolean b").unwrap());
}

#[test]
fn creating_a_local_or_member_class_follows_its_constructor_but_unused_body_does_not_run() {
    let source = "package p; public class Subject { public Subject() { new Member(); } public Subject(int n) { class Local { Local() { open(); } } new Local(); } public Subject(boolean b) { class Local { Local() { open(); } } } class Member { Member() { Subject.this.open(); } } public void open() {} }";
    let found = analyze(source, &[OBJECT]);
    assert_eq!(found.len(), 2, "{found:?}");
}

#[test]
fn suppressed_constructor_does_not_silence_a_different_constructor() {
    let suppress = "package java.lang; public @interface SuppressWarnings { String[] value(); }";
    let source = "package p; public class Subject { @SuppressWarnings(\"this-escape\") public Subject() { open(); } public Subject(int n) { open(); } public void open() {} }";
    let found = analyze(source, &[OBJECT, crate::checks::STRING, suppress]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(usize::from(found[0].range.start()) > source.find("int n").unwrap());
}

#[test]
fn ternary_cast_and_assignment_values_follow_the_reference_evaluation_contract() {
    for (body, expected) in [
        ("Sink.take(flag ? null : this);", Some("?")),
        ("Sink.take(flag ? this : null);", Some("?")),
        ("Sink.take((Object) this);", Some("(Object) this")),
        ("Object alias = null; Sink.take(alias = this);", None),
        (
            "Object alias = this; alias = null; Sink.take(alias);",
            Some("alias"),
        ),
        ("Object alias = null; Sink.take(alias); alias = this;", None),
    ] {
        let source = format!(
            "package p; public class Subject {{ public Subject(boolean flag) {{ {body} }} }}"
        );
        let found = analyze(&source, &[OBJECT, SINK]);
        assert_eq!(
            found.len(),
            usize::from(expected.is_some()),
            "{body}: {found:?}"
        );
        if let Some(expected) = expected {
            assert_eq!(
                crate::checks::slices(&source, &found)[0].trim(),
                expected,
                "{body}"
            );
        }
    }
}

#[test]
fn branch_and_catch_traversals_are_ordered_without_erasing_aliases() {
    let exception = "package java.lang; public class RuntimeException {}";
    for (body, count) in [
        (
            "Object alias = null; if (flag) alias = this; else Sink.take(alias);",
            1,
        ),
        (
            "Object alias = null; if (flag) Sink.take(alias); else alias = this;",
            0,
        ),
        (
            "Object alias = null; try { alias = this; } catch (RuntimeException e) { Sink.take(alias); }",
            1,
        ),
        (
            "Object alias = null; try { Sink.take(alias); } catch (RuntimeException e) { alias = this; }",
            0,
        ),
        (
            "Object alias = null; try { alias = this; } finally { Sink.take(alias); }",
            1,
        ),
    ] {
        let source = format!(
            "package p; public class Subject {{ public Subject(boolean flag) {{ {body} }} }}"
        );
        let found = analyze(&source, &[OBJECT, SINK, exception]);
        assert_eq!(found.len(), count, "{body}: {found:?}");
    }
}

#[test]
fn array_reads_and_enhanced_for_propagate_references_but_simple_array_operations_do_not() {
    for (body, count) in [
        ("Object[] a = { this }; Sink.take(a);", 1),
        ("Subject[] a = new Subject[] { this }; a[0].open();", 1),
        (
            "Subject[] a = { this }; for (Subject value : a) { value.open(); }",
            1,
        ),
        ("Object[][] a = {{ this }}; Sink.take(a[0][0]);", 1),
        ("Object[] a = { this }; a.clone();", 1),
        ("Object[] a = { this }; int length = a.length;", 0),
        ("Object[] a = { null }; Sink.take(a);", 0),
        ("Object[] a = new Object[1]; a[0] = this; Sink.take(a);", 0),
    ] {
        let source = format!(
            "package p; public class Subject {{ public Subject() {{ {body} }} public void open() {{ }} }}"
        );
        let found = analyze(&source, &[OBJECT, SINK]);
        assert_eq!(found.len(), count, "{body}: {found:?}");
    }
}

#[test]
fn switch_expressions_keep_each_yield_separate_and_ignore_case_guards() {
    for (body, count) in [
        (
            "Object alias = switch(n) { case 0 -> this; default -> null; }; Sink.take(alias);",
            1,
        ),
        (
            "Subject alias = switch(n) { case 0 -> { yield this; } default -> null; }; alias.open();",
            1,
        ),
        (
            "Object unused = switch(n) { default -> this; }; Object clean = switch(n) { default -> null; }; Sink.take(clean);",
            0,
        ),
        (
            "Object alias = switch(n) { case 0 -> { Object unused = switch(n) { default -> this; }; yield null; } default -> null; }; Sink.take(alias);",
            0,
        ),
        (
            "switch (other) { case String s when openBool() -> {} default -> {} }",
            0,
        ),
        (
            "switch (n) { case 0: Sink.take(this); break; default: break; }",
            1,
        ),
    ] {
        let source = format!(
            "package p; public class Subject {{ public Subject(int n, Object other) {{ {body} }} public void open() {{}} public boolean openBool() {{ return true; }} }}"
        );
        let found = analyze(&source, &[OBJECT, SINK, crate::checks::STRING]);
        assert_eq!(found.len(), count, "{body}: {found:?}");
    }
}

#[test]
fn throwing_the_constructing_object_leaks_but_throwing_a_fresh_exception_does_not() {
    let exception =
        "package java.lang; public class RuntimeException { public RuntimeException() {} }";
    let source = "package p; public class Subject extends RuntimeException { public Subject() { throw this; } public Subject(int n) { throw new RuntimeException(); } public Subject(boolean b) { if (b) throw this; } }";
    let found = analyze(source, &[OBJECT, exception]);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        crate::checks::slices(source, &found)
            .iter()
            .all(|text| text.trim_start().starts_with("throw this"))
    );
}

#[test]
fn repeated_loop_evaluation_reaches_the_last_alias_without_a_pass_cap() {
    use std::fmt::Write as _;

    for size in [1, 8, 24, 70] {
        let mut source =
            String::from("package p; public class Subject { public Subject(boolean again) {");
        for index in 0..size {
            let _ = write!(source, "Object alias{index} = null;");
        }
        let _ = write!(source, "while (again) {{ Sink.take(alias{});", size - 1);
        for index in (1..size).rev() {
            let _ = write!(source, "alias{index} = alias{};", index - 1);
        }
        source.push_str("alias0 = this; } } }");
        let found = analyze(&source, &[OBJECT, SINK]);
        assert_eq!(found.len(), 1, "{size}: {found:?}");
        assert_eq!(
            crate::checks::slices(&source, &found)[0],
            format!("alias{}", size - 1)
        );
    }
}

#[test]
fn basic_for_revisits_its_initializer_and_do_while_propagates_loop_aliases() {
    for body in [
        "Object alias = null; for (Sink.take(alias); flag; ) { alias = this; }",
        "Object alias = null; do { Sink.take(alias); alias = this; } while (flag);",
    ] {
        let source = format!(
            "package p; public class Subject {{ public Subject(boolean flag) {{ {body} }} }}"
        );
        let found = analyze(&source, &[OBJECT, SINK]);
        assert_eq!(found.len(), 1, "{body}: {found:?}");
        assert_eq!(crate::checks::slices(&source, &found)[0].trim(), "alias");
    }
}

#[test]
fn final_object_methods_are_exempt_while_external_final_and_overridable_methods_leak() {
    let object = "package java.lang; public class Object { public final void notify() {} public int hashCode() { return 0; } }";
    let base = "package p; public class Base { public final void close() {} }";
    let source = "package p; public class Subject extends Base { public Subject() { notify(); } public Subject(int n) { hashCode(); } public Subject(long n) { super.close(); } public Subject(boolean b) { super.hashCode(); } }";
    let found = analyze(source, &[object, base]);
    assert_eq!(found.len(), 3, "{found:?}");
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("hashCode();").unwrap() + "hashCode".len()
    );
}

#[test]
fn interface_qualified_super_uses_the_instance_and_the_in_scope_final_target_is_followed() {
    let source = "package p; public class Subject { public static class Base { public void open() {} public final void fixed() {} } public interface Default { default void open() {} } public static class Child extends Base implements Default { public Child() { Child.super.open(); } public Child(int n) { Child.super.fixed(); } public Child(boolean b) { new Nested(); } class Nested { Nested() { Child.super.open(); } } } public static class Implements implements Default { public Implements() { Default.super.open(); } } }";
    let found = analyze(source, &[OBJECT]);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("Child.super.open();").unwrap() + "Child.super.open".len()
    );
    assert_eq!(
        usize::from(found[1].range.start()),
        source.find("Default.super.open();").unwrap() + "Default.super.open".len()
    );
}

#[test]
fn external_constructors_receive_tracked_arguments_but_private_in_scope_constructors_are_followed()
{
    let external = "package p; public class External { public External(Object value) {} }";
    let source = "package p; public class Subject { public Subject() { new External(this); } public Subject(int n) { new Helper(this); } public Subject(boolean b) { new Safe(this); } private static class Helper { Helper(Subject value) { value.open(); } } private static class Safe { Safe(Subject value) {} } public void open() {} }";
    let found = analyze(source, &[OBJECT, external]);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(crate::checks::slices(source, &found)[0].trim(), "this");
    assert_eq!(
        found[1]
            .context
            .as_ref()
            .expect("constructor call chain")
            .related
            .len(),
        1
    );
}

#[test]
fn implicitly_captured_private_outer_references_are_filtered_at_unknown_calls() {
    let source = "package p; public class Subject { public Subject() { Sink.take(new Hidden()); } public Subject(int n) { Sink.take(this.new Hidden()); } public Subject(long n) { Sink.take(new Visible()); } public Subject(boolean b) { Sink.take(new Object() {}); } public Subject(byte n) { Sink.take(new StaticMember()); } private class Hidden {} public class Visible {} static class StaticMember {} }";
    let found = analyze(source, &[OBJECT, SINK]);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(
        crate::checks::slices(source, &found)
            .iter()
            .map(|text| text.trim())
            .collect::<Vec<_>>(),
        ["this.new Hidden()", "new Visible()"]
    );
}

#[test]
fn anonymous_and_local_class_initializers_run_at_creation_only() {
    let source = "package p; public class Subject { public Subject() { new Object() { int value = open(); }; } public Subject(int n) { class Local { { open(); } } new Local(); } public Subject(boolean b) { class Local { int value = open(); } } public int open() { return 0; } }";
    let found = analyze(source, &[OBJECT]);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found.iter().all(|d| d.range.start()
            < rowan::TextSize::try_from(source.find("boolean b").unwrap()).unwrap())
    );
}

#[test]
fn default_and_delegating_constructors_share_each_initializer_warning() {
    let source = "package p; public class Subject { public static class Defaulted { int value = open(); public int open() { return 0; } } public static class Delegated { int value = open(); { open(); } public Delegated() { this(0); } public Delegated(boolean b) { this(1); } private Delegated(int n) { super(); } public int open() { return 0; } } }";
    let found = analyze(source, &[OBJECT]);
    assert_eq!(found.len(), 3, "{found:?}");
    assert!(
        crate::checks::slices(source, &found)
            .iter()
            .all(|text| *text == "(")
    );
}

#[test]
fn concrete_dispatch_selects_the_overridden_signature_in_anonymous_bodies() {
    let action = "package p; public interface Action { void run(String value); }";
    let source = "package p; public class Subject { public Subject() { Action action = new Action() { public void run(int n) { open(); } public void run(String value) {} }; action.run(\"safe\"); } public Subject(int n) { Action action = new Action() { public void run(int n) {} public void run(String value) { open(); } }; action.run(\"unsafe\"); } public Subject(boolean b) { Action action = new Action() { public void run(int n) {} public void run(String value) { open(); } }; Action ref = action::run; ref.run(\"unsafe\"); } public void open() {} }";
    let found = analyze(source, &[OBJECT, crate::checks::STRING, action]);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(usize::from(found[0].range.start()) > source.find("Subject(int n)").unwrap());
}

#[test]
fn warning_selection_uses_innermost_source_order_and_keeps_only_one_chain_per_unit() {
    let source = "package p; public class Subject { public Subject() { helper(); open(); Sink.take(this); } public Subject(int n) { first(); second(); } private void helper() { open(); } private void first() { second(); } private void second() { open(); } public void open() {} }";
    let found = analyze(source, &[OBJECT, SINK]);
    assert_eq!(found.len(), 2, "{found:?}");
    // The direct call precedes helper's own leak in source order.
    let direct = source.find("open(); Sink").unwrap() + "open".len();
    assert_eq!(usize::from(found[0].range.start()), direct);
    assert!(
        found[0]
            .context
            .as_ref()
            .is_none_or(|ctx| ctx.related.is_empty())
    );
    // The constructor's two paths to second share the innermost leak;
    // the shorter direct chain is retained.
    let second = source.find("second(); }").unwrap() + "second".len();
    assert_eq!(usize::from(found[1].range.start()), second);
    assert_eq!(
        found[1].context.as_ref().expect("call chain").related.len(),
        1
    );
}

#[test]
fn static_helpers_follow_argument_aliases_and_return_them_to_the_caller() {
    let source = "package p; public class Subject { public Subject() { identity(this).open(); } public Subject(int n) { identity(null); } public Subject(boolean b) { relay(this); } private static Subject identity(Subject value) { return value; } private static void relay(Subject value) { Sink.take(value); } public void open() {} }";
    let found = analyze(source, &[OBJECT, SINK]);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(
        found[1].context.as_ref().expect("call chain").related.len(),
        1
    );
}

#[test]
fn only_packages_exported_by_the_owning_module_allow_external_subclass_leaks() {
    use vlie_core::Language;
    use vlie_test_mocks::TestDb;

    for (descriptor, count) in [
        ("module m {}", 0),
        ("module m { exports p; }", 1),
        ("module m { exports p to friend; }", 1),
        ("module m { opens p; }", 0),
    ] {
        let mut db = TestDb::new();
        db.add_file_at("src/module-info.java", descriptor, Language::Java);
        let (file, _) = db.add_file_at("src/p/Subject.java", "package p; public class Subject { public Subject() { open(); } public void open() {} }", Language::Java);
        db.seal_workspace();
        enable(&mut db, &[K::PossibleThisEscape]);
        let found = file_check(&db, file, CHECK);
        assert_eq!(found.len(), count, "{descriptor}: {found:?}");
    }
}

#[test]
fn inner_constructor_reference_is_deferred_until_the_callable_is_used() {
    let supplier = "package java.util.function; public interface Supplier<T> { T get(); }";
    let source = "package p; import java.util.function.Supplier; public class Subject { class Inner { Inner() { open(); } } public Subject() { Supplier<Inner> factory = Inner::new; factory.get(); } public Subject(int n) { Supplier<Inner> factory = Inner::new; } public void open() {} }";
    let found = analyze(source, &[OBJECT, supplier]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(usize::from(found[0].range.start()) >= source.find("factory.get()").unwrap());
    assert!(usize::from(found[0].range.start()) < source.find("public Subject(int").unwrap());
}

#[test]
fn enhanced_for_follows_iterator_return_into_has_next_and_next() {
    let iterable =
        "package java.lang; public interface Iterable<T> { java.util.Iterator<T> iterator(); }";
    let iterator =
        "package java.util; public interface Iterator<T> { boolean hasNext(); T next(); }";
    for (iterator_final, has_next_final, next_final, expected) in [
        ("", "final", "final", 1),
        ("final", "", "final", 1),
        ("final", "final", "", 1),
        ("final", "final", "final", 0),
    ] {
        let source = format!(
            "package p; import java.util.Iterator; public class Subject implements Iterable<Object>, Iterator<Object> {{ public Subject() {{ for (Object x : this) {{}} }} public {iterator_final} Iterator<Object> iterator() {{ return this; }} public {has_next_final} boolean hasNext() {{ return false; }} public {next_final} Object next() {{ return null; }} }}"
        );
        let found = analyze(&source, &[OBJECT, iterable, iterator]);
        assert_eq!(found.len(), expected, "{source}: {found:?}");
        if expected == 1 {
            assert_eq!(crate::checks::slices(&source, &found)[0].trim(), "this");
        }
    }
}

#[test]
fn call_state_distinguishes_an_untracked_argument_from_the_constructing_instance() {
    let source = "package p; public class Subject { public Subject() { probe(null); probe(this); } private static void probe(Subject arg) { if(arg != null) arg.open(); } public void open() {} }";
    let found = analyze(source, &[OBJECT]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(usize::from(found[0].range.start()) >= source.find("probe(this)").unwrap());
    assert_eq!(
        found[0].context.as_ref().expect("call chain").related.len(),
        1
    );
}

#[test]
fn constructor_escape_revalidates_when_called_method_is_final() {
    let source =
        "package p; public class Subject { public Subject(){open();} public void open(){} }";
    let (mut db, file) = fixture(source, &[OBJECT]);
    enable(&mut db, &[K::PossibleThisEscape]);
    assert_eq!(file_check(&db, file, CHECK).len(), 1);
    db.set_file_text(
        file,
        &source.replace("public void open", "public final void open"),
    );
    assert!(file_check(&db, file, CHECK).is_empty());
    db.set_file_text(file, source);
    assert_eq!(file_check(&db, file, CHECK).len(), 1);
}

#[test]
fn constructor_escape_distinguishes_invoked_and_uninvoked_member_methods() {
    let source = "package p; public class Subject { public Subject() { new Member().call(); } public Subject(int n) { new Member().safe(); } public Subject(boolean b) { new Object() { void f() { open(); } }; } class Member { void call() { open(); } void safe() {} } public void open() {} }";
    let found = analyze(source, &[OBJECT]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        found[0].context.as_ref().expect("call chain").related.len(),
        1
    );
}

#[test]
fn constructor_escape_revalidates_when_module_exports_change() {
    use vlie_core::Language;
    use vlie_test_mocks::TestDb;
    let mut db = TestDb::new();
    let (module, _) = db.add_file_at(
        "src/module-info.java",
        "module m { exports p; }",
        Language::Java,
    );
    let (file, _) = db.add_file_at(
        "src/p/Subject.java",
        "package p; public class Subject { public Subject(){open();} public void open(){} }",
        Language::Java,
    );
    db.seal_workspace();
    enable(&mut db, &[K::PossibleThisEscape]);
    let found = file_check(&db, file, CHECK);
    assert_eq!(found.len(), 1);
    db.set_file_text(module, "module m { opens p; }");
    assert!(file_check(&db, file, CHECK).is_empty());
    db.set_file_text(module, "module m { exports p; }");
    assert_eq!(file_check(&db, file, CHECK), found);
}

#[test]
fn qualified_superclass_invocation_does_not_transfer_the_constructing_receiver() {
    let source = "package p; public class Subject { public class Base {} public static class Child extends Subject.Base { int field = open(); { open(); } public Child(Subject outer) { outer.super(); } public Child(Subject outer, int n) { this(outer); } public Child(Subject outer, boolean b) { outer.super(); open(); } public int open() { return 1; } } }";
    let found = analyze(source, &[OBJECT]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("open(); } public int open").unwrap() + "open".len()
    );
}

#[test]
fn unbound_static_and_array_constructor_references_do_not_capture_the_receiver() {
    let function = "package p; public interface Function<T,R> { R apply(T value); }";
    let source = "package p; public class Subject { public Subject() { Sink.take((Function<Subject,Integer>) Subject::read); } public Subject(int n) { Sink.take((Function<Subject,Integer>) Subject::fixed); } public Subject(boolean b) { Sink.take((Function<Integer,Subject[]>) Subject[]::new); } public int read() { return 1; } public static int fixed(Subject s) { return s.read(); } }";
    let integer = "package java.lang; public final class Integer {}";
    assert!(analyze(source, &[OBJECT, SINK, function, integer]).is_empty());
}

#[test]
fn qualified_superclass_initializers_use_tracked_qualifier_references() {
    let source = "package p; public class Subject { public class Base {} private static class Child extends Subject.Base { { Sink.take(this); } Child(Subject outer) { outer.super(); } } public Subject() { new Child(this); } public Subject(int n) { new Child(null); } }";
    let found = analyze(source, &[OBJECT, SINK]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(usize::from(found[0].range.start()) < source.find("public Subject(int n)").unwrap());
}

#[test]
fn qualified_superclass_initializers_revalidate_after_qualifier_edit() {
    let source = "package p; public class Subject { public class Base {} private static class Child extends Subject.Base { { Sink.take(this); } Child(Subject outer) { outer.super(); } } public Subject() { new Child(this); } }";
    let (mut db, file) = fixture(source, &[OBJECT, SINK]);
    enable(&mut db, &[K::PossibleThisEscape]);
    let initial = file_check(&db, file, CHECK);
    assert_eq!(initial.len(), 1, "{initial:?}");
    db.set_file_text(file, &source.replace("new Child(this)", "new Child(null)"));
    assert!(file_check(&db, file, CHECK).is_empty());
    db.set_file_text(file, source);
    assert_eq!(file_check(&db, file, CHECK), initial);
}
