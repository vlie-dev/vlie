// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests covering `signature/delegate.rs`: delegating overload
//! generation for void and value-returning methods, C-style array return
//! dimensions, generics, constructors, static/abstract/interface methods,
//! annotation filtering, `throws` propagation, varargs, free-name shadowing,
//! and Kotlin caller/override interactions.

use rowan::{TextRange, TextSize};
use vlie_ide_change_signature::refactor_signature::options::{AccessModifier, ParameterChange};
use vlie_ide_change_signature::refactor_signature::{ChangeSignature, ChangeSignatureOptions};
use vlie_ide_edit::code_action_api::{CodeActionProvider, Refusal};
use vlie_ide_edit::transaction::TransactionError;

use super::{
    added, apply_options, apply_with_java_version, assert_changes, assert_refuses_reason, existing,
    workspace,
};

#[test]
fn void_value_returning_void_to_value_and_renamed_delegates() {
    let void_src = "class Box {\n    void log(String msg) {}\n    void use() { log(\"hi\"); }\n}";
    assert_changes(
        "Box.java",
        void_src,
        "log(String msg)",
        &[
            ("parameters", "#0, int level = 1"),
            ("keep_delegating_overload", "true"),
        ],
        &[
            "void log(String msg, int level) {}",
            "void log(String msg) { log(msg, 1); }",
            "void use() { log(\"hi\"); }",
        ],
    );

    let val_src = "\
class Box {
    int compute(int a) { return a * 2; }
    int use() { return compute(5); }
}";
    assert_changes(
        "Box.java",
        val_src,
        "compute(int a)",
        &[
            ("parameters", "#0, int scale = 1"),
            ("keep_delegating_overload", "true"),
        ],
        &[
            "int compute(int a, int scale)",
            "int compute(int a) { return compute(a, 1); }",
            "return compute(5);",
        ],
    );

    // Void -> value keeps the old `void` delegate and discards the result.
    let void_to_int = "\
class Box {
    void touch(int a) { throw new RuntimeException(); }
    void use() { touch(1); }
}";
    assert_changes(
        "Box.java",
        void_to_int,
        "touch(int a)",
        &[
            ("name", "touchAndCount"),
            ("return_type", "int"),
            ("keep_delegating_overload", "true"),
        ],
        &[
            "int touchAndCount(int a)",
            "void touch(int a) { touchAndCount(a); }",
            "void use() { touch(1); }",
        ],
    );

    // Renaming a value-returning method forwards from old name to new name.
    assert_changes(
        "Box.java",
        val_src,
        "compute(int a)",
        &[("name", "evaluate"), ("keep_delegating_overload", "true")],
        &[
            "int evaluate(int a) { return a * 2; }",
            "int compute(int a) { return evaluate(a); }",
            "return compute(5);",
        ],
    );
}

#[test]
fn c_style_array_return_dimensions_normalize_in_delegating_overload() {
    let one_dim = "\
class ArraysBox {
    int make(int n)[] { return new int[n]; }
    int[] use() { return make(3); }
}";
    assert_changes(
        "ArraysBox.java",
        one_dim,
        "make(int n)",
        &[
            ("parameters", "#0, int fill = 0"),
            ("keep_delegating_overload", "true"),
        ],
        &["int[] make(int n) { return make(n, 0); }"],
    );

    let two_dim = "\
class MatrixBox {
    String grid(int r)[][] { return new String[r][]; }
    String[][] use() { return grid(2); }
}";
    assert_changes(
        "MatrixBox.java",
        two_dim,
        "grid(int r)",
        &[
            ("parameters", "#0, int c = 4"),
            ("keep_delegating_overload", "true"),
        ],
        &["String[][] grid(int r) { return grid(r, 4); }"],
    );
}

