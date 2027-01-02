// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which declarations a Javadoc reference sees: through imports, supertypes,
//! static declarations and the forms a declaration can be written in. Each
//! expected target is the one javac 27's `DocTrees.getElement` gives.

use crate::support::{assert_in, assert_named, workspace};

/// The list a reference writes is compared with the types a declaration
/// gives its parameters, however it writes them.
#[test]
fn a_parameter_is_read_from_every_form_of_its_declaration() {
    assert_named(
        r#"class A {
    /** {@link #recv()} {@link #recv(A)} {@link #recv(int)} {@link #dims(int[])} {@link #dims(int)}
     * {@link #dims(int[][])} {@link #ann(String)} {@link #ann(java.util.List)} {@link #ret()}
     * {@link #fin(int)} {@link In#In(int)} {@link In#In(A,int)} */
    int a;
    void recv(A this) {}
    void dims(int one[]) {}
    void dims(int[] two[]) {}
    void ann(@N String text) {}
    void ann(java.util.@N List<@N String> list) {}
    int ret()[] { return null; }
    void fin(final int a) {}
    class In { In(A A.this, int x) {} }
    @interface N {}
}"#,
        &[
            ("#recv()", "method A.recv()"),
            ("#recv(A)", "unresolved"),
            ("#recv(int)", "unresolved"),
            ("#dims(int[])", "method A.dims(one)"),
            ("#dims(int)", "unresolved"),
            ("#dims(int[][])", "method A.dims(two)"),
            ("#ann(String)", "method A.ann(text)"),
            ("#ann(java.util.List)", "method A.ann(list)"),
            ("#ret()", "method A.ret()"),
            ("#fin(int)", "method A.fin(a)"),
            ("In#In(int)", "method A.In.<init>(x)"),
            ("In#In(A,int)", "unresolved"),
        ],
    );
}

/// A private member is found as any other is, and a private type is no
/// member of a class below.
#[test]
fn a_private_member_is_named_and_a_private_type_is_not_inherited() {
    assert_named(
        r#"class Base {
    private int priv; private void pm() {} private static class PC {} static void sm() {}
    private Base(int a) {}
    class Deep { int d; }
}
interface Face {
    int K = 1; static void s() {} private void p() {} default void d() {} class Nest {}
}
class B extends Base implements Face {
    /** {@link #priv} {@link #pm()} {@link Base#priv} {@link Base#pm()} {@link Base.PC} {@link PC}
     * {@link B.PC} {@link #sm()} {@link Base#Base(int)} {@link #K} {@link #s()} {@link Face#s()}
     * {@link #p()} {@link #d()} {@link Deep} {@link B.Deep} {@link B.Deep#d} {@link B.Nest}
     * {@link Nest} {@link B.B} {@link Base.B} */
    int x;
}"#,
        &[
            ("#priv", "field Base.priv"),
            ("#pm()", "method Base.pm()"),
            ("Base#priv", "field Base.priv"),
            ("Base#pm()", "method Base.pm()"),
            ("Base.PC", "type Base.PC"),
            ("PC", "not in scope"),
            ("B.PC", "not in scope"),
            ("#sm()", "method Base.sm()"),
            ("Base#Base(int)", "method Base.<init>(a)"),
            ("#K", "field Face.K"),
            ("#s()", "method Face.s()"),
            ("Face#s()", "method Face.s()"),
            ("#p()", "method Face.p()"),
            ("#d()", "method Face.d()"),
            ("Deep", "type Base.Deep"),
            ("B.Deep", "type Base.Deep"),
            ("B.Deep#d", "field Base.Deep.d"),
            ("B.Nest", "type Face.Nest"),
            ("Nest", "type Face.Nest"),
            ("B.B", "not in scope"),
            ("Base.B", "not in scope"),
        ],
    );
}

