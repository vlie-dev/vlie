// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests covering Java declaration header edits, visibility
//! transitions, return types, parameter modifiers, throws clauses, Javadoc
//! updates, and delegating overloads (`signature/declaration.rs`).

use super::{apply_with_java_versions, assert_changes, assert_changes_with_absent, assert_refuses};

#[test]
fn java_class_method_visibility_all_transitions() {
    let cases = [
        (
            "public",
            "protected",
            "    protected void f() {}",
            "public void",
        ),
        ("public", "package", "    void f() {}", "public void"),
        (
            "public",
            "private",
            "    private void f() {}",
            "public void",
        ),
        (
            "protected",
            "public",
            "    public void f() {}",
            "protected void",
        ),
        ("protected", "package", "    void f() {}", "protected void"),
        (
            "protected",
            "private",
            "    private void f() {}",
            "protected void",
        ),
        ("", "public", "    public void f() {}", "    void f()"),
        ("", "protected", "    protected void f() {}", "    void f()"),
        ("", "private", "    private void f() {}", "    void f()"),
        ("private", "package", "    void f() {}", "private void"),
        (
            "private",
            "protected",
            "    protected void f() {}",
            "private void",
        ),
        (
            "private",
            "public",
            "    public void f() {}",
            "private void",
        ),
    ];
    for (initial, target, expected, absent) in cases {
        let prefix = if initial.is_empty() {
            String::new()
        } else {
            format!("{initial} ")
        };
        let source = format!("class Box {{\n    {prefix}void f() {{}}\n}}");
        assert_changes_with_absent(
            "Box.java",
            &source,
            "f()",
            &[("access", target)],
            &[expected],
            &[absent],
        );
    }
}

#[test]
fn java_visibility_preserves_annotations_and_non_access_modifiers() {
    for (source, needle, access, expected, absent) in [
        // Annotation + non-access modifiers: inserts before first keyword.
        (
            "class Box {\n    @Deprecated static final void f() {}\n}",
            "f()",
            "public",
            "@Deprecated public static final void f() {}",
            "",
        ),
        // Annotation only: inserts after annotation, before return type.
        (
            "class Box {\n    @Deprecated void f() {}\n}",
            "f()",
            "protected",
            "@Deprecated protected void f() {}",
            "",
        ),
        // Type parameters with no modifier list.
        (
            "class Box {\n    <T> void f(T value) {}\n}",
            "f(T",
            "public",
            "public <T> void f(T value) {}",
            "",
        ),
        // Removing access keyword leaves non-access modifiers without double space.
        (
            "class Box {\n    public static synchronized void f() {}\n}",
            "f()",
            "package",
            "    static synchronized void f() {}",
            "public",
        ),
        // Replacing access keyword with annotation + final preserved.
        (
            "class Box {\n    @SuppressWarnings(\"all\") protected final void f() {}\n}",
            "f()",
            "private",
            "@SuppressWarnings(\"all\") private final void f() {}",
            "protected",
        ),
    ] {
        if absent.is_empty() {
            assert_changes(
                "Box.java",
                source,
                needle,
                &[("access", access)],
                &[expected],
            );
        } else {
            assert_changes_with_absent(
                "Box.java",
                source,
                needle,
                &[("access", access)],
                &[expected],
                &[absent],
            );
        }
    }
}

#[test]
fn java_override_family_visibility_widening_and_effective_access() {
    // Widening base from protected to public widens protected subclass and keeps public subclass.
    let widen = "\
class Base {
    protected void f() {}
}
class SubProtected extends Base {
    @Override protected void f() {}
}
class SubPublic extends Base {
    @Override public void f() {}
}";
    assert_changes(
        "Base.java",
        widen,
        "f()",
        &[("access", "public")],
        &["public void f() {}", "@Override public void f() {}"],
    );

    // Narrowing base from public to protected keeps already-public subclass public.
    let narrow_keep_wider = "\
class Base {
    public void f() {}
}
class Sub extends Base {
    @Override public void f() {}
}";
    assert_changes(
        "Base.java",
        narrow_keep_wider,
        "f()",
        &[("access", "protected")],
        &["protected void f() {}", "@Override public void f() {}"],
    );

    // Narrowing base from protected to package-private in same package keeps protected subclass.
    let narrow_to_package = "\
package p;
class Base {
    protected void f() {}
}
class Sub extends Base {
    @Override protected void f() {}
}";
    assert_changes_with_absent(
        "p/Base.java",
        narrow_to_package,
        "f()",
        &[("access", "package")],
        &["    void f() {}", "@Override protected void f() {}"],
        &["    protected void f() {}\n}"],
    );

    // Widening base from package-private to protected widens package-private subclass.
    let widen_from_package = "\
package p;
class Base {
    void f() {}
}
class Sub extends Base {
    @Override void f() {}
}";
    assert_changes(
        "p/Base.java",
        widen_from_package,
        "f()",
        &[("access", "protected")],
        &["protected void f() {}", "@Override protected void f() {}"],
    );
}

