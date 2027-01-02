// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which field, method or constructor a Javadoc reference names: how a class
//! and its supertypes are searched, and how overloads are told apart. Each
//! expected target is the one javac 27's `DocTrees.getElement` gives.

use crate::support::assert_named;

#[test]
fn a_member_is_found_in_its_class_its_superclass_then_its_interfaces() {
    assert_named(
        r#"interface First { int SHARED = 1; void shared(); }
interface Second { int SHARED = 2; void shared(); int LATER = 3; }
class Base { int low; void bar() {} }
abstract class A extends Base implements First, Second {
    /** {@link #own} {@link #low} {@link #bar} {@link #SHARED} {@link #shared}
     * {@link #LATER} {@link #hashCode()} {@link #missing} {@link #missing()} */
    int own;
}"#,
        &[
            ("#own", "field A.own"),
            ("#low", "field Base.low"),
            ("#bar", "method Base.bar()"),
            ("#SHARED", "field First.SHARED"),
            ("#shared", "method First.shared()"),
            ("#LATER", "field Second.LATER"),
            ("#hashCode()", "method Object.hashCode()"),
            ("#missing", "unresolved"),
            ("#missing()", "unresolved"),
        ],
    );
}

#[test]
fn an_interface_has_no_member_of_object() {
    assert_named(
        r#"interface Top { void top(); }
interface A extends Top {
    /** {@link A#top} {@link A#hashCode()} {@link #hashCode} {@link Note#annotationType()} */
    int x = 1;
}
@interface Note { /** {@link #value} {@link Note#value()} */ int value(); }"#,
        &[
            ("A#top", "method Top.top()"),
            ("A#hashCode()", "unresolved"),
            ("#hashCode", "unresolved"),
            (
                "Note#annotationType()",
                "method Annotation.annotationType()",
            ),
            ("#value", "method Note.value()"),
            ("Note#value()", "method Note.value()"),
        ],
    );
}

/// A reference that names its class leaves the classes around it out.
#[test]
fn only_an_unqualified_reference_reads_the_classes_around_it() {
    assert_named(
        r#"class Base { int clash; void twice() {} }
class A {
    int field; int clash;
    void f() {} void twice() {}
    class In extends Base {
        /** {@link #field} {@link #f} {@link #f()} {@link #clash} {@link #twice}
         * {@link In#field} {@link In#f()} {@link In#clash} {@link A#field}
         * {@link field} {@link f} */
        class Deep { }
    }
}"#,
        &[
            ("#field", "field A.field"),
            ("#f", "method A.f()"),
            ("#f()", "method A.f()"),
            // A field of a class around comes before an inherited one, an
            // inherited method before one of a class around.
            ("#clash", "field A.clash"),
            ("#twice", "method Base.twice()"),
            ("In#field", "unresolved"),
            ("In#f()", "unresolved"),
            ("In#clash", "field Base.clash"),
            ("A#field", "field A.field"),
            ("field", "not in scope"),
            ("f", "not in scope"),
        ],
    );
}

#[test]
fn a_field_hides_a_method_unless_the_method_is_declared_below_it() {
    assert_named(
        r#"class A {
    /** {@link #both} {@link #both()} {@link Below#both} {@link Field#both}
     * {@link Name#Name} {@link Name#Name(int)} */
    int both;
    void both() {}
    static class Below extends A { void both() {} }
    static class Field extends A { int both; }
    static class Name { int Name; Name(int x) {} }
}"#,
        &[
            ("#both", "field A.both"),
            ("#both()", "method A.both()"),
            ("Below#both", "method A.Below.both()"),
            ("Field#both", "field A.Field.both"),
            ("Name#Name", "field A.Name.Name"),
            ("Name#Name(int)", "method A.Name.<init>(x)"),
        ],
    );
}