/// The type variables of a class are out of scope in its static members and
/// static types, where the name is still the full one of a class of the
/// unnamed package.
#[test]
fn a_static_declaration_hides_the_type_variables_around_it() {
    assert_named(
        r#"class T { int outer; }
class E<T> {
    /** {@link T} {@link T#outer} {@link #take(T)} */
    static int sf;
    /** {@link T} */
    int f;
    /** {@link T} {@link M} */
    static <M> void sm() {}
    /** {@link T} */
    static class Nested { class Deeper { /** {@link T} */ int y; } }
    /** {@link T} */
    class Inner { /** {@link T} */ int y; }
    /** {@link T} */
    interface Face {}
    /** {@link T} */
    enum Color { /** {@link T} */ ONE }
    static class Own<T extends Runnable> { /** {@link T#run()} */ int y; }
    static void take(Object any) {}
}
interface I<T> {
    /** {@link T} */
    int K = 1;
    /** {@link T} */
    void m();
    /** {@link T} */
    class C {}
    /** {@link T} */
    static void s() {}
    /** {@link T} */
    default void d() {}
}"#,
        &[
            ("T", "type T"),
            ("T#outer", "field T.outer"),
            ("#take(T)", "method E.take(any)"),
            ("T", "variable T of Object"),
            ("T", "type T"),
            ("M", "variable M of Object"),
            ("T", "type T"),
            ("T", "type T"),
            ("T", "variable T of Object"),
            ("T", "variable T of Object"),
            ("T", "type T"),
            ("T", "type T"),
            ("T", "type T"),
            ("T#run()", "method Runnable.run()"),
            ("T", "type T"),
            ("T", "variable T of Object"),
            ("T", "type T"),
            ("T", "type T"),
            ("T", "variable T of Object"),
        ],
    );
}

/// What a static declaration hides names no class further out either, and as
/// a parameter type it is any type. An inner class of a generic class is
/// hidden as the type variables are.
#[test]
fn a_hidden_name_is_that_of_no_class_around() {
    assert_named(
        r#"package p;
class In { int top; }
class T { int top; }
class Out {
    static class In { int out; }
    static class T { int out; }
    static class A<T, String> {
        class In { int q; class Deep {} static class Side {} }
        static class Nest<Y> { class Gen {} }
        void take(In in) {} void var(T t) {} void other(Integer i) {}
        /** {@link In} {@link In#q} {@link In#out} {@link #take(In)} {@link T} {@link T#out}
         * {@link #var(T)} {@link #other(T)} {@link #other(In)} {@link #other(In[])} {@link String}
         * {@link p.In} {@link p.T} {@link A.In} {@link A.In#q} {@link Out.In#out} {@link T.Gone}
         * {@link In.Deep} {@link In.Side} {@link A.In.Deep} {@link Nest.Gen} {@link Nest<In>}
         * {@link Nest<T>} {@link A<Integer,Integer>.In} {@link In[]} */
        static int s;
        /** {@link In} {@link In#q} {@link #take(In)} {@link T} {@link In.Side} {@link Nest<In>} */
        int f;
    }
}"#,
        &[
            ("In", "not in scope"),
            ("In#q", "not in scope"),
            ("In#out", "not in scope"),
            ("#take(In)", "method Out.A.take(in)"),
            ("T", "not in scope"),
            ("T#out", "not in scope"),
            ("#var(T)", "method Out.A.var(t)"),
            ("#other(T)", "method Out.A.other(i)"),
            ("#other(In)", "method Out.A.other(i)"),
            ("#other(In[])", "not in scope"),
            ("String", "not in scope"),
            ("p.In", "type In"),
            ("p.T", "type T"),
            ("A.In", "type Out.A.In"),
            ("A.In#q", "field Out.A.In.q"),
            ("Out.In#out", "field Out.In.out"),
            ("T.Gone", "not in scope"),
            ("In.Deep", "not in scope"),
            ("In.Side", "not in scope"),
            ("A.In.Deep", "type Out.A.In.Deep"),
            ("Nest.Gen", "type Out.A.Nest.Gen"),
            ("Nest<In>", "not in scope"),
            ("Nest<T>", "not in scope"),
            ("A<Integer,Integer>.In", "type Out.A.In"),
            ("In[]", "not in scope"),
            ("In", "type Out.A.In"),
            ("In#q", "field Out.A.In.q"),
            ("#take(In)", "method Out.A.take(in)"),
            ("T", "variable T of Object"),
            ("In.Side", "type Out.A.In.Side"),
            ("Nest<In>", "type Out.A.Nest"),
        ],
    );
}