#[test]
fn java_interface_default_and_static_visibility_transitions() {
    for (decl, access, expected, absent) in [
        // `public default` -> `private` drops `public ` and replaces `default` with `private`.
        (
            "public default void f() {}",
            "private",
            "    private void f() {}",
            &["public", "default"][..],
        ),
        // Implicit-public `default` -> `private` replaces `default` with `private`.
        (
            "default void f() {}",
            "private",
            "    private void f() {}",
            &["default"],
        ),
        // Non-static `private` interface method -> `public` becomes `default`.
        (
            "private void f() {}",
            "public",
            "    default void f() {}",
            &["private"],
        ),
        // `private static` -> `public` becomes `public static` (not `default`).
        (
            "private static void f() {}",
            "public",
            "    public static void f() {}",
            &["private", "default"],
        ),
        // `public static` -> `private` becomes `private static`.
        (
            "public static void f() {}",
            "private",
            "    private static void f() {}",
            &["public"],
        ),
        // Implicit-public `static` -> `private` inserts `private ` before `static`.
        (
            "static void f() {}",
            "private",
            "    private static void f() {}",
            &[],
        ),
    ] {
        let source = format!("interface Api {{\n    {decl}\n}}");
        assert_changes_with_absent(
            "Api.java",
            &source,
            "f()",
            &[("access", access)],
            &[expected],
            absent,
        );
    }
}

#[test]
fn java_access_refusals_for_interfaces_abstract_packages_enums_and_records() {
    // Abstract interface method cannot become private, protected, or package-private.
    let abstract_iface = "interface Api { void f(); }";
    for access in ["private", "protected", "package"] {
        assert_refuses(
            "Api.java",
            abstract_iface,
            "f()",
            &[("access", access)],
            "access",
        );
    }

    // Default interface method cannot become protected or package-private.
    let default_iface = "interface Api { default void f() {} }";
    for access in ["protected", "package"] {
        assert_refuses(
            "Api.java",
            default_iface,
            "f()",
            &[("access", access)],
            "access",
        );
    }

    // Abstract class method cannot become private.
    let abstract_class = "abstract class Base { abstract void f(); }";
    assert_refuses(
        "Base.java",
        abstract_class,
        "f()",
        &[("access", "private")],
        "access",
    );

    // Method with an overriding subclass cannot become private.
    let overridden = "\
class Base { void f() {} }
class Sub extends Base { @Override void f() {} }";
    assert_refuses(
        "Base.java",
        overridden,
        "f()",
        &[("access", "private")],
        "access",
    );

    // Cross-package override family cannot narrow to package-private.
    let cross_pkg = "\
package p;
public class Base { public void f() {} }
// file: q/Sub.java
package q;
public class Sub extends p.Base { @Override public void f() {} }";
    assert_refuses(
        "p/Base.java",
        cross_pkg,
        "f()",
        &[("access", "package")],
        "access",
    );

    // Java 8 refuses private interface methods; Java 9 allows them.
    let iface_src = "interface Api { default void f() {} }";
    let java8_err = apply_with_java_versions(
        &[("Api.java", iface_src, 8)],
        "f()",
        &[("access", "private")],
    )
    .unwrap_err();
    assert!(
        java8_err.to_string().contains("access"),
        "expected access refusal on Java 8, got: {java8_err}"
    );
    let java9_out = apply_with_java_versions(
        &[("Api.java", iface_src, 9)],
        "f()",
        &[("access", "private")],
    )
    .expect("Java 9 allows private interface methods");
    assert!(
        java9_out[0].contains("private void f() {}"),
        "{}",
        java9_out[0]
    );

    // Enum constructors cannot be public or protected, but can be private or package-private.
    let enum_src = "enum Mode { A; Mode() {} }";
    for access in ["public", "protected"] {
        assert_refuses(
            "Mode.java",
            enum_src,
            "Mode()",
            &[("access", access)],
            "access",
        );
    }
    assert_changes(
        "Mode.java",
        enum_src,
        "Mode()",
        &[("access", "private")],
        &["private Mode() {}"],
    );

    // Public record canonical constructor cannot narrow below public.
    let record_src = "public record Pair(int a) { public Pair(int a) { this.a = a; } }";
    for access in ["protected", "package", "private"] {
        assert_refuses(
            "Pair.java",
            record_src,
            "Pair(int a) { this",
            &[("access", access)],
            "access",
        );
    }
}