#[test]
fn a_class_with_no_constructor_answers_for_its_default_one() {
    assert_named(
        r#"class A {
    /** {@link Plain#Plain()} {@link Plain#Plain} {@link Plain#Plain(int)}
     * {@link Color#Color()} {@link Color#Color} {@link Shape#Shape} {@link Shape#Shape()}
     * {@link One#One()} {@link One#One} {@link A.Plain#Plain()} */
    int x;
    static class Plain {}
    enum Color { RED }
    interface Shape {}
    static class One { One(int one) {} }
}"#,
        &[
            ("Plain#Plain()", "type A.Plain"),
            ("Plain#Plain", "type A.Plain"),
            ("Plain#Plain(int)", "unresolved"),
            ("Color#Color()", "type A.Color"),
            ("Color#Color", "type A.Color"),
            ("Shape#Shape", "unresolved"),
            ("Shape#Shape()", "unresolved"),
            ("One#One()", "unresolved"),
            ("One#One", "method A.One.<init>(one)"),
            ("A.Plain#Plain()", "type A.Plain"),
        ],
    );
}

#[test]
fn members_the_compiler_adds_are_named_too() {
    assert_named(
        r#"class A {
    /** {@link E#values()} {@link E#valueOf(String)} {@link E#X} {@link E#ordinal()}
     * {@link R#part} {@link R#part()} {@link R#R(int)} {@link R#R} {@link R#R(long)} */
    int x;
    enum E { X }
    record R(int part) {}
}"#,
        &[
            ("E#values()", "method A.E.values()"),
            ("E#valueOf(String)", "method A.E.valueOf(name)"),
            ("E#X", "field A.E.X"),
            ("E#ordinal()", "method Enum.ordinal()"),
            ("R#part", "field A.R.part"),
            ("R#part()", "method A.R.part()"),
            ("R#R(int)", "method A.R.<init>(part)"),
            ("R#R", "method A.R.<init>(part)"),
            ("R#R(long)", "unresolved"),
        ],
    );
}

/// javac meets the member declared last first, and returns the last it meets
/// where no parameter list tells methods apart.
#[test]
fn overloads_are_taken_in_the_order_javac_meets_them() {
    assert_named(
        r#"class A {
    /** {@link #m} {@link #m(int)} {@link #m(byte)} {@link #m(long)} {@link #m(String)}
     * {@link #m(Integer)} {@link #m(boolean)} {@link #m(Gone)}
     * {@link A#A} {@link #A(int)} {@link #A(long)} */
    int x;
    void m(long wide) {}
    void m(double wider) {}
    void m(Object any) {}
    void m(CharSequence text) {}
    A() {}
    A(long wide) {}
    A(double wider) {}
}"#,
        &[
            ("#m", "method A.m(wide)"),
            ("#m(int)", "method A.m(wider)"),
            ("#m(byte)", "method A.m(wider)"),
            ("#m(long)", "method A.m(wide)"),
            ("#m(String)", "method A.m(text)"),
            ("#m(Integer)", "method A.m(any)"),
            ("#m(boolean)", "unresolved"),
            ("#m(Gone)", "method A.m(text)"),
            ("A#A", "method A.<init>(wider)"),
            ("#A(int)", "method A.<init>(wider)"),
            ("#A(long)", "method A.<init>(wide)"),
        ],
    );
}

/// The erasures are looked for in every class before a supertype of one is.
#[test]
fn an_exact_parameter_list_above_comes_before_a_wider_one_below() {
    assert_named(
        r#"class Base { void m(int exact) {} void n(long wide) {} }
class A extends Base {
    /** {@link #m(int)} {@link #n(int)} */
    int x;
    void m(long wide) {}
    void n(Object any) {}
}"#,
        &[
            ("#m(int)", "method Base.m(exact)"),
            ("#n(int)", "method Base.n(wide)"),
        ],
    );
}

#[test]
fn a_parameter_list_is_told_apart_by_its_length_and_spelling() {
    assert_named(
        r#"class A {
    /** {@link #none()} {@link #none(int)} {@link #two(int,String)} {@link #two(int)}
     * {@link #two(int a, String b)} {@link #two( int , java.lang.String )} {@link #two}
     * {@link #many(String...)} {@link #many(String[])} {@link #many(String)} {@link #many()}
     * {@link #field()} */
    int field;
    void none() {}
    void two(int a, String b) {}
    void many(String... all) {}
}"#,
        &[
            ("#none()", "method A.none()"),
            ("#none(int)", "unresolved"),
            ("#two(int,String)", "method A.two(a,b)"),
            ("#two(int)", "unresolved"),
            ("#two(int a, String b)", "method A.two(a,b)"),
            ("#two( int , java.lang.String )", "method A.two(a,b)"),
            ("#two", "method A.two(a,b)"),
            ("#many(String...)", "method A.many(all)"),
            ("#many(String[])", "method A.many(all)"),
            ("#many(String)", "unresolved"),
            ("#many()", "unresolved"),
            ("#field()", "unresolved"),
        ],
    );
}