/// An inner class is hidden where the class that has it as a member is
/// generic, or belongs to an instance of a generic one, and so is the class
/// that declares it.
#[test]
fn only_an_inner_class_of_a_generic_class_is_hidden() {
    assert_named(
        r#"package p;
class Base<Z> { class Inh {} static class Side {} }
class Plain { class Own {} }
class Str extends Base<String> { /** {@link Inh} */ static int s; }
class A<X> extends Base<X> {
    class In { class Deep {} class Use { /** {@link Deep} */ static int s; } }
    interface Face {} enum E {} record R() {}
    /** {@link Inh} {@link Side} {@link Face} {@link E} {@link R} {@link Base.Inh} */
    static int s;
    /** {@link Inh} */
    int f;
    /** {@link In} */
    static class S {
        class Own {}
        /** {@link Own} {@link In} {@link Inh} */
        static int s;
        static class P<Q> extends Plain {
            class Gen {}
            /** {@link Own} {@link Gen} */
            static int s;
            /** {@link Gen} */
            int f;
            static class D { /** {@link Gen} {@link P} */ int f; }
        }
    }
    interface I { /** {@link In} */ void m(); /** {@link In} */ int K = 1; }
    static { new Object() { /** {@link In} */ int x; }; }
    { new Object() { /** {@link In} */ int x; }; }
    void m() {
        class Loc<L> {
            class LIn {}
            /** {@link LIn} {@link In} */
            static int a;
            static class LS { /** {@link LIn} {@link In} {@link L} */ int b; }
        }
        record LR(int z) { /** {@link In} */ void b() {} }
    }
}
class C<X> { static class D { class In {} /** {@link In} */ static int s; } }"#,
        &[
            ("Inh", "type Base.Inh"),
            ("Deep", "not in scope"),
            ("Inh", "not in scope"),
            ("Side", "type Base.Side"),
            ("Face", "type A.Face"),
            ("E", "type A.E"),
            ("R", "type A.R"),
            ("Base.Inh", "type Base.Inh"),
            ("Inh", "type Base.Inh"),
            ("In", "not in scope"),
            ("Own", "type A.S.Own"),
            ("In", "not in scope"),
            ("Inh", "not in scope"),
            ("Own", "type Plain.Own"),
            ("Gen", "not in scope"),
            ("Gen", "type A.S.P.Gen"),
            ("Gen", "not in scope"),
            ("P", "type A.S.P"),
            ("In", "not in scope"),
            ("In", "not in scope"),
            ("In", "not in scope"),
            ("In", "type A.In"),
            ("LIn", "type Loc.LIn"),
            ("In", "type A.In"),
            ("LIn", "not in scope"),
            ("In", "not in scope"),
            ("L", "not in scope"),
            ("In", "not in scope"),
            ("In", "type C.D.In"),
        ],
    );
}

/// A name that nothing in scope has can be the full one of a class of the
/// unnamed package. A parameter type is looked up in scope alone.
#[test]
fn a_class_of_the_unnamed_package_is_found_by_its_full_name() {
    let source = "package p;
class A<Top> {
    void any(String s) {} void any(String s, int i) {}
    /** {@link In} {@link In#top} {@link In.Deep} {@link In.Gone} {@link #any(In)} {@link In<A>}
     * {@link Top.Deep} {@link In[]} {@link #any(In, long)} {@link Top} */
    int f;
    /** {@link Top} {@link Top#top} {@link Top.Deep} {@link Top#Top()} {@link Top<A>}
     * {@link Top##f} */
    static int s;
}";
    let others = [
        ("In.java", "class In { int top; class Deep {} }"),
        ("Top.java", "class Top<X> { int top; class Deep {} }"),
    ];
    let (db, file) = workspace("p/A.java", source, &others);
    assert_in(
        &db,
        file,
        &[
            ("In", "type In"),
            ("In#top", "field In.top"),
            ("In.Deep", "type In.Deep"),
            ("In.Gone", "not in scope"),
            ("#any(In)", "method A.any(s)"),
            ("In<A>", "not in scope"),
            ("Top.Deep", "type Top.Deep"),
            ("In[]", "not in scope"),
            ("#any(In, long)", "not in scope"),
            ("Top", "variable Top of Object"),
            ("Top", "type Top"),
            ("Top#top", "field Top.top"),
            ("Top.Deep", "type Top.Deep"),
            ("Top#Top()", "type Top"),
            ("Top<A>", "not in scope"),
            ("Top##f", "type Top"),
        ],
    );
}

