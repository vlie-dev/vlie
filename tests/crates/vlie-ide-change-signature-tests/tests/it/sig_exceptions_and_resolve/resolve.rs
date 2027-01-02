// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests for `signature/resolve.rs`: resolving parameter types,
//! return types, `throws` clauses, names, varargs, type parameters in scope,
//! imports, fully qualified names, and invalid/unresolvable type refusals
//! across Java and Kotlin.

use vlie_ide_change_signature::refactor_signature::options::{AccessModifier, ParameterChange};
use vlie_ide_change_signature::refactor_signature::{
    ChangeSignatureOptions, OPT_NAME, OPT_PARAMETERS, OPT_RETURN_TYPE, OPT_THROWS,
};
use vlie_ide_edit::code_action_api::Refusal;
use vlie_ide_edit::transaction::TransactionError;

use super::{apply_answers, apply_options, assert_changes, assert_refuses};

#[test]
fn resolve_primitive_and_array_parameter_types() {
    let src = "\
class Box {
    void f(int a) {}
    void use() { f(1); }
}";
    assert_changes(
        "Box.java",
        src,
        "f(int a)",
        &[(
            OPT_PARAMETERS,
            "#0 long a, boolean flag = true, double rate = 1.5, int[] nums = null, String[][] grid = null",
        )],
        &[
            "void f(long a, boolean flag, double rate, int[] nums, String[][] grid) {}",
            "f(1, true, 1.5, null, null);",
        ],
    );
}

#[test]
fn resolve_c_style_array_dimensions_in_existing_parameter_and_return_type() {
    let src = "\
class Box {
    int f(int a[])[] { return a; }
    int[] use(int[] xs) { return f(xs); }
}";
    assert_changes(
        "Box.java",
        src,
        "f(int a[])",
        &[(OPT_NAME, "copy")],
        &["int copy(int a[])[] { return a; }", "return copy(xs);"],
    );
}

#[test]
fn resolve_nested_imported_and_fully_qualified_parameter_types() {
    let src = "\
import java.util.List;
class Outer {
    static class Inner {}
    void f() {}
    void use() { f(); }
}";
    assert_changes(
        "Outer.java",
        src,
        "f()",
        &[(
            OPT_PARAMETERS,
            "Inner a = null, Outer.Inner b = null, List<String> c = null, java.math.BigDecimal d = null",
        )],
        &[
            "void f(Inner a, Inner b, List<String> c, BigDecimal d) {}",
            "f(null, null, null, null);",
        ],
    );
}

#[test]
fn resolve_generic_and_wildcard_and_type_parameters_in_scope() {
    let src = "\
import java.util.List;
import java.util.Map;
class Container<T> {
    <U> void process(T item, U extra) {}
    void use(Container<String> c) {
        c.process(\"a\", 1);
    }
}";
    assert_changes(
        "Container.java",
        src,
        "process(T item",
        &[(
            OPT_PARAMETERS,
            "#0, #1, List<T> items = null, Map<String, U> map = null, List<? extends Number> nums = null",
        )],
        &[
            "<U> void process(T item, U extra, List<T> items, Map<String, U> map, List<? extends Number> nums) {}",
            "c.process(\"a\", 1, null, null, null);",
        ],
    );
}

#[test]
fn resolve_return_types_void_primitive_array_generic_nested_and_type_param() {
    let src = "\
import java.util.List;
abstract class Box<T> {
    static class Item {}
    abstract void toInt();
    abstract int toVoid();
    abstract void toArray();
    abstract void toGeneric();
    abstract void toNested();
    abstract void toTypeParam();
    abstract void toFqn();
}";
    assert_changes(
        "Box.java",
        src,
        "toInt()",
        &[(OPT_RETURN_TYPE, "int")],
        &["abstract int toInt();"],
    );
    assert_changes(
        "Box.java",
        src,
        "toVoid()",
        &[(OPT_RETURN_TYPE, "void")],
        &["abstract void toVoid();"],
    );
    assert_changes(
        "Box.java",
        src,
        "toArray()",
        &[(OPT_RETURN_TYPE, "String[]")],
        &["abstract String[] toArray();"],
    );
    assert_changes(
        "Box.java",
        src,
        "toGeneric()",
        &[(OPT_RETURN_TYPE, "List<String>")],
        &["abstract List<String> toGeneric();"],
    );
    assert_changes(
        "Box.java",
        src,
        "toNested()",
        &[(OPT_RETURN_TYPE, "Box.Item")],
        &["abstract Item toNested();"],
    );
    assert_changes(
        "Box.java",
        src,
        "toTypeParam()",
        &[(OPT_RETURN_TYPE, "T")],
        &["abstract T toTypeParam();"],
    );
    assert_changes(
        "Box.java",
        src,
        "toFqn()",
        &[(OPT_RETURN_TYPE, "java.math.BigDecimal")],
        &["abstract BigDecimal toFqn();"],
    );
}

#[test]
fn resolve_refuses_unknown_and_malformed_return_types_and_constructor_return_type() {
    let src = "\
class Box {
    Box() {}
    int compute() { return 1; }
}";
    assert_refuses(
        "Box.java",
        src,
        "compute()",
        &[(OPT_RETURN_TYPE, "NoSuchType")],
        "`return_type`: type `NoSuchType` does not resolve in scope",
    );
    assert_refuses(
        "Box.java",
        src,
        "compute()",
        &[(OPT_RETURN_TYPE, "int +")],
        "`return_type`: invalid return type `int +`",
    );

    let ctor_opts = ChangeSignatureOptions {
        return_type: Some("int".into()),
        ..Default::default()
    };
    match apply_options("Box.java", src, "Box()", &ctor_opts) {
        Err(TransactionError::Refused(Refusal::InvalidOption(msg))) => {
            assert!(
                msg.contains("return_type") && msg.contains("constructor has no return type"),
                "{msg}"
            );
        }
        other => panic!("expected InvalidOption for constructor return type, got {other:?}"),
    }
}