#[test]
fn java_return_type_changes_primitives_generics_arrays_and_void() {
    // void -> primitive, class, generic, array.
    let throwing_void = "\
class Box {
    void f() { throw new RuntimeException(); }
}";
    for (ret, expected) in [
        ("int", "int f()"),
        ("String", "String f()"),
        ("java.util.List<String>", "List<String> f()"),
        ("int[]", "int[] f()"),
    ] {
        assert_changes(
            "Box.java",
            throwing_void,
            "f()",
            &[("return_type", ret)],
            &[expected],
        );
    }

    // Non-void -> void when body throws and callers ignore result.
    let non_void_throwing = "\
class Box {
    int f() { throw new RuntimeException(); }
    void use() { f(); }
}";
    assert_changes_with_absent(
        "Box.java",
        non_void_throwing,
        "f()",
        &[("return_type", "void")],
        &["void f()"],
        &["int f()"],
    );

    // Method annotations and type parameters are preserved when return type changes.
    let annotated_generic = "\
class Box {
    @Deprecated
    public <T> Object f(T x) { return \"\"; }
}";
    assert_changes(
        "Box.java",
        annotated_generic,
        "f(T",
        &[("return_type", "String")],
        &["@Deprecated\n    public <T> String f(T x)"],
    );

    // Generic return type adapts across parameterized subclass.
    let generic_family = "\
class Base<T> {
    Object f() { throw new RuntimeException(); }
}
class Sub extends Base<String> {
    @Override
    Object f() { throw new RuntimeException(); }
}";
    assert_changes(
        "Base.java",
        generic_family,
        "f()",
        &[("return_type", "T")],
        &["T f()", "String f()"],
    );
}

#[test]
fn java_return_type_c_style_array_dimensions_stripped_and_throws_placed_after() {
    // Changing return type of `int f()[]` removes trailing `[]`.
    let c_array_ret = "\
class Box {
    int f()[] { return null; }
}";
    assert_changes_with_absent(
        "Box.java",
        c_array_ret,
        "f()",
        &[("return_type", "String")],
        &["String f() { return null; }"],
        &["f()[]"],
    );

    // Multi-dimensional C-style return array `int f()[][]` -> `long[]`.
    let c_2d_array_ret = "\
class Box {
    int f()[][] { return null; }
}";
    assert_changes_with_absent(
        "Box.java",
        c_2d_array_ret,
        "f()",
        &[("return_type", "long[]")],
        &["long[] f() { return null; }"],
        &["f()[][]"],
    );

    // C-style return array -> `void` removes trailing `[]`.
    let c_array_to_void = "\
class Box {
    int f()[] { throw new RuntimeException(); }
}";
    assert_changes_with_absent(
        "Box.java",
        c_array_to_void,
        "f()",
        &[("return_type", "void")],
        &["void f() { throw new RuntimeException(); }"],
        &["f()[]"],
    );

    // Adding `throws` to a C-style array method places `throws` after `[]`.
    let c_array_throws = "\
class Box {
    int f()[] { return null; }
}";
    assert_changes(
        "Box.java",
        c_array_throws,
        "f()",
        &[("throws", "java.io.IOException")],
        &["int f()[] throws IOException {"],
    );
}