/// A static type of a body hides the type variables of the method around it
/// too. The comment of a static member there is read around that member, which
/// then hides none.
#[test]
fn a_static_type_of_a_body_hides_the_type_variables_of_its_method() {
    assert_named(
        r#"class E<T> {
    static { new Object() { /** {@link T} */ int x; }; }
    { new Object() { /** {@link T} */ int x; }; }
    <M> void m() {
        /** {@link M} {@link T} */
        record R(int a) { /** {@link M} {@link T} */ void r() {} }
        class L { /** {@link M} */ int z; /** {@link M} {@link T} */ static int s; }
    }
    static <M> void sm() { new Object() { /** {@link M} {@link T} */ int x; }; }
}"#,
        &[
            ("T", "not in scope"),
            ("T", "variable T of Object"),
            ("M", "variable M of Object"),
            ("T", "variable T of Object"),
            ("M", "not in scope"),
            ("T", "not in scope"),
            ("M", "variable M of Object"),
            ("M", "variable M of Object"),
            ("T", "variable T of Object"),
            ("M", "variable M of Object"),
            ("T", "not in scope"),
        ],
    );
}

/// The nearest declaration of a type variable hides the others, and none is a
/// member of its class.
#[test]
fn a_type_variable_is_the_one_declared_nearest() {
    assert_named(
        r#"/** {@link T} {@link #f(T)} {@link #g(T)} */
class C<T extends Number> {
    /** {@link T} {@link T#length()} {@link #f(T)} {@link #f(Number)} {@link #f(String)}
     * {@link #g(T)} */
    <T extends String> void f(T t) {}
    void g(T t) {}
    class In<T> { /** {@link T} {@link #g(T)} {@link C#g(T)} {@link C#g(Number)} */ int x; }
    /** {@link C.T} {@link C#T} {@link C<Integer>} {@link C<T>#g} */
    int y;
}"#,
        &[
            ("T", "variable T of Number"),
            ("#f(T)", "unresolved"),
            ("#g(T)", "method C.g(t)"),
            ("T", "variable T of String"),
            ("T#length()", "method String.length()"),
            ("#f(T)", "method C.f(t)"),
            ("#f(Number)", "unresolved"),
            ("#f(String)", "method C.f(t)"),
            ("#g(T)", "unresolved"),
            ("T", "variable T of Object"),
            ("#g(T)", "unresolved"),
            ("C#g(T)", "unresolved"),
            ("C#g(Number)", "method C.g(t)"),
            ("C.T", "not in scope"),
            ("C#T", "unresolved"),
            ("C<Integer>", "type C"),
            ("C<T>#g", "method C.g(t)"),
        ],
    );
}

/// An import brings in types and no static member, and a type of the own
/// package comes before an import on demand.
#[test]
fn an_import_brings_in_types_and_no_member() {
    let source = r#"package q;
import p.Outer.In;
import static p.Outer.f;
import static p.Outer.m;
import static p.Outer.In2;
import p.*;
/** {@link In} {@link In#q} {@link In2} {@link #f} {@link f} {@link #m()} {@link Outer}
 * {@link Same#q} {@link Same#p} {@link p.Same#p} {@link Outer.Same} {@link List}
 * {@link java.util.List} {@link java.util.List#add(Object)} {@link String} {@link lang.String}
 * {@link util.List}
 * {@link q.Use} {@link p} {@link q} {@link p.Nope} {@link p.Outer.In.q} {@link In.q} */
class Use {}"#;
    let (db, file) = workspace(
        "q/Use.java",
        source,
        &[
            (
                "p/Outer.java",
                "package p; public class Outer { public static class In { public int q; } \
                 public static class In2 {} public static int f; public static void m() {} \
                 public class Same {} }",
            ),
            (
                "p/Same.java",
                "package p; public class Same { public int p; }",
            ),
            ("q/Same.java", "package q; class Same { int q; }"),
        ],
    );
    assert_in(
        &db,
        file,
        &[
            ("In", "type Outer.In"),
            ("In#q", "field Outer.In.q"),
            ("In2", "type Outer.In2"),
            ("#f", "unresolved"),
            ("f", "not in scope"),
            ("#m()", "unresolved"),
            ("Outer", "type Outer"),
            ("Same#q", "field Same.q"),
            ("Same#p", "unresolved"),
            ("p.Same#p", "field Same.p"),
            ("Outer.Same", "type Outer.Same"),
            ("List", "not in scope"),
            ("java.util.List", "type List"),
            ("java.util.List#add(Object)", "method List.add(e)"),
            ("String", "type String"),
            ("lang.String", "not in scope"),
            ("util.List", "not in scope"),
            ("q.Use", "type Use"),
            ("p", "package"),
            ("q", "package"),
            ("p.Nope", "not in scope"),
            ("p.Outer.In.q", "not in scope"),
            ("In.q", "not in scope"),
        ],
    );
}