#[test]
fn resolve_refuses_void_unknown_and_malformed_parameter_types() {
    let src = "\
class Box {
    void f(int a) {}
}";
    assert_refuses(
        "Box.java",
        src,
        "f(int a)",
        &[(OPT_PARAMETERS, "#0 void a")],
        "`parameters`: invalid parameter type `void`",
    );
    assert_refuses(
        "Box.java",
        src,
        "f(int a)",
        &[(OPT_PARAMETERS, "#0, void x = 0")],
        "`parameters`: invalid parameter type `void`",
    );
    assert_refuses(
        "Box.java",
        src,
        "f(int a)",
        &[(OPT_PARAMETERS, "#0 UnknownType a")],
        "`parameters`: type `UnknownType` does not resolve in scope",
    );
    assert_refuses(
        "Box.java",
        src,
        "f(int a)",
        &[(OPT_PARAMETERS, "#0, UnknownType b = null")],
        "`parameters`: type `UnknownType` does not resolve in scope",
    );
    assert_refuses(
        "Box.java",
        src,
        "f(int a)",
        &[(OPT_PARAMETERS, "#0 int+ a")],
        "`parameters`: invalid parameter type `int+`",
    );
}

#[test]
fn resolve_refuses_duplicate_or_out_of_range_param_indices_and_duplicate_names() {
    let src = "\
class Box {
    void f(int a, int b) {}
}";
    let dup_idx = ChangeSignatureOptions {
        parameters: Some(vec![
            ParameterChange::Existing {
                old_index: 0,
                new_type: None,
                new_name: None,
                is_vararg: None,
            },
            ParameterChange::Existing {
                old_index: 0,
                new_type: None,
                new_name: Some("c".into()),
                is_vararg: None,
            },
        ]),
        ..Default::default()
    };
    match apply_options("Box.java", src, "f(int a", &dup_idx) {
        Err(TransactionError::Refused(Refusal::InvalidOption(msg))) => {
            assert!(msg.contains("duplicate parameter index #0"), "{msg}");
        }
        other => panic!("expected duplicate index refusal, got {other:?}"),
    }

    let oob_idx = ChangeSignatureOptions {
        parameters: Some(vec![ParameterChange::Existing {
            old_index: 5,
            new_type: None,
            new_name: None,
            is_vararg: None,
        }]),
        ..Default::default()
    };
    match apply_options("Box.java", src, "f(int a", &oob_idx) {
        Err(TransactionError::Refused(Refusal::InvalidOption(msg))) => {
            assert!(msg.contains("parameter index #5 out of range"), "{msg}");
        }
        other => panic!("expected out-of-range refusal, got {other:?}"),
    }

    assert_refuses(
        "Box.java",
        src,
        "f(int a",
        &[(OPT_PARAMETERS, "#0, #1 :a")],
        "duplicate parameter name `a`",
    );
    assert_refuses(
        "Box.java",
        src,
        "f(int a",
        &[(OPT_PARAMETERS, "#0, #1, int a = 0")],
        "duplicate parameter name `a`",
    );
    assert_refuses(
        "Box.java",
        src,
        "f(int a",
        &[(OPT_PARAMETERS, "int x = 1, int x = 2")],
        "duplicate parameter name `x`",
    );
}