#[test]
fn java_parameter_modifiers_annotations_and_receiver_preserved() {
    // `final` and annotations survive rename, retype, and reorder.
    let mods_and_anns = "\
@interface Tag {}
class Box {
    void f(@Tag final int a, @Deprecated final String b) {}
    void use() { f(1, \"x\"); }
}";
    assert_changes(
        "Box.java",
        mods_and_anns,
        "f(@Tag",
        &[("parameters", "#1 CharSequence text, #0 long count")],
        &[
            "void f(@Deprecated final CharSequence text, @Tag final long count)",
            "f(\"x\", 1);",
        ],
    );

    // Explicit receiver parameter `Box this` stays first when value params reorder/add/remove.
    let with_receiver = "\
class Box {
    void f(Box this, final int a, String b) {}
    void use() { f(1, \"ok\"); }
}";
    assert_changes(
        "Box.java",
        with_receiver,
        "f(Box",
        &[("parameters", "#1 :label, #0 :num, boolean flag = true")],
        &[
            "void f(Box this, String label, final int num, boolean flag)",
            "f(\"ok\", 1, true);",
        ],
    );

    // Removing all value parameters keeps the explicit receiver parameter.
    assert_changes(
        "Box.java",
        with_receiver,
        "f(Box",
        &[("parameters", "")],
        &["void f(Box this)", "f();"],
    );
}

#[test]
fn java_parameter_c_style_array_and_vararg_transitions() {
    // Renaming a C-style array parameter keeps its trailing `[]`.
    let c_param = "\
class Box {
    void f(final int a[]) {}
    void use() { f(new int[]{1}); }
}";
    assert_changes(
        "Box.java",
        c_param,
        "f(final",
        &[("parameters", "#0 :nums")],
        &["void f(final int nums[])"],
    );

    // Retyping a C-style array parameter strips trailing `[]`.
    assert_changes_with_absent(
        "Box.java",
        c_param,
        "f(final",
        &[("parameters", "#0 Object a")],
        &["void f(final Object a)"],
        &["a[]"],
    );

    // Turning C-style array parameter into vararg moves `[]` onto type and appends `...`.
    assert_changes_with_absent(
        "Box.java",
        c_param,
        "f(final",
        &[("parameters", "#0 int[]... a")],
        &["void f(final int[]... a)"],
        &["a[]"],
    );

    // Non-vararg -> vararg preserves modifiers and annotations.
    let non_vararg = "\
class Box {
    void f(@Deprecated final String item) {}
    void use() { f(\"x\"); }
}";
    assert_changes(
        "Box.java",
        non_vararg,
        "f(@Deprecated",
        &[("parameters", "#0 String... items")],
        &["void f(@Deprecated final String... items)"],
    );

    // Vararg -> non-vararg array strips `...` and replaces type.
    let vararg_to_array = "\
class Box {
    void f(final String... items) {}
}";
    assert_changes_with_absent(
        "Box.java",
        vararg_to_array,
        "f(final",
        &[("parameters", "#0 String[] items")],
        &["void f(final String[] items)"],
        &["..."],
    );

    // Vararg -> plain non-vararg strips `...` without changing base type.
    assert_changes_with_absent(
        "Box.java",
        vararg_to_array,
        "f(final",
        &[("parameters", "#0 String items")],
        &["void f(final String items)"],
        &["..."],
    );

    // Adding a new vararg parameter.
    let add_vararg = "\
class Box {
    void f(int n) {}
    void use() { f(1); }
}";
    assert_changes(
        "Box.java",
        add_vararg,
        "f(int",
        &[("parameters", "#0, String... tags = \"a\"")],
        &["void f(int n, String... tags)", "f(1, \"a\");"],
    );
}

#[test]
fn java_throws_clause_add_replace_and_remove() {
    // Adding multiple exceptions to a method without throws.
    let no_throws = "\
class Box {
    void f() {}
}";
    assert_changes(
        "Box.java",
        no_throws,
        "f()",
        &[("throws", "java.io.IOException, java.sql.SQLException")],
        &[
            "import java.io.IOException;",
            "import java.sql.SQLException;",
            "void f() throws IOException, SQLException {}",
        ],
    );

    // Replacing existing throws list.
    let replace_throws = "\
import java.io.IOException;
class Box {
    void f() throws IOException {}
}";
    assert_changes_with_absent(
        "Box.java",
        replace_throws,
        "f()",
        &[("throws", "Exception")],
        &["void f() throws Exception {}"],
        &["throws IOException"],
    );

    // Removing throws list deletes preceding whitespace and `throws` keyword cleanly.
    assert_changes_with_absent(
        "Box.java",
        replace_throws,
        "f()",
        &[("throws", "")],
        &["void f() {}"],
        &["throws", "f()  {"],
    );
}

