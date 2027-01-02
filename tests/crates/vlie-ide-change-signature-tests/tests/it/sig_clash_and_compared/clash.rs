// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API tests for signature clash detection (`signature/clash.rs`).

use vlie_ide_change_signature::refactor_signature::ChangeSignatureOptions;
use vlie_ide_change_signature::refactor_signature::options::ParameterChange;
use vlie_ide_edit::code_action_api::Refusal;

use super::{apply_options, assert_changes, assert_refuses_variant, existing};

fn rename(name: &str) -> ChangeSignatureOptions {
    ChangeSignatureOptions {
        name: Some(name.into()),
        ..Default::default()
    }
}

#[test]
fn same_class_overload_collision_by_rename_add_remove_and_reorder() {
    let src = "\
class Calc {
    void f(int a) {}
    void f(int a, String b) {}
    void f(String b, int a) {}
    void g(int a) {}
}";

    // Renaming `g(int)` to `f` collides with `f(int)`.
    assert_refuses_variant(
        "Calc.java",
        src,
        "g(int a)",
        &rename("f"),
        Refusal::SignatureTaken,
    );

    // Adding a `String` parameter to `f(int)` collides with `f(int, String)`.
    assert_refuses_variant(
        "Calc.java",
        src,
        "f(int a)",
        &ChangeSignatureOptions {
            parameters: Some(vec![
                existing(0),
                ParameterChange::Added {
                    ty: "String".into(),
                    name: "b".into(),
                    default_value: "\"\"".into(),
                    is_vararg: false,
                },
            ]),
            ..Default::default()
        },
        Refusal::SignatureTaken,
    );

    // Removing the second parameter from `f(int, String)` collides with `f(int)`.
    assert_refuses_variant(
        "Calc.java",
        src,
        "f(int a, String b)",
        &ChangeSignatureOptions {
            parameters: Some(vec![existing(0)]),
            ..Default::default()
        },
        Refusal::SignatureTaken,
    );

    // Reordering `f(int, String)` to `(String, int)` collides with `f(String, int)`.
    assert_refuses_variant(
        "Calc.java",
        src,
        "f(int a, String b)",
        &ChangeSignatureOptions {
            parameters: Some(vec![existing(1), existing(0)]),
            ..Default::default()
        },
        Refusal::SignatureTaken,
    );

    // Adding a distinct parameter type does not collide.
    assert_changes(
        "Calc.java",
        src,
        "g(int a)",
        &[("name", "f"), ("parameters", "#0, boolean flag = false")],
        &["void f(int a, boolean flag)"],
    );
}

#[test]
fn erasure_collision_generic_lists_and_type_parameters() {
    let list_src = "\
import java.util.*;
class Box {
    void f(List<String> items) {}
    void g(List<Integer> nums) {}
    void h(Set<String> set) {}
}";

    // `List<String>` and `List<Integer>` erase to `java.util.List`.
    assert_refuses_variant(
        "Box.java",
        list_src,
        "g(List<Integer>",
        &rename("f"),
        Refusal::SignatureTaken,
    );

    // Retyping `h(Set<String>)` to `List<Double>` while renaming to `f` collides.
    assert_refuses_variant(
        "Box.java",
        list_src,
        "h(Set<String>",
        &ChangeSignatureOptions {
            name: Some("f".into()),
            parameters: Some(vec![ParameterChange::Existing {
                old_index: 0,
                new_type: Some("List<Double>".into()),
                new_name: None,
                is_vararg: None,
            }]),
            ..Default::default()
        },
        Refusal::SignatureTaken,
    );

    // `Set<String>` and `List<String>` have distinct erasures and coexist.
    assert_changes(
        "Box.java",
        list_src,
        "h(Set<String>",
        &[("name", "f")],
        &["void f(Set<String> set)"],
    );

    // Unbounded type parameter `T` erases to `Object`.
    let unbounded_src = "\
class Holder<T> {
    void f(Object o) {}
    void g(T t) {}
}";
    assert_refuses_variant(
        "Holder.java",
        unbounded_src,
        "g(T t)",
        &rename("f"),
        Refusal::SignatureTaken,
    );

    // Bounded type parameter `T extends Number` erases to `Number`.
    let bounded_src = "\
class NumHolder<T extends Number> {
    void f(Number n) {}
    void g(T t) {}
}";
    assert_refuses_variant(
        "NumHolder.java",
        bounded_src,
        "g(T t)",
        &rename("f"),
        Refusal::SignatureTaken,
    );
}