/// JLS 4.10.1, each written type against a parameter of each wider and
/// narrower one.
#[test]
fn a_primitive_parameter_takes_the_narrower_types() {
    let types = [
        "byte", "short", "char", "int", "long", "float", "double", "boolean",
    ];
    let taken = [
        ("byte", "byte short int long float double"),
        ("short", "short int long float double"),
        ("char", "char int long float double"),
        ("int", "int long float double"),
        ("long", "long float double"),
        ("float", "float double"),
        ("double", "double"),
        ("boolean", "boolean"),
    ];
    let methods: String = types
        .iter()
        .map(|t| format!("void of_{t}({t} {t}_) {{}}\n"))
        .collect();
    for (written, accepting) in taken {
        let links: Vec<String> = types
            .iter()
            .map(|t| format!("#of_{t}({written})"))
            .collect();
        let source = format!(
            "class A {{\n/** {} */\nint x;\n{methods}}}",
            links
                .iter()
                .map(|l| format!("{{@link {l}}}"))
                .collect::<String>()
        );
        let expected: Vec<(&str, String)> = links
            .iter()
            .zip(types)
            .map(|(link, t)| {
                let taken = accepting.split(' ').any(|a| a == t);
                let target = if taken {
                    format!("method A.of_{t}({t}_)")
                } else {
                    "unresolved".to_owned()
                };
                (link.as_str(), target)
            })
            .collect();
        let expected: Vec<(&str, &str)> = expected.iter().map(|(l, t)| (*l, t.as_str())).collect();
        assert_named(&source, &expected);
    }
}

#[test]
fn an_array_parameter_takes_arrays_of_its_element_subtypes() {
    assert_named(
        r#"class A {
    /** {@link #clone(int[])} {@link #serial(String[])} {@link #any(int[][])} {@link #run(int[])}
     * {@link #objects(String[])} {@link #objects(String[][])} {@link #objects(int[][])}
     * {@link #objects(int[])} {@link #longs(int[])} {@link #longs(long[])}
     * {@link #objects(Object)} {@link #grid(Object[])} {@link #grid(String[][])} */
    int x;
    void clone(Cloneable c) {}
    void serial(java.io.Serializable s) {}
    void any(Object o) {}
    void run(Runnable r) {}
    void objects(Object[] all) {}
    void longs(long[] all) {}
    void grid(Object[][] all) {}
}"#,
        &[
            ("#clone(int[])", "method A.clone(c)"),
            ("#serial(String[])", "method A.serial(s)"),
            ("#any(int[][])", "method A.any(o)"),
            ("#run(int[])", "unresolved"),
            ("#objects(String[])", "method A.objects(all)"),
            ("#objects(String[][])", "method A.objects(all)"),
            ("#objects(int[][])", "method A.objects(all)"),
            ("#objects(int[])", "unresolved"),
            ("#longs(int[])", "unresolved"),
            ("#longs(long[])", "method A.longs(all)"),
            ("#objects(Object)", "unresolved"),
            ("#grid(Object[])", "unresolved"),
            ("#grid(String[][])", "method A.grid(all)"),
        ],
    );
}