/// The members of a compact source file are those of a class that no type
/// name names.
#[test]
fn a_compact_source_file_has_members_and_no_type() {
    let source = r#"
/** {@link #helper()} {@link #count} {@link #helper(int)} {@link Rec#a} {@link ##x} */
void main() {}
void helper() {}
/** {@link #main()} {@link count} {@link String} */
int count;
/** {@link #count} {@link #a} */
record Rec(int a) {}"#;
    let (db, file) = workspace("Main.java", source, &[]);
    assert_in(
        &db,
        file,
        &[
            ("#helper()", "method Main.helper()"),
            ("#count", "field Main.count"),
            ("#helper(int)", "unresolved"),
            ("Rec#a", "field Main.Rec.a"),
            ("##x", "type Main"),
            ("#main()", "method Main.main()"),
            ("count", "field Main.count"),
            ("String", "type String"),
            ("#count", "field Main.count"),
            ("#a", "field Main.Rec.a"),
        ],
    );
}

/// A Kotlin declaration has the members that its class file gives Java: the
/// accessors of a property, `INSTANCE` and `Companion` of an object, and for
/// the top level of a file a class of the file's name.
#[test]
fn a_kotlin_declaration_has_the_members_java_sees() {
    let source = r#"package p;
/** {@link K#getName()} {@link K#setName(String)} {@link K#getSize()} {@link K#setSize(int)}
 * {@link K#setSize(String)} {@link K#isOpen()} {@link K#getIsOpen()} {@link K#f(String,int)}
 * {@link K#f(String)} {@link K#K(String,int)} {@link K#K()} {@link K.Companion#inst()}
 * {@link K#inst()} {@link K#fixed()} {@link K#LIMIT} {@link Single#INSTANCE} {@link Single#only()}
 * {@link UtilKt#top(String)} {@link UtilKt#top()} {@link UtilKt#getFlag()} {@link Util} */
class Use {}"#;
    let kotlin = "package p
class K(val name: String, var size: Int) {
    val isOpen: Boolean = true
    fun f(text: String?, count: Int) {}
    companion object {
        const val LIMIT = 1
        fun inst() {}
        @JvmStatic fun fixed() {}
    }
}
object Single { fun only() {} }";
    let util = "package p\nfun top(text: String) {}\nval flag: Boolean = true";
    let (db, file) = workspace(
        "p/Use.java",
        source,
        &[("p/K.kt", kotlin), ("p/Util.kt", util)],
    );
    assert_in(
        &db,
        file,
        &[
            ("K#getName()", "method K.getName()"),
            ("K#setName(String)", "unresolved"),
            ("K#getSize()", "method K.getSize()"),
            ("K#setSize(int)", "method K.setSize(value)"),
            ("K#setSize(String)", "unresolved"),
            ("K#isOpen()", "method K.isOpen()"),
            ("K#getIsOpen()", "unresolved"),
            ("K#f(String,int)", "method K.f(text,count)"),
            ("K#f(String)", "unresolved"),
            ("K#K(String,int)", "method K.<init>(name,size)"),
            ("K#K()", "unresolved"),
            ("K.Companion#inst()", "method K.Companion.inst()"),
            ("K#inst()", "unresolved"),
            ("K#fixed()", "method K.fixed()"),
            ("K#LIMIT", "field K.LIMIT"),
            ("Single#INSTANCE", "field Single.INSTANCE"),
            ("Single#only()", "method Single.only()"),
            ("UtilKt#top(String)", "method UtilKt.top(text)"),
            ("UtilKt#top()", "unresolved"),
            ("UtilKt#getFlag()", "method UtilKt.getFlag()"),
            ("Util", "not in scope"),
        ],
    );
}