#[test]
fn java_javadoc_param_rename_remove_and_preserve_return() {
    let source = "\
class Calc {
    /**
     * Computes a combined value.
     *
     * @param left the first operand
     * @param middle unused middle value
     * @param right the last operand
     * @return the sum
     */
    int combine(int left, int middle, int right) {
        return left + right;
    }
}";
    // Rename `left` -> `first`, remove `middle`, keep `right`, add `scale`.
    assert_changes_with_absent(
        "Calc.java",
        source,
        "combine(int",
        &[("parameters", "#2, #0 :first, int scale = 1")],
        &[
            "@param first the first operand",
            "@param right the last operand",
            "@return the sum",
            "int combine(int right, int first, int scale)",
        ],
        &["@param left", "@param middle"],
    );

    // Constructor Javadoc `@param` also updates on rename and removal.
    let ctor_doc = "\
class Entry {
    /**
     * Creates an entry.
     * @param key the lookup key
     * @param obsolete unused
     */
    Entry(String key, int obsolete) {}
}";
    assert_changes_with_absent(
        "Entry.java",
        ctor_doc,
        "Entry(String",
        &[("parameters", "#0 :id")],
        &["@param id the lookup key", "Entry(String id)"],
        &["@param key", "@param obsolete"],
    );
}

#[test]
fn java_delegating_overload_preserves_indent_and_modifiers() {
    // Indented method delegates with matching indentation and modifiers.
    let method_src = "\
class Service {
    public static int compute(int a) {
        return a;
    }
    int call() { return compute(5); }
}";
    assert_changes(
        "Service.java",
        method_src,
        "compute(int",
        &[
            ("parameters", "#0, int bonus = 10"),
            ("keep_delegating_overload", "true"),
        ],
        &[
            "    public static int compute(int a, int bonus) {",
            "\n    public static int compute(int a) { return compute(a, 10); }",
            "return compute(5);",
        ],
    );

    // Constructor delegating overload uses `this(...)`.
    let ctor_src = "\
class Item {
    public Item(int id) {}
    Item make() { return new Item(1); }
}";
    assert_changes(
        "Item.java",
        ctor_src,
        "Item(int",
        &[
            ("parameters", "#0, String tag = \"none\""),
            ("keep_delegating_overload", "true"),
        ],
        &[
            "    public Item(int id, String tag) {}",
            "\n    public Item(int id) { this(id, \"none\"); }",
            "new Item(1)",
        ],
    );

    // Interface default method delegating overload stays `default`.
    let iface_src = "\
interface Greeter {
    default String greet(String name) { return name; }
}";
    assert_changes(
        "Greeter.java",
        iface_src,
        "greet(String",
        &[
            ("parameters", "#0, String prefix = \"hi\""),
            ("keep_delegating_overload", "true"),
        ],
        &[
            "default String greet(String name, String prefix)",
            "default String greet(String name) { return greet(name, \"hi\"); }",
        ],
    );

    // Removing a parameter whose `@param` contains an email or inline `{@link ...}` removes
    // the entire tag cleanly without leaving `@example.com` or `{@link ...}` fragments.
    let doc_src = "\
class DocBox {
    /** @param a email a@example.com see {@link DocBox} @param b keep */
    int f(int a, int b) { return b; }
}";
    assert_changes_with_absent(
        "DocBox.java",
        doc_src,
        "f(int",
        &[("parameters", "#1")],
        &["/** @param b keep */", "int f(int b)"],
        &["@example.com", "@link", "@param a"],
    );
}