#[test]
fn varargs_vs_array_and_nested_array_varargs_collision() {
    let src = "\
class Arrays {
    void f(int[] xs) {}
    void g(int... xs) {}
    void h(int x) {}
    void m(int[][] grid) {}
    void n(int[]... rows) {}
}";

    // `int...` erases to `int[]` (JLS 8.4.1).
    assert_refuses_variant(
        "Arrays.java",
        src,
        "g(int... xs)",
        &rename("f"),
        Refusal::SignatureTaken,
    );

    // Toggling `h(int)` to `int...` while renaming to `f` collides with `f(int[])`.
    assert_refuses_variant(
        "Arrays.java",
        src,
        "h(int x)",
        &ChangeSignatureOptions {
            name: Some("f".into()),
            parameters: Some(vec![ParameterChange::Existing {
                old_index: 0,
                new_type: None,
                new_name: None,
                is_vararg: Some(true),
            }]),
            ..Default::default()
        },
        Refusal::SignatureTaken,
    );

    // `int[]...` erases to `int[][]`, colliding with `m(int[][])`.
    assert_refuses_variant(
        "Arrays.java",
        src,
        "n(int[]... rows)",
        &rename("m"),
        Refusal::SignatureTaken,
    );

    // `int...` (`int[]`) does not collide with `int[][]`.
    assert_changes(
        "Arrays.java",
        src,
        "g(int... xs)",
        &[("name", "m")],
        &["void m(int... xs)"],
    );
}

#[test]
fn constructor_signature_erasure_and_varargs_collision() {
    let src = "\
import java.util.*;
class Pair {
    Pair(int a) {}
    Pair(int a, String b) {}
    Pair(List<String> items) {}
    Pair(String[] arr) {}
    Pair(long a) {}
}";

    // Adding a `String` param to `Pair(int)` collides with `Pair(int, String)`.
    assert_refuses_variant(
        "Pair.java",
        src,
        "Pair(int a)",
        &ChangeSignatureOptions {
            parameters: Some(vec![
                existing(0),
                ParameterChange::Added {
                    ty: "String".into(),
                    name: "b".into(),
                    default_value: "\"\"".into(),
                    is_vararg: false,
                },
            ]),
            ..Default::default()
        },
        Refusal::SignatureTaken,
    );

    // Retyping `Pair(long)` to `List<Integer>` erases to `List`, colliding with `Pair(List<String>)`.
    assert_refuses_variant(
        "Pair.java",
        src,
        "Pair(long a)",
        &ChangeSignatureOptions {
            parameters: Some(vec![ParameterChange::Existing {
                old_index: 0,
                new_type: Some("List<Integer>".into()),
                new_name: None,
                is_vararg: None,
            }]),
            ..Default::default()
        },
        Refusal::SignatureTaken,
    );

    // Retyping `Pair(long)` to `String...` erases to `String[]`, colliding with `Pair(String[])`.
    assert_refuses_variant(
        "Pair.java",
        src,
        "Pair(long a)",
        &ChangeSignatureOptions {
            parameters: Some(vec![ParameterChange::Existing {
                old_index: 0,
                new_type: Some("String".into()),
                new_name: None,
                is_vararg: Some(true),
            }]),
            ..Default::default()
        },
        Refusal::SignatureTaken,
    );

    // Keeping a delegating constructor with unchanged erased params is refused.
    assert_refuses_variant(
        "Pair.java",
        src,
        "Pair(long a)",
        &ChangeSignatureOptions {
            parameters: Some(vec![ParameterChange::Existing {
                old_index: 0,
                new_type: None,
                new_name: Some("value".into()),
                is_vararg: None,
            }]),
            keep_delegating_overload: true,
            ..Default::default()
        },
        Refusal::SignatureTaken,
    );

    // Subclass constructor does not clash with superclass constructor of same signature.
    let hierarchy_src = "\
class Base {
    Base(int a) {}
}
class Sub extends Base {
    Sub(long a) { super((int) a); }
}";
    assert_changes(
        "Base.java",
        hierarchy_src,
        "Sub(long a)",
        &[("parameters", "#0 int a")],
        &["Sub(int a)"],
    );
}