/// A raw type is no subtype of a parameterized one, and two with other
/// arguments are none of each other (JLS 4.10.2), while either has the
/// erasure of the class.
#[test]
fn type_arguments_take_part_where_the_erasure_differs() {
    assert_named(
        r#"import java.util.*;
class A<T extends Number> {
    /** {@link #l(List)} {@link #l(List<String>)} {@link #l(List<Integer>)}
     * {@link #l(ArrayList)} {@link #l(ArrayList<String>)} {@link #raw(ArrayList)}
     * {@link #raw(List<String>)} {@link #any(List<String>)} {@link #wild(List<String>)}
     * {@link #own(List<T>)} {@link #lists(List[])} {@link #lists(List<String>[])}
     * {@link #lists(List<Integer>[])} {@link #lists(ArrayList[])} */
    int x;
    void l(List<String> a) {}
    void raw(List a) {}
    void any(Object a) {}
    void wild(List<?> a) {}
    void own(List<T> a) {}
    void lists(List<String>[] a) {}
}"#,
        &[
            ("#l(List)", "method A.l(a)"),
            ("#l(List<String>)", "method A.l(a)"),
            ("#l(List<Integer>)", "unresolved"),
            ("#l(ArrayList)", "unresolved"),
            ("#l(ArrayList<String>)", "method A.l(a)"),
            ("#raw(ArrayList)", "method A.raw(a)"),
            ("#raw(List<String>)", "method A.raw(a)"),
            ("#any(List<String>)", "method A.any(a)"),
            ("#wild(List<String>)", "method A.wild(a)"),
            ("#own(List<T>)", "method A.own(a)"),
            ("#lists(List[])", "method A.lists(a)"),
            ("#lists(List<String>[])", "method A.lists(a)"),
            ("#lists(List<Integer>[])", "unresolved"),
            ("#lists(ArrayList[])", "unresolved"),
        ],
    );
}

/// javac's erroneous type is the same as any, but a list that holds one is
/// read by erasures alone. Where nothing is found the type that is missing
/// could be why, so the reference is one a class path could provide.
#[test]
fn a_parameter_type_that_resolves_to_nothing_matches_any() {
    assert_named(
        r#"import java.util.List;
class A {
    /** {@link #one(Gone)} {@link #two(Gone,long)} {@link #two(Gone,int)} {@link #two(Gone)}
     * {@link #list(List<Gone>)} {@link #list(Gone)} {@link #any(Gone[])}
     * {@link #all(Gone[])} {@link #none(Gone)} {@link #prim(Gone)} */
    int x;
    void one(String a) {}
    void two(String a, long b) {}
    void list(List<String> a) {}
    void any(Object a) {}
    void all(Object[] a) {}
    void none() {}
    void prim(int a) {}
}"#,
        &[
            ("#one(Gone)", "method A.one(a)"),
            ("#two(Gone,long)", "method A.two(a,b)"),
            ("#two(Gone,int)", "not in scope"),
            ("#two(Gone)", "not in scope"),
            ("#list(List<Gone>)", "not in scope"),
            ("#list(Gone)", "method A.list(a)"),
            ("#any(Gone[])", "not in scope"),
            ("#all(Gone[])", "method A.all(a)"),
            ("#none(Gone)", "not in scope"),
            ("#prim(Gone)", "method A.prim(a)"),
        ],
    );
}

/// A declared type that resolves to nothing takes any type written for it.
#[test]
fn a_declared_type_that_resolves_to_nothing_takes_any() {
    assert_named(
        r#"class A {
    /** {@link #one(String)} {@link #one(int)} {@link #one()} {@link #one(String,String)}
     * {@link #two(String,Integer)} {@link #one(Gone)} */
    int x;
    void one(Gone g) {}
    void two(Gone g, Object o) {}
    Object o = new Object() {
        /** {@link #own(String)} {@link #own()} {@link #own(int)} */
        int y;
        void own(Gone g) {}
    };
}"#,
        &[
            ("#one(String)", "method A.one(g)"),
            ("#one(int)", "method A.one(g)"),
            ("#one()", "unresolved"),
            ("#one(String,String)", "unresolved"),
            ("#two(String,Integer)", "method A.two(g,o)"),
            ("#one(Gone)", "method A.one(g)"),
            ("#own(String)", "local own at line 10"),
            ("#own()", "unresolved"),
            ("#own(int)", "local own at line 10"),
        ],
    );
}