#[test]
fn resolve_refuses_invalid_java_identifiers_for_method_and_parameter_names() {
    let src = "\
class Box {
    Box() {}
    void f(int a) {}
}";
    for bad_name in ["class", "return", "default", "123", "a-b"] {
        assert_refuses(
            "Box.java",
            src,
            "f(int a)",
            &[(OPT_NAME, bad_name)],
            "not a valid Java identifier",
        );
        assert_refuses(
            "Box.java",
            src,
            "f(int a)",
            &[(OPT_PARAMETERS, &format!("#0 :{bad_name}"))],
            "not a valid Java identifier",
        );
    }

    let rename_ctor = ChangeSignatureOptions {
        name: Some("Other".into()),
        ..Default::default()
    };
    match apply_options("Box.java", src, "Box()", &rename_ctor) {
        Err(TransactionError::Refused(Refusal::InvalidOption(msg))) => {
            assert!(msg.contains("cannot rename a constructor"), "{msg}");
        }
        other => panic!("expected constructor rename refusal, got {other:?}"),
    }
}

#[test]
fn resolve_varargs_toggling_added_varargs_and_non_last_varargs_refusal() {
    let src = "\
class Box {
    void f(int a, String... rest) {}
    void use() {
        f(1, \"x\", \"y\");
    }
}";
    // Adding an empty-default vararg at the end on a non-vararg method succeeds.
    let add_vararg_src = "\
class Box {
    void g(int a) {}
    void use() { g(1); }
}";
    assert_changes(
        "Box.java",
        add_vararg_src,
        "g(int a)",
        &[(OPT_PARAMETERS, "#0, String... tags =")],
        &["void g(int a, String... tags) {}", "g(1);"],
    );

    // Adding a vararg with a default value passes the default at call sites.
    assert_changes(
        "Box.java",
        add_vararg_src,
        "g(int a)",
        &[(OPT_PARAMETERS, "#0, String... tags = \"a\"")],
        &["void g(int a, String... tags) {}", "g(1, \"a\");"],
    );

    // Moving existing varargs before another parameter is refused.
    assert_refuses(
        "Box.java",
        src,
        "f(int a",
        &[(OPT_PARAMETERS, "#1, #0")],
        "varargs parameter must be the last parameter",
    );

    // Adding a varargs parameter before a trailing parameter is refused.
    assert_refuses(
        "Box.java",
        add_vararg_src,
        "g(int a)",
        &[(OPT_PARAMETERS, "String... tags =, #0")],
        "varargs parameter must be the last parameter",
    );
}

#[test]
fn resolve_throws_valid_types_including_type_parameter_and_nested_exception() {
    let src = "\
import java.io.IOException;
class Box<E extends Exception> {
    static class CustomEx extends Exception {}
    void a() {}
    void b() {}
    void c() {}
    void d() {}
}";
    assert_changes(
        "Box.java",
        src,
        "a()",
        &[(OPT_THROWS, "IOException")],
        &["void a() throws IOException {}"],
    );
    assert_changes(
        "Box.java",
        src,
        "b()",
        &[(OPT_THROWS, "java.sql.SQLException")],
        &["void b() throws SQLException {}"],
    );
    assert_changes(
        "Box.java",
        src,
        "c()",
        &[(OPT_THROWS, "CustomEx")],
        &["void c() throws CustomEx {}"],
    );
    assert_changes(
        "Box.java",
        src,
        "d()",
        &[(OPT_THROWS, "E")],
        &["void d() throws E {}"],
    );
}