#[test]
fn delegating_overload_same_erasure_refused_unless_renamed() {
    let src = "\
import java.util.*;
class Repo {
    void load(List<String> ids) {}
}";

    // Changing `List<String>` to `List<?>` keeps the same erasure (`List`),
    // so keeping a delegating overload with the same name is refused.
    assert_refuses_variant(
        "Repo.java",
        src,
        "load(List<String>",
        &ChangeSignatureOptions {
            parameters: Some(vec![ParameterChange::Existing {
                old_index: 0,
                new_type: Some("List<?>".into()),
                new_name: None,
                is_vararg: None,
            }]),
            keep_delegating_overload: true,
            ..Default::default()
        },
        Refusal::SignatureTaken,
    );

    // Renaming while keeping a delegating overload succeeds even with identical params.
    assert_changes(
        "Repo.java",
        src,
        "load(List<String>",
        &[("name", "fetch"), ("keep_delegating_overload", "true")],
        &[
            "void fetch(List<String> ids)",
            "void load(List<String> ids)",
            "fetch(ids);",
        ],
    );
}

#[test]
fn record_component_accessor_collision_only_for_zero_arity() {
    let src = "\
record Point(int x, int y) {
    int helper() { return x; }
    int compute(int scale) { return x * scale; }
}";

    // Zero-arg method renamed to record component `x` collides with canonical accessor.
    assert_refuses_variant(
        "Point.java",
        src,
        "helper()",
        &rename("x"),
        Refusal::SignatureTaken,
    );

    // Removing the only parameter while renaming to `y` collides with accessor `y()`.
    let remove_src = "\
record Point(int x, int y) {
    int compute(int unused) { return y; }
}";
    assert_refuses_variant(
        "Point.java",
        remove_src,
        "compute(int unused)",
        &ChangeSignatureOptions {
            name: Some("y".into()),
            parameters: Some(vec![]),
            ..Default::default()
        },
        Refusal::SignatureTaken,
    );

    // A 1-parameter method named `x(int)` does not collide with 0-arg accessor `x()`.
    assert_changes(
        "Point.java",
        src,
        "compute(int scale)",
        &[("name", "x")],
        &["int x(int scale)"],
    );
}

#[test]
fn inherited_and_subclass_method_collisions_across_hierarchy() {
    let src = "\
class Grand {
    void base(int a) {}
    void taken(int a) {}
}
class Mid extends Grand {
    void mid(int a) {}
}
class Leaf extends Mid {
    void leaf(int a) {}
}";

    // Superclass method renamed to collide with grandchild method.
    assert_refuses_variant(
        "Grand.java",
        src,
        "base(int a)",
        &rename("leaf"),
        Refusal::WouldOverride,
    );

    // Grandchild method renamed to collide with grandparent method.
    assert_refuses_variant(
        "Grand.java",
        src,
        "leaf(int a)",
        &rename("taken"),
        Refusal::WouldOverride,
    );

    // Middle class method renamed to collide with grandchild method.
    assert_refuses_variant(
        "Grand.java",
        src,
        "mid(int a)",
        &rename("leaf"),
        Refusal::WouldOverride,
    );

    // Generic supertype parameter `T` instantiated as `String` in subclass collides.
    let generic_src = "\
class GenericBase<T> {
    void f(T item) {}
}
class StringSub extends GenericBase<String> {
    void g(String item) {}
}";
    assert_refuses_variant(
        "GenericBase.java",
        generic_src,
        "f(T item)",
        &rename("g"),
        Refusal::WouldOverride,
    );
}