#[test]
fn generic_methods_and_constructors_preserve_type_parameters_in_delegate() {
    let generic_method = "\
class Util {
    <T extends Number, U> T pick(T first, U second) { return first; }
    Integer use() { return pick(1, \"a\"); }
}";
    assert_changes(
        "Util.java",
        generic_method,
        "pick(T first",
        &[
            ("parameters", "#0, #1, boolean strict = false"),
            ("keep_delegating_overload", "true"),
        ],
        &[
            "<T extends Number, U> T pick(T first, U second, boolean strict)",
            "<T extends Number, U> T pick(T first, U second) { return pick(first, second, false); }",
        ],
    );

    let generic_ctor = "\
class Holder {
    <T> Holder(T value) {}
    static Holder make() { return new Holder(\"ok\"); }
}";
    assert_changes(
        "Holder.java",
        generic_ctor,
        "Holder(T value)",
        &[
            ("parameters", "#0, int version = 1"),
            ("keep_delegating_overload", "true"),
        ],
        &[
            "<T> Holder(T value, int version)",
            "<T> Holder(T value) { this(value, 1); }",
            "new Holder(\"ok\")",
        ],
    );
}

#[test]
fn constructor_delegating_overload_forwards_via_this_across_reorder_rename_and_drop() {
    let reorder_rename = "\
class Point {
    final int x;
    final String label;
    Point(int x, String label) { this.x = x; this.label = label; }
    static Point sample() { return new Point(1, \"p\"); }
}";
    let opts = ChangeSignatureOptions {
        parameters: Some(vec![
            ParameterChange::Existing {
                old_index: 1,
                new_type: None,
                new_name: Some("title".into()),
                is_vararg: None,
            },
            ParameterChange::Existing {
                old_index: 0,
                new_type: None,
                new_name: Some("coord".into()),
                is_vararg: None,
            },
            added("boolean", "visible", "true"),
        ]),
        keep_delegating_overload: true,
        ..Default::default()
    };
    let out = apply_options("Point.java", reorder_rename, "Point(int x", &opts).unwrap();
    assert!(
        out.contains("Point(String title, int coord, boolean visible)"),
        "{out}"
    );
    assert!(
        out.contains("Point(int x, String label) { this(label, x, true); }"),
        "{out}"
    );
    assert!(out.contains("new Point(1, \"p\")"), "{out}");

    let drop_param = "\
class Node {
    Node(int id, int unused) {}
    static Node make() { return new Node(7, 99); }
}";
    assert_changes(
        "Node.java",
        drop_param,
        "Node(int id",
        &[("parameters", "#0"), ("keep_delegating_overload", "true")],
        &[
            "Node(int id) {}",
            "Node(int id, int unused) { this(id); }",
            "new Node(7, 99)",
        ],
    );
}

#[test]
fn static_and_abstract_class_methods_generate_proper_delegating_overloads() {
    let static_src = "\
class MathUtil {
    public static int add(int a, int b) { return a + b; }
    static int use() { return add(1, 2); }
}";
    assert_changes(
        "MathUtil.java",
        static_src,
        "add(int a",
        &[
            ("parameters", "#0, #1, int bias = 0"),
            ("keep_delegating_overload", "true"),
        ],
        &[
            "public static int add(int a, int b, int bias)",
            "public static int add(int a, int b) { return add(a, b, 0); }",
            "return add(1, 2);",
        ],
    );

    // Abstract class method drops `abstract` on the delegating overload and
    // emits it only on the root, not on overriding subclasses.
    let abstract_src = "\
abstract class Base {
    protected abstract int compute(int a);
}
class Impl extends Base {
    @Override
    protected int compute(int a) { return a; }
}
class Use {
    int run(Base b) { return b.compute(4); }
}";
    let out = apply_options(
        "Base.java",
        abstract_src,
        "compute(int a)",
        &ChangeSignatureOptions {
            parameters: Some(vec![existing(0), added("int", "extra", "1")]),
            keep_delegating_overload: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        out.contains("protected abstract int compute(int a, int extra);"),
        "{out}"
    );
    assert!(
        out.contains("protected int compute(int a) { return compute(a, 1); }"),
        "{out}"
    );
    assert!(
        out.contains("protected int compute(int a, int extra) { return a; }"),
        "{out}"
    );
    assert_eq!(out.matches("{ return compute(a, 1); }").count(), 1, "{out}");
    assert!(out.contains("return b.compute(4);"), "{out}");
}

#[test]
fn interface_abstract_default_static_and_private_delegating_overloads() {
    let iface_abstract = "\
interface Api {
    int run(int a);
    void other();
}
class Impl implements Api {
    @Override public int run(int a) { return a; }
    @Override public void other() {}
}";
    assert_changes(
        "Api.java",
        iface_abstract,
        "run(int a)",
        &[
            ("parameters", "#0, int b = 0"),
            ("keep_delegating_overload", "true"),
        ],
        &[
            "int run(int a, int b);",
            "default int run(int a) { return run(a, 0); }",
            "public int run(int a, int b) { return a; }",
        ],
    );

    // Already-`default` does not emit `default default`.
    let iface_default = "interface Api { default int run(int a) { return a; } }";
    let def_out = apply_options(
        "Api.java",
        iface_default,
        "run(int a)",
        &ChangeSignatureOptions {
            parameters: Some(vec![existing(0), added("int", "b", "2")]),
            keep_delegating_overload: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        def_out.contains("default int run(int a) { return run(a, 2); }"),
        "{def_out}"
    );
    assert!(!def_out.contains("default default"), "{def_out}");

    // `static` stays `static`, `private` (Java 9+) stays `private`.
    let iface_static = "interface Api { static int make(int a) { return a; } }";
    assert_changes(
        "Api.java",
        iface_static,
        "make(int a)",
        &[
            ("parameters", "#0, int b = 3"),
            ("keep_delegating_overload", "true"),
        ],
        &["static int make(int a) { return make(a, 3); }"],
    );

    let iface_private = "\
interface Api {
    private int helper(int a) { return a; }
    default int entry() { return helper(1); }
}";
    let priv_out = apply_with_java_version(
        9,
        &[("Api.java", iface_private)],
        "helper(int a)",
        &ChangeSignatureOptions {
            parameters: Some(vec![existing(0), added("int", "b", "4")]),
            keep_delegating_overload: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        priv_out.contains("private int helper(int a) { return helper(a, 4); }"),
        "{priv_out}"
    );
    assert!(
        !priv_out.contains("default private") && !priv_out.contains("private default"),
        "{priv_out}"
    );
}

#[test]
fn annotations_on_root_preserve_custom_and_standard_non_override_annotations() {
    let src = "\
@interface CustomTag {}
@interface MyOverride {}
class Service {
    @Deprecated
    @CustomTag
    @MyOverride
    int work(int a) { return a; }
}";
    let out = apply_options(
        "Service.java",
        src,
        "work(int a)",
        &ChangeSignatureOptions {
            parameters: Some(vec![existing(0), added("int", "b", "0")]),
            keep_delegating_overload: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(out.matches("@Deprecated").count(), 2, "{out}");
    assert_eq!(out.matches("@CustomTag").count(), 2, "{out}");
    assert_eq!(out.matches("@MyOverride").count(), 2, "{out}");
}

#[test]
fn delegating_throws_preserves_existing_merges_new_and_propagates_default_throws() {
    let merge_src = "\
class ErrA extends Exception {}
class ErrB extends Exception {}
class Worker {
    void run(int a) throws ErrA {}
    void use() throws ErrA, ErrB { run(1); }
}";
    let merged = apply_options(
        "Worker.java",
        merge_src,
        "run(int a)",
        &ChangeSignatureOptions {
            parameters: Some(vec![existing(0), added("int", "b", "0")]),
            throws: Some(vec!["ErrA".into(), "ErrB".into()]),
            keep_delegating_overload: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        merged.contains("void run(int a) throws ErrA, ErrB { run(a, 0); }"),
        "{merged}"
    );

    // Removing `ErrA` from the new signature still preserves `throws ErrA` on the delegate.
    let remove_src = "\
class ErrA extends Exception {}
class Worker {
    void run(int a) throws ErrA {}
    void use() { try { run(1); } catch (ErrA e) {} }
}";
    let removed = apply_options(
        "Worker.java",
        remove_src,
        "run(int a)",
        &ChangeSignatureOptions {
            parameters: Some(vec![existing(0), added("int", "b", "0")]),
            throws: Some(vec![]),
            keep_delegating_overload: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(removed.contains("void run(int a, int b) {}"), "{removed}");
    assert!(
        removed.contains("void run(int a) throws ErrA { run(a, 0); }"),
        "{removed}"
    );

    // Checked exception thrown by the default expression is added unless already covered.
    let default_throws_src = "\
class InitErr extends Exception {}
class Worker {
    static int makeDefault() throws InitErr { return 1; }
    void run(int a) {}
    void use() throws InitErr { run(1); }
}";
    let def_thrown = apply_options(
        "Worker.java",
        default_throws_src,
        "run(int a)",
        &ChangeSignatureOptions {
            parameters: Some(vec![existing(0), added("int", "b", "makeDefault()")]),
            keep_delegating_overload: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        def_thrown.contains("void run(int a) throws InitErr { run(a, Worker.makeDefault()); }"),
        "{def_thrown}"
    );

    let covered_src = "\
class InitErr extends Exception {}
class Worker {
    static int makeDefault() throws InitErr { return 1; }
    void run(int a) throws Exception {}
    void use() throws Exception { run(1); }
}";
    let covered = apply_options(
        "Worker.java",
        covered_src,
        "run(int a)",
        &ChangeSignatureOptions {
            parameters: Some(vec![existing(0), added("int", "b", "makeDefault()")]),
            keep_delegating_overload: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        covered.contains("void run(int a) throws Exception { run(a, Worker.makeDefault()); }"),
        "{covered}"
    );
}

#[test]
fn vararg_forwarding_and_empty_default_vararg_in_delegate() {
    let log_src = "class Log {\n    void emit(String msg) {}\n    void use() { emit(\"ok\"); }\n}";
    let out_empty = apply_options(
        "Log.java",
        log_src,
        "emit(String msg)",
        &ChangeSignatureOptions {
            name: Some("emitAll".into()),
            parameters: Some(vec![
                existing(0),
                ParameterChange::Added {
                    ty: "Object".into(),
                    name: "args".into(),
                    default_value: "".into(),
                    is_vararg: true,
                },
            ]),
            keep_delegating_overload: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        out_empty.contains("void emitAll(String msg, Object... args)"),
        "{out_empty}"
    );
    assert!(
        out_empty.contains("void emit(String msg) { emitAll(msg); }"),
        "{out_empty}"
    );

    assert_changes(
        "Log.java",
        log_src,
        "emit(String msg)",
        &[
            ("name", "emitWith"),
            ("parameters", "#0, int... codes = 0"),
            ("keep_delegating_overload", "true"),
        ],
        &[
            "void emitWith(String msg, int... codes)",
            "void emit(String msg) { emitWith(msg, 0); }",
        ],
    );

    let to_vararg =
        "class Joiner {\n    void join(String s) {}\n    void use() { join(\"a\"); }\n}";
    assert_changes(
        "Joiner.java",
        to_vararg,
        "join(String s)",
        &[
            ("name", "joinAll"),
            ("parameters", "#0 String... s"),
            ("keep_delegating_overload", "true"),
        ],
        &[
            "void joinAll(String... s)",
            "void join(String s) { joinAll(s); }",
        ],
    );

    let from_vararg =
        "class Joiner {\n    void join(String... s) {}\n    void use() { join(\"a\", \"b\"); }\n}";
    assert_changes(
        "Joiner.java",
        from_vararg,
        "join(String... s)",
        &[
            ("name", "joinArray"),
            ("parameters", "#0 String[] s"),
            ("keep_delegating_overload", "true"),
        ],
        &[
            "void joinArray(String[] s)",
            "void join(String... s) { joinArray(s); }",
        ],
    );
}

#[test]
fn default_expr_shadowing_old_parameter_refuses_and_cross_package_imports_added() {
    let shadowed = "class Box {\n    int a = 10;\n    void run(int a) {}\n}";
    assert_refuses_reason(
        "Box.java",
        shadowed,
        "run(int a)",
        &[
            ("parameters", "#0, int extra = a"),
            ("keep_delegating_overload", "true"),
        ],
        "a",
    );

    let cross_pkg = "\
package p;
public class Service { public void run(int a) {} }
// file: q/Tag.java
package q;
public class Tag { public Tag() {} }";
    let out = apply_options(
        "p/Service.java",
        cross_pkg,
        "run(int a)",
        &ChangeSignatureOptions {
            parameters: Some(vec![existing(0), added("q.Tag", "tag", "new q.Tag()")]),
            keep_delegating_overload: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(out.contains("import q.Tag;"), "{out}");
    assert!(
        out.contains("public void run(int a) { run(a, new Tag()); }"),
        "{out}"
    );
}

#[test]
fn access_narrowing_with_delegate_and_kotlin_callers_overrides_and_non_targets() {
    let cross_lang = "\
package p;
public class Api { public int work(int a) { return a; } }
// file: q/JavaCaller.java
package q;
import p.Api;
public class JavaCaller { int call(Api api) { return api.work(1); } }
// file: q/KtCaller.kt
package q
import p.Api
fun callKt(api: Api): Int = api.work(2)";
    let narrow_delegate = ChangeSignatureOptions {
        access: Some(AccessModifier::Private),
        parameters: Some(vec![existing(0), added("int", "b", "0")]),
        keep_delegating_overload: true,
        ..Default::default()
    };
    let out = apply_options("p/Api.java", cross_lang, "work(int a)", &narrow_delegate).unwrap();
    assert!(out.contains("private int work(int a, int b)"), "{out}");
    assert!(
        out.contains("public int work(int a) { return work(a, 0); }"),
        "{out}"
    );
    assert!(out.contains("return api.work(1);"), "{out}");
    assert!(
        out.contains("fun callKt(api: Api): Int = api.work(2)"),
        "{out}"
    );

    // Kotlin overrides (both expression and block bodies) update `super` calls
    // while non-`super` Kotlin callers keep calling the Java delegate.
    let kt_override = "\
package p;
public class Base {
    public int calc(int a) { return a; }
    public void notifyAllItems(int a) {}
}
// file: q/Sub.kt
package q
import p.Base
class Sub : Base() {
    override fun calc(a: Int): Int = super.calc(a) + 1
    override fun notifyAllItems(a: Int) { super.notifyAllItems(a) }
}
fun caller(b: Base): Int = b.calc(5)";
    let calc_out = apply_options(
        "p/Base.java",
        kt_override,
        "calc(int a)",
        &ChangeSignatureOptions {
            parameters: Some(vec![existing(0), added("int", "bias", "10")]),
            keep_delegating_overload: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        calc_out.contains("override fun calc(a: Int, bias: Int): Int = super.calc(a, 10) + 1"),
        "{calc_out}"
    );
    assert!(
        calc_out.contains("fun caller(b: Base): Int = b.calc(5)"),
        "{calc_out}"
    );

    // Kotlin-declared functions (extension, default-value, top-level) are not offered.
    let kt_only =
        "fun String.shout(prefix: String = \"!\"): String = prefix + this\nfun plain(x: Int) {}";
    let kt_writer = workspace("Ext.kt", kt_only);
    let kt_db = kt_writer.test_db().db();
    let kt_file = kt_writer.source_file(0);
    for needle in ["shout(", "plain("] {
        let off = TextSize::try_from(kt_only.find(needle).unwrap()).unwrap();
        assert!(
            ChangeSignature
                .offer_range(kt_db, kt_file, TextRange::empty(off))
                .is_empty()
        );
    }

    // Clash with existing overload refuses with `Refusal::SignatureTaken`.
    let dup = "class Dup {\n    void f(int a) {}\n    void f(int a, int b) {}\n}";
    assert_eq!(
        apply_options(
            "Dup.java",
            dup,
            "f(int a)",
            &ChangeSignatureOptions {
                parameters: Some(vec![existing(0), added("int", "b", "0")]),
                keep_delegating_overload: true,
                ..Default::default()
            },
        ),
        Err(TransactionError::Refused(Refusal::SignatureTaken))
    );
}