#[test]
fn a_type_variable_is_taken_by_itself_and_by_what_bounds_it() {
    assert_named(
        r#"class A<T extends Number, U> {
    /** {@link #same(T)} {@link #same(Number)} {@link #same(Object)} {@link #same(Integer)}
     * {@link #any(T)} {@link #any(U)} {@link #bound(T)} {@link #bound(U)}
     * {@link #above(T)} {@link #own(T)} {@link #own(U)} {@link #own(Object)}
     * {@link #arr(T[])} {@link #arr(U[])} {@link #low(T)} */
    int x;
    void same(T t) {}
    void any(Object o) {}
    void bound(Number n) {}
    void above(java.io.Serializable s) {}
    <V> void own(V v) {}
    void arr(Number[] all) {}
    void low(Integer i) {}
    /** {@link #gen(V)} {@link #gen(Object)} {@link #gen(U)} {@link #other(V)} */
    <V> void gen(V v) {}
    <V> void other(V v) {}
    /** {@link #gen(V)} {@link #gen(V,int)} */
    <V> void gen(V v, int i) {}
    /** {@link A(V)} {@link A(U)} */
    <V> A(V v) {}
    class In { /** {@link #same(T)} {@link #same(U)} */ int y; }
}"#,
        &[
            ("#same(T)", "method A.same(t)"),
            ("#same(Number)", "method A.same(t)"),
            ("#same(Object)", "unresolved"),
            ("#same(Integer)", "unresolved"),
            ("#any(T)", "method A.any(o)"),
            ("#any(U)", "method A.any(o)"),
            ("#bound(T)", "method A.bound(n)"),
            ("#bound(U)", "unresolved"),
            ("#above(T)", "method A.above(s)"),
            ("#own(T)", "unresolved"),
            ("#own(U)", "unresolved"),
            ("#own(Object)", "method A.own(v)"),
            ("#arr(T[])", "method A.arr(all)"),
            ("#arr(U[])", "unresolved"),
            ("#low(T)", "unresolved"),
            ("#gen(V)", "method A.gen(v)"),
            ("#gen(Object)", "method A.gen(v)"),
            ("#gen(U)", "unresolved"),
            ("#other(V)", "unresolved"),
            // The variable of another method with the same name.
            ("#gen(V)", "unresolved"),
            ("#gen(V,int)", "method A.gen(v,i)"),
            ("A(V)", "method A.<init>(v)"),
            ("A(U)", "unresolved"),
            ("#same(T)", "method A.same(t)"),
            ("#same(U)", "unresolved"),
        ],
    );
}

/// An inherited method takes its own class's variable, which a variable of
/// the same name below it isn't.
#[test]
fn a_variable_of_a_subclass_is_not_the_one_it_inherits() {
    assert_named(
        r#"class Base<E> { void add(E e) {} }
class A<E> extends Base<E> {
    /** {@link #add(E)} {@link #add(Object)} {@link Base#add(E)} */
    int x;
}"#,
        &[
            ("#add(E)", "unresolved"),
            ("#add(Object)", "method Base.add(e)"),
            ("Base#add(E)", "unresolved"),
        ],
    );
}

#[test]
fn a_supertype_that_resolves_to_nothing_leaves_a_missing_member_unknown() {
    assert_named(
        r#"class A extends Gone {
    /** {@link #own} {@link #lost} {@link #lost()} {@link A#lost} {@link A#A()} {@link Whole#lost}
     * {@link Below#own} {@link Below#lost} */
    int own;
    static class Whole {}
    static class Below extends A {}
}"#,
        &[
            ("#own", "field A.own"),
            ("#lost", "unknown"),
            ("#lost()", "unknown"),
            ("A#lost", "unknown"),
            ("A#A()", "type A"),
            ("Whole#lost", "unresolved"),
            ("Below#own", "field A.own"),
            ("Below#lost", "unknown"),
        ],
    );
}

/// A diamond and a class that extends itself are each walked once.
#[test]
fn a_supertype_reached_twice_is_searched_once() {
    assert_named(
        r#"interface Top { void top(); }
interface Left extends Top {} interface Right extends Top {}
class A implements Left, Right {
    /** {@link #top()} {@link #missing()} {@link #missing} {@link #takes(A)} {@link #runs(A)}
     * {@link Loop#none} {@link Loop#none(int)} */
    public void own() {}
    void takes(Top t) {}
    void runs(Runnable r) {}
    static class Loop extends Back {} static class Back extends Loop {}
}"#,
        &[
            ("#top()", "method Top.top()"),
            ("#missing()", "unresolved"),
            ("#missing", "unresolved"),
            ("#takes(A)", "method A.takes(t)"),
            ("#runs(A)", "unresolved"),
            ("Loop#none", "unresolved"),
            ("Loop#none(int)", "unresolved"),
        ],
    );
}