#[test]
fn private_method_visibility_rules_between_supertype_and_subtype() {
    // Subclass method may take the name of a superclass `private` method.
    let priv_super = "\
class Base {
    private void secret(int a) {}
}
class Sub extends Base {
    void other(int a) {}
}";
    assert_changes(
        "Base.java",
        priv_super,
        "other(int a)",
        &[("name", "secret")],
        &["void secret(int a) {}"],
    );

    // Superclass `private` method may take the name of a subclass `private` method.
    let both_priv = "\
class Base {
    private void first(int a) {}
}
class Sub extends Base {
    private void second(int a) {}
}";
    assert_changes(
        "Base.java",
        both_priv,
        "first(int a)",
        &[("name", "second")],
        &["private void second(int a) {}"],
    );

    // Superclass inherited (`public`) method cannot collide with subclass `private` method.
    let pub_super_priv_sub = "\
class Base {
    public void first(int a) {}
}
class Sub extends Base {
    private void second(int a) {}
}";
    assert_refuses_variant(
        "Base.java",
        pub_super_priv_sub,
        "first(int a)",
        &rename("second"),
        Refusal::WouldOverride,
    );

    // Subclass `private` method cannot collide with inherited `public` method in superclass.
    let priv_sub_pub_super = "\
class Base {
    public void taken(int a) {}
}
class Sub extends Base {
    private void helper(int a) {}
}";
    assert_refuses_variant(
        "Base.java",
        priv_sub_pub_super,
        "helper(int a)",
        &rename("taken"),
        Refusal::WouldOverride,
    );
}

#[test]
fn static_method_hiding_and_instance_static_collisions() {
    let static_both = "\
class Base {
    static void alpha(int a) {}
    static void beta(int a) {}
}
class Sub extends Base {
    static void gamma(int a) {}
}";

    // Subclass `static` method renamed to hide superclass `static` method.
    assert_refuses_variant(
        "Base.java",
        static_both,
        "gamma(int a)",
        &rename("beta"),
        Refusal::WouldOverride,
    );

    // Superclass `static` method renamed to be hidden by subclass `static` method.
    assert_refuses_variant(
        "Base.java",
        static_both,
        "alpha(int a)",
        &rename("gamma"),
        Refusal::WouldOverride,
    );

    // Subclass `static` method cannot collide with superclass instance method.
    let static_vs_instance = "\
class Base {
    void inst(int a) {}
    static void stat(int a) {}
}
class Sub extends Base {
    static void subStat(int a) {}
    void subInst(int a) {}
}";
    assert_refuses_variant(
        "Base.java",
        static_vs_instance,
        "subStat(int a)",
        &rename("inst"),
        Refusal::WouldOverride,
    );

    // Subclass instance method cannot collide with superclass `static` method.
    assert_refuses_variant(
        "Base.java",
        static_vs_instance,
        "subInst(int a)",
        &rename("stat"),
        Refusal::WouldOverride,
    );

    // Non-private superclass `static` method is inherited by same-package subclass
    // and collides with subclass `private` instance method (JLS 8.4.8.2 / J13013).
    let static_super_priv_sub = "\
class Base {
    static void first(int a) {}
}
class Sub extends Base {
    private void second(int a) {}
}";
    assert_refuses_variant(
        "Base.java",
        static_super_priv_sub,
        "first(int a)",
        &rename("second"),
        Refusal::WouldOverride,
    );

    // Superclass `private static` method is not inherited and does not clash.
    let priv_static_super_priv_sub = "\
class Base {
    private static void first(int a) {}
}
class Sub extends Base {
    private void second(int a) {}
}";
    let res = apply_options(
        "Base.java",
        priv_static_super_priv_sub,
        "first(int a)",
        &rename("second"),
    )
    .expect("private static superclass method does not clash with private subclass method");
    assert!(res.contains("private static void second(int a)"), "{res}");
}