#[test]
fn resolve_throws_refuses_primitives_arrays_void_non_throwables_and_unknowns() {
    let src = "\
import java.io.IOException;
class NotAnEx {}
class Box {
    void f() {}
}";
    for bad in [
        "int",
        "boolean",
        "int[]",
        "IOException[]",
        "String",
        "Object",
        "NotAnEx",
    ] {
        assert_refuses(
            "Box.java",
            src,
            "f()",
            &[(OPT_THROWS, bad)],
            "is no exception; name a subclass of `Throwable`",
        );
    }
    assert_refuses(
        "Box.java",
        src,
        "f()",
        &[(OPT_THROWS, "void")],
        "`throws`: invalid exception type `void`",
    );
    assert_refuses(
        "Box.java",
        src,
        "f()",
        &[(OPT_THROWS, "NoSuchException")],
        "`throws`: type `NoSuchException` does not resolve in scope",
    );
    assert_refuses(
        "Box.java",
        src,
        "f()",
        &[(OPT_THROWS, "int +")],
        "`throws`: invalid exception type `int +`",
    );
}

#[test]
fn resolve_no_change_when_every_field_matches_current_signature() {
    let src = "\
import java.io.IOException;
class Box {
    protected int compute(int a, String b) throws IOException {
        return a + b.length();
    }
}";
    let identical_opts = ChangeSignatureOptions {
        name: Some("compute".into()),
        return_type: Some("int".into()),
        access: Some(AccessModifier::Protected),
        parameters: Some(vec![
            ParameterChange::Existing {
                old_index: 0,
                new_type: Some("int".into()),
                new_name: Some("a".into()),
                is_vararg: Some(false),
            },
            ParameterChange::Existing {
                old_index: 1,
                new_type: Some("String".into()),
                new_name: Some("b".into()),
                is_vararg: Some(false),
            },
        ]),
        throws: Some(vec!["IOException".into()]),
        keep_delegating_overload: false,
        ..Default::default()
    };
    assert_eq!(
        apply_options("Box.java", src, "compute(int a", &identical_opts),
        Err(TransactionError::Refused(Refusal::NoChange))
    );

    let identical_answers = &[
        (OPT_NAME, "compute"),
        (OPT_RETURN_TYPE, "int"),
        (OPT_PARAMETERS, "#0 int a, #1 String b"),
        (OPT_THROWS, "IOException"),
    ];
    assert_eq!(
        apply_answers("Box.java", src, "compute(int a", identical_answers),
        Err(TransactionError::Refused(Refusal::NoChange))
    );
}

#[test]
fn resolve_java_types_propagate_to_kotlin_overrider_and_caller() {
    let src = "\
import java.util.List;
public class Base {
    public int compute(int a) { return a; }
}
// file: Sub.kt
class Sub : Base() {
    override fun compute(a: Int): Int = a + 1
}
// file: Use.kt
fun run(b: Base) { b.compute(5) }";
    assert_changes(
        "Base.java",
        src,
        "compute(int a)",
        &[
            (OPT_RETURN_TYPE, "long"),
            (OPT_PARAMETERS, "#0 long a, boolean flag = false"),
        ],
        &[
            "public long compute(long a, boolean flag) { return a; }",
            "override fun compute(a: Long, flag: Boolean): Long = a + 1",
            "b.compute(5, false)",
        ],
    );
}

#[test]
fn resolve_void_return_removes_kotlin_overrider_return_type() {
    let src = "\
public abstract class Base {
    public abstract int work();
}
// file: Sub.kt
abstract class Sub : Base() {
    abstract override fun work(): Int
}";
    let opts = ChangeSignatureOptions {
        return_type: Some("void".into()),
        ..Default::default()
    };
    let out = apply_options("Base.java", src, "work()", &opts).unwrap();
    assert!(out.contains("public abstract void work();"), "{out}");
    assert!(out.contains("abstract override fun work()"), "{out}");
    assert!(!out.contains("work(): Int"), "{out}");
}

#[test]
fn resolve_vararg_parameter_propagates_to_kotlin_overrider() {
    let src = "\
public class Base {
    public void log(int level) {}
}
// file: Sub.kt
class Sub : Base() {
    override fun log(level: Int) {}
}
// file: Use.kt
fun call(b: Base) {
    b.log(1)
}";
    assert_changes(
        "Base.java",
        src,
        "log(int level)",
        &[(OPT_PARAMETERS, "#0, String... tags =")],
        &[
            "public void log(int level, String... tags) {}",
            "override fun log(level: Int, vararg tags: String?) {}",
            "b.log(1)",
        ],
    );
}
