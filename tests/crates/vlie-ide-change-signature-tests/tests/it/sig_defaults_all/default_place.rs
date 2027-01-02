// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests covering `default_place.rs` and `default_members.rs`:
//! member visibility across classes/packages/subclasses/nested classes,
//! static member qualification, receiver availability, variable shadowing,
//! Java release language gates, and class-library availability.

use super::{assert_changes, assert_refuses, change_at_releases};
use vlie_ide_edit::transaction::TransactionError;

#[test]
fn private_static_member_allowed_only_for_same_class_and_nested_class_callers() {
    let same_and_nested = "\
package p;
public class Owner {
    private static final int SECRET = 42;
    private static int secretFn() { return 7; }
    private static class Hidden {
        private Hidden() {}
    }
    public void f() {}
    void ownCall() { f(); }
    static void staticCall(Owner o) { o.f(); }
    static class Nested {
        void nestedCall(Owner o) { o.f(); }
    }
    class Inner {
        void innerCall() { f(); }
    }
}";
    for (param, expected) in [
        ("int x = SECRET", "o.f(Owner.SECRET);"),
        ("int x = secretFn()", "o.f(Owner.secretFn());"),
        ("Hidden h = new Hidden()", "o.f(new Hidden());"),
    ] {
        assert_changes(
            "p/Owner.java",
            same_and_nested,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }

    let with_sibling = format!(
        "{same_and_nested}\n\
         // file: p/Sibling.java\n\
         package p;\n\
         class Sibling {{ void call(Owner o) {{ o.f(); }} }}"
    );
    for param in [
        "int x = SECRET",
        "int x = secretFn()",
        "Owner.Hidden h = new Owner.Hidden()",
    ] {
        assert_refuses(
            "p/Owner.java",
            &with_sibling,
            "f()",
            &[("parameters", param)],
            "can't access",
        );
    }
}

#[test]
fn package_private_member_allowed_in_same_package_and_refused_across_packages() {
    let same_pkg = "\
package p;
public class Owner {
    static final int PKG_VAL = 9;
    static int pkgFn() { return 3; }
    static class PkgBox {
        PkgBox() {}
    }
    public void f() {}
}
// file: p/Peer.java
package p;
class Peer {
    void call(Owner o) { o.f(); }
}
// file: p/KtPeer.kt
package p
fun call(o: Owner) = o.f()";

    for (param, java_exp, kt_exp) in [
        (
            "int x = PKG_VAL",
            "o.f(Owner.PKG_VAL);",
            "o.f(Owner.PKG_VAL)",
        ),
        (
            "int x = pkgFn()",
            "o.f(Owner.pkgFn());",
            "o.f(Owner.pkgFn())",
        ),
        (
            "Owner.PkgBox b = new Owner.PkgBox()",
            "PkgBox());",
            "PkgBox())",
        ),
    ] {
        assert_changes(
            "p/Owner.java",
            same_pkg,
            "f()",
            &[("parameters", param)],
            &[java_exp, kt_exp],
        );
    }

    let other_pkg_java = "\
package p;
public class Owner {
    static final int PKG_VAL = 9;
    static int pkgFn() { return 3; }
    public void f() {}
}
// file: q/Outside.java
package q;
import p.Owner;
public class Outside {
    void call(Owner o) { o.f(); }
}";
    for param in ["int x = PKG_VAL", "int x = pkgFn()"] {
        assert_refuses(
            "p/Owner.java",
            other_pkg_java,
            "f()",
            &[("parameters", param)],
            "can't access",
        );
    }

    let other_pkg_kt = "\
package p;
public class Owner {
    static final int PKG_VAL = 9;
    public void f() {}
}
// file: q/Outside.kt
package q
import p.Owner
fun call(o: Owner) = o.f()";
    assert_refuses(
        "p/Owner.java",
        other_pkg_kt,
        "f()",
        &[("parameters", "int x = PKG_VAL")],
        "can't access",
    );
}

#[test]
fn protected_static_member_allowed_in_subclass_and_refused_in_unrelated_package() {
    let sub_pkg = "\
package p;
public class Base {
    protected static final int PROT_VAL = 11;
    protected static int protFn() { return 12; }
    public void f() {}
}
// file: q/Sub.java
package q;
import p.Base;
public class Sub extends Base {
    void call() { f(); }
    static void callOn(Base b) { b.f(); }
}";
    assert_changes(
        "p/Base.java",
        sub_pkg,
        "f()",
        &[("parameters", "int x = PROT_VAL")],
        &["f(Base.PROT_VAL);", "b.f(Base.PROT_VAL);"],
    );
    assert_changes(
        "p/Base.java",
        sub_pkg,
        "f()",
        &[("parameters", "int x = protFn()")],
        &["f(Base.protFn());", "b.f(Base.protFn());"],
    );

    let unrelated_pkg = "\
package p;
public class Base {
    protected static final int PROT_VAL = 11;
    protected static int protFn() { return 12; }
    public void f() {}
}
// file: q/Stranger.java
package q;
import p.Base;
public class Stranger {
    void call(Base b) { b.f(); }
}";
    for param in ["int x = PROT_VAL", "int x = protFn()"] {
        assert_refuses(
            "p/Base.java",
            unrelated_pkg,
            "f()",
            &[("parameters", param)],
            "can't access",
        );
    }
}

#[test]
fn private_instance_member_accessed_through_value_is_refused_outside_class() {
    let src = "\
package p;
public class Holder {
    public static final Holder INSTANCE = new Holder();
    private int hiddenField = 1;
    private int hiddenMethod() { return 2; }
    int pkgField = 3;
    int pkgMethod() { return 4; }
    public void f() {}
}
// file: p/Peer.java
package p;
class Peer {
    void call(Holder h) { h.f(); }
}";
    assert_refuses(
        "p/Holder.java",
        src,
        "f()",
        &[("parameters", "int x = INSTANCE.hiddenField")],
        "can't access",
    );
    assert_refuses(
        "p/Holder.java",
        src,
        "f()",
        &[("parameters", "int x = INSTANCE.hiddenMethod()")],
        "can't access",
    );
    // Package-private instance members on INSTANCE are accessible from same package.
    assert_changes(
        "p/Holder.java",
        src,
        "f()",
        &[("parameters", "int x = INSTANCE.pkgField")],
        &["h.f(Holder.INSTANCE.pkgField);"],
    );
    assert_changes(
        "p/Holder.java",
        src,
        "f()",
        &[("parameters", "int x = INSTANCE.pkgMethod()")],
        &["h.f(Holder.INSTANCE.pkgMethod());"],
    );
}

#[test]
fn private_constructor_refused_for_external_caller_but_public_succeeds() {
    let src = "\
package p;
public class Factory {
    public static class Token {
        private Token(int n) {}
        public Token() {}
    }
    public void f() {}
}
// file: q/Client.java
package q;
import p.Factory;
public class Client {
    void call(Factory f) { f.f(); }
}";
    assert_refuses(
        "p/Factory.java",
        src,
        "f()",
        &[("parameters", "Factory.Token t = new Factory.Token(1)")],
        "can't access",
    );
    assert_changes(
        "p/Factory.java",
        src,
        "f()",
        &[("parameters", "Factory.Token t = new Factory.Token()")],
        &["Token());"],
    );
}

#[test]
fn inherited_static_method_qualifies_with_declaring_subclass() {
    let src = "\
package p;
class HiddenSuper {
    public static int helper() { return 5; }
}
public class PublicSub extends HiddenSuper {
    public void f() {}
}
// file: q/Client.java
package q;
import p.PublicSub;
public class Client {
    void call(PublicSub s) { s.f(); }
}";
    assert_changes(
        "p/PublicSub.java",
        src,
        "f()",
        &[("parameters", "int x = helper()")],
        &["s.f(PublicSub.helper());"],
    );
}

#[test]
fn static_imported_field_and_method_qualify_with_owner_class_at_callers() {
    let src = "\
package p;
import static p.Consts.DEFAULT_SIZE;
import static p.Consts.build;
public class Service {
    public void f() {}
}
// file: p/Consts.java
package p;
public class Consts {
    public static final int DEFAULT_SIZE = 16;
    public static String build() { return \"ok\"; }
}
// file: q/Client.java
package q;
import p.Service;
public class Client {
    void call(Service s) { s.f(); }
}";
    assert_changes(
        "p/Service.java",
        src,
        "f()",
        &[("parameters", "int n = DEFAULT_SIZE")],
        &["import p.Consts;", "s.f(Consts.DEFAULT_SIZE);"],
    );
    assert_changes(
        "p/Service.java",
        src,
        "f()",
        &[("parameters", "String tag = build()")],
        &["import p.Consts;", "s.f(Consts.build());"],
    );
}

#[test]
fn dotted_nested_class_and_enum_names_resolve_across_packages() {
    let src = "\
package p;
public class Api {
    public void f() {}
}
// file: p/Outer.java
package p;
public class Outer {
    public static class Mid {
        public static class Leaf {
            public static final int VALUE = 99;
            public static Leaf create() { return new Leaf(); }
        }
    }
    public enum Level { LOW, HIGH }
}
// file: q/Client.java
package q;
import p.Api;
public class Client {
    void call(Api a) { a.f(); }
}
// file: q/KtClient.kt
package q
import p.Api
fun call(a: Api) = a.f()";

    assert_changes(
        "p/Api.java",
        src,
        "f()",
        &[("parameters", "int v = p.Outer.Mid.Leaf.VALUE")],
        &["Leaf.VALUE);", "Leaf.VALUE)"],
    );
    assert_changes(
        "p/Api.java",
        src,
        "f()",
        &[(
            "parameters",
            "p.Outer.Mid.Leaf leaf = p.Outer.Mid.Leaf.create()",
        )],
        &["Leaf.create());", "Leaf.create())"],
    );
    assert_changes(
        "p/Api.java",
        src,
        "f()",
        &[("parameters", "p.Outer.Level lvl = p.Outer.Level.HIGH")],
        &["Level.HIGH);", "Level.HIGH)"],
    );
}

#[test]
fn this_and_instance_members_refused_at_both_static_and_instance_call_sites() {
    let src = "\
package p;
public class Node {
    int instanceField = 1;
    int instanceMethod() { return 2; }
    public void f() {}
    void instanceCaller() { f(); }
    static void staticCaller(Node n) { n.f(); }
}";
    assert_refuses(
        "p/Node.java",
        src,
        "f()",
        &[("parameters", "int x = instanceField")],
        "is no static field of `Node`",
    );
    assert_refuses(
        "p/Node.java",
        src,
        "f()",
        &[("parameters", "int x = Node.instanceField")],
        "has no static field `instanceField`",
    );
    assert_refuses(
        "p/Node.java",
        src,
        "f()",
        &[("parameters", "int x = instanceMethod()")],
        "has no static method `instanceMethod`",
    );
    assert_refuses(
        "p/Node.java",
        src,
        "f()",
        &[("parameters", "int x = Node.instanceMethod()")],
        "has no static method `instanceMethod`",
    );
    assert_refuses(
        "p/Node.java",
        src,
        "f()",
        &[("parameters", "Node n = this")],
        "can't be checked",
    );
}

#[test]
fn default_member_parameter_resolution_widens_args_for_kotlin_callers() {
    let src = "\
package p;
public class MathUtil {
    public static int combine(double a, long b) { return (int) (a + b); }
    public static int sum(int... values) { return values.length; }
    public void f() {}
}
// file: q/Use.kt
package q
import p.MathUtil
fun call(m: MathUtil) = m.f()";
    assert_changes(
        "p/MathUtil.java",
        src,
        "f()",
        &[("parameters", "int x = combine(1, 2)")],
        &["m.f(MathUtil.combine(1.0, 2))"],
    );
    assert_changes(
        "p/MathUtil.java",
        src,
        "f()",
        &[("parameters", "int x = sum(1, 2, 3)")],
        &["m.f(MathUtil.sum(1, 2, 3))"],
    );
}

#[test]
fn variable_name_collisions_refuse_for_params_locals_loops_catch_and_patterns() {
    let with_local = "\
package p;
import java.util.function.Function;
public class S {
    public static Object ANY = \"a\";
    public void f() {}
    void callerWithLocal() {
        int v = 1;
        f();
    }
}";
    // Lambda parameter collides with local `v`.
    assert_refuses(
        "p/S.java",
        with_local,
        "f()",
        &[("parameters", "Function<String, String> fn = v -> v")],
        "already has a variable `v`",
    );
    // Block-lambda local variable collides with local `v`.
    assert_refuses(
        "p/S.java",
        with_local,
        "f()",
        &[(
            "parameters",
            "Function<String, String> fn = s -> { String v = s; return v; }",
        )],
        "already has a variable `v`",
    );
    // `instanceof` pattern variable collides with local `v`.
    assert_refuses(
        "p/S.java",
        with_local,
        "f()",
        &[(
            "parameters",
            "boolean ok = ANY instanceof String v && v.isEmpty()",
        )],
        "already has a variable `v`",
    );

    // For-loop variable collision.
    let with_loop = "\
package p;
import java.util.function.Function;
public class S {
    public void f() {}
    void callerInLoop() {
        for (int i = 0; i < 3; i++) {
            f();
        }
    }
}";
    assert_refuses(
        "p/S.java",
        with_loop,
        "f()",
        &[("parameters", "Function<String, String> fn = i -> i")],
        "already has a variable `i`",
    );

    // Catch parameter collision.
    let with_catch = "\
package p;
import java.util.function.Function;
public class S {
    public void f() {}
    void callerInCatch() {
        try {
        } catch (RuntimeException ex) {
            f();
        }
    }
}";
    assert_refuses(
        "p/S.java",
        with_catch,
        "f()",
        &[("parameters", "Function<String, String> fn = ex -> ex")],
        "already has a variable `ex`",
    );
}

#[test]
fn unnamed_lambda_param_and_field_initializer_caller_avoid_false_collisions() {
    let src = "\
package p;
import java.util.function.Function;
public class S {
    public static int f() { return 0; }
    int fieldInit = f();
    void unrelatedMethod(int s) {
        int t = s;
    }
    void caller(int s) {
        f();
    }
}";
    // Unnamed `_` does not collide with any variable in `caller`.
    assert_changes(
        "p/S.java",
        src,
        "f()",
        &[("parameters", "Function<String, String> fn = _ -> \"ok\"")],
        &["f(_ -> \"ok\")"],
    );

    // A caller in a field initializer has no method-local variables in scope.
    let field_only = "\
package p;
import java.util.function.Function;
public class S {
    public static int f() { return 0; }
    int fieldInit = f();
    void unrelated(int s) {}
}";
    assert_changes(
        "p/S.java",
        field_only,
        "f()",
        &[("parameters", "Function<String, String> fn = s -> s")],
        &["int fieldInit = f(s -> s);"],
    );
}

const RELEASE_HOST: &str = "\
package p;
import java.util.*;
import java.util.function.*;
public class Host {
    public static Object ANY = \"a\";
    public static String TEXT = \"a\";
    public static ArrayList<String> LIST = new ArrayList<>();
    public void f() {}
}";

const RELEASE_CALLER: &str = "\
package q;
public class Use {
    void go(p.Host h) { h.f(); }
}";

#[test]
fn language_version_gates_refuse_newer_java_syntax_at_older_caller() {
    for (added, too_old, supported) in [
        ("String x = \"\"\"\n  hello\"\"\"", 11, 17),
        ("String x = \"a\\sb\"", 11, 17),
        ("BinaryOperator<String> x = (var a, var b) -> a", 8, 11),
        (
            "Supplier<String> x = () -> { var v = \"ok\"; return v; }",
            8,
            11,
        ),
        ("boolean x = ANY instanceof String s && s.isEmpty()", 11, 17),
        ("boolean x = LIST instanceof List<String>", 11, 17),
        ("boolean x = TEXT instanceof String s", 17, 21),
        ("Function<String, String> x = _ -> \"x\"", 21, 22),
    ] {
        let older = [
            ("p/Host.java", RELEASE_HOST, 25),
            ("q/Use.java", RELEASE_CALLER, too_old),
        ];
        match change_at_releases(&older, added) {
            Err(error @ TransactionError::Refused(_)) => {
                let msg = error.to_string();
                assert!(
                    msg.contains(&format!("Java {too_old}")) && msg.contains("q/Use.java"),
                    "{added}: unexpected refusal `{msg}`"
                );
            }
            other => panic!("{added} at Java {too_old}: expected refusal, got {other:?}"),
        }

        let newer = [
            ("p/Host.java", RELEASE_HOST, 25),
            ("q/Use.java", RELEASE_CALLER, supported),
        ];
        let texts = change_at_releases(&newer, added)
            .unwrap_or_else(|e| panic!("{added} at Java {supported}: {e}"));
        assert!(!texts[1].contains("h.f()"), "{texts:?}");
    }
}

#[test]
fn class_library_availability_checks_types_and_members_per_caller_release() {
    for (added, too_old, supported) in [
        ("List<String> x = List.of(\"a\")", 8, 11),
        ("boolean x = \"\".isBlank()", 8, 11),
        ("Function<String, String> x = String::strip", 8, 11),
        ("boolean x = Optional.empty().isEmpty()", 8, 11),
        ("Object x = StackWalker.getInstance()", 8, 11),
    ] {
        let older = [
            ("p/Host.java", RELEASE_HOST, 25),
            ("q/Use.java", RELEASE_CALLER, too_old),
        ];
        match change_at_releases(&older, added) {
            Err(error @ TransactionError::Refused(_)) => {
                let msg = error.to_string();
                assert!(
                    msg.contains("q/Use.java"),
                    "{added}: expected caller path in `{msg}`"
                );
            }
            other => panic!("{added} at Java {too_old}: expected refusal, got {other:?}"),
        }

        let newer = [
            ("p/Host.java", RELEASE_HOST, 25),
            ("q/Use.java", RELEASE_CALLER, supported),
        ];
        change_at_releases(&newer, added)
            .unwrap_or_else(|e| panic!("{added} at Java {supported}: {e}"));
    }
}

#[test]
fn older_caller_accepts_java_8_compatible_lambda_and_static_members() {
    let files = [
        ("p/Host.java", RELEASE_HOST, 25),
        ("q/Use.java", RELEASE_CALLER, 8),
    ];
    let texts = change_at_releases(&files, "Supplier<String> x = () -> TEXT")
        .expect("Java 8 caller accepts Java 8 lambda");
    assert!(texts[1].contains("h.f(() -> Host.TEXT);"), "{texts:?}");
}

#[test]
fn nested_class_caller_in_other_package_respects_protected_and_package_rules() {
    let src = "\
package p;
public class Base {
    protected static final int P = 1;
    static final int PKG = 2;
    public void f() {}
}
// file: q/OuterSub.java
package q;
import p.Base;
public class OuterSub extends Base {
    class Inner {
        void call(Base b) { b.f(); }
    }
}";
    assert_changes(
        "p/Base.java",
        src,
        "f()",
        &[("parameters", "int x = P")],
        &["b.f(Base.P);"],
    );
    assert_refuses(
        "p/Base.java",
        src,
        "f()",
        &[("parameters", "int x = PKG")],
        "can't access",
    );
}