#[test]
fn interface_default_method_diamond_collision() {
    let diamond_defaults = "\
interface Left {
    default void ping(int a) {}
}
interface Right {
    default void pong(int a) {}
}
class Both implements Left, Right {}";

    // Renaming `Left.ping` to `pong` creates a diamond default-method clash in `Both`.
    assert_refuses_variant(
        "Left.java",
        diamond_defaults,
        "ping(int a)",
        &rename("pong"),
        Refusal::WouldOverride,
    );

    // Diamond clash between a `default` method and an abstract interface method.
    let diamond_abstract = "\
interface Left {
    default void ping(int a) {}
}
interface Right {
    void pong(int a);
}
abstract class Both implements Left, Right {}";
    assert_refuses_variant(
        "Left.java",
        diamond_abstract,
        "ping(int a)",
        &rename("pong"),
        Refusal::WouldOverride,
    );

    // Unrelated interfaces with no common subtype do not collide.
    let unrelated = "\
interface Left {
    default void ping(int a) {}
}
interface Right {
    default void pong(int a) {}
}";
    assert_changes(
        "Left.java",
        unrelated,
        "ping(int a)",
        &[("name", "pong")],
        &["default void pong(int a)"],
    );
}

#[test]
fn kotlin_subclass_method_default_arg_and_property_accessor_collisions() {
    // Java superclass method renamed to collide with Kotlin subclass method.
    let kt_sub = "\
package p;
public class Base {
    public void first(int a) {}
}
// file: p/Sub.kt
package p
class Sub : Base() {
    fun second(a: Int) {}
}";
    assert_refuses_variant(
        "p/Base.java",
        kt_sub,
        "first(int a)",
        &rename("second"),
        Refusal::WouldOverride,
    );

    // Java superclass method changed to collide with Kotlin default-arg method signature.
    let kt_default_arg = "\
package p;
public class Base {
    public void first(int a) {}
}
// file: p/Sub.kt
package p
class Sub : Base() {
    fun second(a: Int, b: Int = 0) {}
}";
    assert_refuses_variant(
        "p/Base.java",
        kt_default_arg,
        "first(int a)",
        &ChangeSignatureOptions {
            name: Some("second".into()),
            parameters: Some(vec![
                existing(0),
                ParameterChange::Added {
                    ty: "int".into(),
                    name: "b".into(),
                    default_value: "0".into(),
                    is_vararg: false,
                },
            ]),
            ..Default::default()
        },
        Refusal::WouldOverride,
    );

    // Java zero-arg method colliding with Kotlin property JVM getter `getValue()`.
    let kt_prop = "\
package p;
public class Base {
    public int compute() { return 1; }
    public void update(int v) {}
    public void combine(int a, int b) {}
}
// file: p/Sub.kt
package p
class Sub : Base() {
    var value: Int = 0
}";
    assert_refuses_variant(
        "p/Base.java",
        kt_prop,
        "compute()",
        &rename("getValue"),
        Refusal::WouldOverride,
    );

    // Java 1-arg method colliding with Kotlin property JVM setter `setValue(int)`.
    assert_refuses_variant(
        "p/Base.java",
        kt_prop,
        "update(int v)",
        &rename("setValue"),
        Refusal::WouldOverride,
    );

    // Java 2-arg method named `getValue(int, int)` does not collide with 0-arg getter.
    assert_changes(
        "p/Base.java",
        kt_prop,
        "combine(int a, int b)",
        &[("name", "getValue")],
        &["public void getValue(int a, int b)"],
    );
}
