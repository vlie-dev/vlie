// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a Javadoc reference names where a local or an anonymous class is in
//! scope. Each expected target is the one javac 27's `DocTrees.getElement`
//! gives. A member of such a class is told by its place, and a class itself
//! stands for the constructor that the compiler adds to it.

use vlie_analysis_documentation::documentation::java::doc_reference_targets;
use vlie_analysis_documentation::documentation::{DocTarget, java_target};

use crate::support::{assert_named, workspace};

/// A named class in an anonymous one is searched before the body around it.
#[test]
fn a_named_class_in_an_anonymous_one_is_read_first() {
    assert_named(
        r#"class A {
    int s; int shared;
    Object o = new Object() {
        int r; int shared;
        class In {
            int q; int shared;
            /** {@link #q} {@link #r} {@link #s} {@link #shared} {@link q} {@link r}
             * {@link In} {@link In#q} {@link In#r} {@link #hashCode} {@link A#shared}
             * {@link #gone} */
            int z;
        }
        /** {@link In} {@link In#q} {@link #In} {@link #shared} */
        int y;
    };
}"#,
        &[
            ("#q", "local q at line 6"),
            ("#r", "local r at line 4"),
            ("#s", "field A.s"),
            ("#shared", "local shared at line 6"),
            ("q", "local q at line 6"),
            ("r", "not in scope"),
            ("In", "type In"),
            ("In#q", "local q at line 6"),
            ("In#r", "unresolved"),
            ("#hashCode", "method Object.hashCode()"),
            ("A#shared", "field A.shared"),
            ("#gone", "unresolved"),
            ("In", "type In"),
            ("In#q", "local q at line 6"),
            ("#In", "unresolved"),
            ("#shared", "local shared at line 4"),
        ],
    );
}

/// A class of a body has the members of the supertypes its header names, and
/// its methods are told apart by parameters that can be of such a class.
#[test]
fn a_class_of_a_body_has_the_members_it_inherits() {
    assert_named(
        r#"class A {
    Object o = new Object() {
        class In extends Base<String> implements Runnable { void m(In a) {} void m(Up b) {} }
        interface Up extends Runnable { int K = 1; }
        class Lost extends Gone {}
        class Low extends In { int low; }
        enum E { ONE }
        /** {@link In#m(In)} {@link In#m(Up)} {@link In#m(String)} {@link In#base} {@link In#run()}
         * {@link In#hashCode()} {@link In#none} {@link Up#K} {@link Up#run()} {@link Up#hashCode()}
         * {@link Lost#any} {@link Low#low} {@link E#ONE} {@link E#ordinal()} {@link In#In()}
         * {@link #takes(In)} {@link #takes(In[])} */
        int y;
        void takes(Object o) {}
    };
    static class Base<T> { int base; }
}"#,
        &[
            ("In#m(In)", "local m at line 3"),
            ("In#m(Up)", "local m at line 3"),
            ("In#m(String)", "unresolved"),
            ("In#base", "field A.Base.base"),
            ("In#run()", "method Runnable.run()"),
            ("In#hashCode()", "method Object.hashCode()"),
            ("In#none", "unresolved"),
            ("Up#K", "local K at line 4"),
            ("Up#run()", "method Runnable.run()"),
            ("Up#hashCode()", "unresolved"),
            ("Lost#any", "unknown"),
            ("Low#low", "local low at line 6"),
            ("E#ONE", "local ONE at line 7"),
            ("E#ordinal()", "method Enum.ordinal()"),
            ("In#In()", "type In"),
            ("#takes(In)", "local takes at line 13"),
            ("#takes(In[])", "local takes at line 13"),
        ],
    );
}

/// A class declared in a method is searched before the class around it.
#[test]
fn a_class_declared_in_a_method_is_read_first() {
    assert_named(
        r#"class A {
    int s; int shared;
    void f() {
        class Loc {
            int q; int shared;
            /** {@link #q} {@link #s} {@link #shared} {@link q} {@link s} {@link Loc#q}
             * {@link Loc#s} {@link A#shared} {@link #gone} */
            int z;
        }
    }
}"#,
        &[
            ("#q", "local q at line 5"),
            ("#s", "field A.s"),
            ("#shared", "local shared at line 5"),
            ("q", "local q at line 5"),
            ("s", "not in scope"),
            ("Loc#q", "local q at line 5"),
            ("Loc#s", "unresolved"),
            ("A#shared", "field A.shared"),
            ("#gone", "unresolved"),
        ],
    );
}

/// A class and the one declared in it are searched as a pair each: a field
/// in the class around before the supertypes, a method after them.
#[test]
fn a_field_around_a_class_is_read_before_an_inherited_one() {
    assert_named(
        r#"class A {
    int f; int q; void q() {} void k(int outer) {}
    static class Base { int f; int g; void q() {} void k(int base) {} }
    Object o = new Base() {
        /** {@link #f} {@link #g} {@link #q()} {@link #k} {@link #A()} {@link #A} {@link #Base()} */
        int m;
        void r() {} int r;
        /** {@link #r} {@link #r()} */
        class In {
            /** {@link #r} {@link #m} {@link #f} {@link #In} {@link #A()} {@link In#m} */
            int h;
        }
    };
}"#,
        &[
            ("#f", "field A.f"),
            ("#g", "field A.Base.g"),
            ("#q()", "method A.Base.q()"),
            ("#k", "method A.Base.k(base)"),
            // Only the innermost class can be named by its constructor, and
            // an anonymous one has none.
            ("#A()", "unresolved"),
            ("#A", "unresolved"),
            ("#Base()", "unresolved"),
            ("#r", "local r at line 7"),
            ("#r()", "local r at line 7"),
            ("#r", "local r at line 7"),
            ("#m", "local m at line 6"),
            ("#f", "field A.f"),
            ("#In", "type In"),
            ("#A()", "unresolved"),
            ("In#m", "unresolved"),
        ],
    );
}

#[test]
fn a_class_of_a_body_has_its_constructors() {
    assert_named(
        r#"class A {
    Object o = new Object() {
        class In {
            In() {}
            In(int a) {}
            /** {@link #In()} {@link #In(int)} {@link #In} */
            int x;
        }
        class Def {}
        class Gen<T> { Gen(T t) {} <U> Gen(U u, int a) {} void t(T t) {} }
        interface If {}
        /** {@link In#In()} {@link In#In(int)} {@link In#In} {@link In#In(String)}
         * {@link Def#Def} {@link Def#Def()} {@link Def#Def(int)}
         * {@link Gen#Gen(Object)} {@link Gen#Gen()} {@link Gen<String>#t} {@link Gen#t(Object)}
         * {@link Gen<String,String>} {@link In<String>} {@link If#If()} {@link If} */
        int y;
    };
}"#,
        &[
            ("#In()", "local In at line 4"),
            ("#In(int)", "local In at line 5"),
            // javac meets the one declared last first.
            ("#In", "local In at line 5"),
            ("In#In()", "local In at line 4"),
            ("In#In(int)", "local In at line 5"),
            ("In#In", "local In at line 5"),
            ("In#In(String)", "unresolved"),
            ("Def#Def", "type Def"),
            ("Def#Def()", "type Def"),
            ("Def#Def(int)", "unresolved"),
            ("Gen#Gen(Object)", "local Gen at line 10"),
            ("Gen#Gen()", "unresolved"),
            ("Gen<String>#t", "local t at line 10"),
            ("Gen#t(Object)", "local t at line 10"),
            ("Gen<String,String>", "not in scope"),
            ("In<String>", "not in scope"),
            ("If#If()", "unresolved"),
            ("If", "type If"),
        ],
    );
}

#[test]
fn an_enum_of_a_body_has_its_constants_and_the_members_of_enum() {
    assert_named(
        r#"class A {
    void f() {
        enum E {
            ONE, TWO(1) {
             /** {@link #TWO} {@link #in} {@link #e()} {@link #ordinal()} {@link #E()} {@link #s} */
                int in;
            };
            E() {}
            E(int a) {}
            void e() {} static int s;
            /** {@link #ONE} {@link #in} {@link #E} {@link #values()} {@link #valueOf(String)} */
            int x;
        }
        enum F { }
        class Use {
            /** {@link E#ONE} {@link E#TWO} {@link E#in} {@link E#E()} {@link E#E(int)}
             * {@link E#values()} {@link E#valueOf(String)} {@link E#valueOf(int)}
             * {@link E#ordinal()} {@link E#hashCode()} {@link E#gone} {@link F#F()} */
            int y;
        }
    }
}"#,
        &[
            ("#TWO", "local TWO at line 4"),
            ("#in", "local in at line 6"),
            ("#e()", "local e at line 10"),
            ("#ordinal()", "method Enum.ordinal()"),
            ("#E()", "unresolved"),
            ("#s", "local s at line 10"),
            ("#ONE", "local ONE at line 4"),
            ("#in", "unresolved"),
            ("#E", "local E at line 9"),
            // The compiler adds both, and the enum is all there is to show.
            ("#values()", "local E at line 3"),
            ("#valueOf(String)", "local E at line 3"),
            ("E#ONE", "local ONE at line 4"),
            ("E#TWO", "local TWO at line 4"),
            ("E#in", "unresolved"),
            ("E#E()", "local E at line 8"),
            ("E#E(int)", "local E at line 9"),
            ("E#values()", "local E at line 3"),
            ("E#valueOf(String)", "local E at line 3"),
            ("E#valueOf(int)", "unresolved"),
            ("E#ordinal()", "method Enum.ordinal()"),
            ("E#hashCode()", "method Object.hashCode()"),
            ("E#gone", "unresolved"),
            ("F#F()", "type F"),
        ],
    );
}

#[test]
fn a_record_of_a_body_has_its_components_and_their_accessors() {
    assert_named(
        r#"class A {
    void f() {
        record R(int a,
                 String b) {
            static int s;
            void r() {}
            public String b() { return b; }
          /** {@link #a} {@link #a()} {@link #b()} {@link #R(int,String)} {@link #R} {@link #R()} */
            static int x;
        }
        record R2(int a) { R2() { this(0); } R2 { } }
        class Use {
            /** {@link R#b} {@link R#s} {@link R#r()} {@link R#R(String,int)} {@link R#gone}
             * {@link R#hashCode()} {@link R2#R2()} {@link R2#R2(int)} {@link R2#a(int)} */
            int y;
        }
    }
}"#,
        &[
            ("#a", "local a at line 3"),
            ("#a()", "local a at line 3"),
            ("#b()", "local b at line 7"),
            // The canonical constructor is the record's own header.
            ("#R(int,String)", "local R at line 3"),
            ("#R", "local R at line 3"),
            ("#R()", "unresolved"),
            ("R#b", "local b at line 4"),
            ("R#s", "local s at line 5"),
            ("R#r()", "local r at line 6"),
            ("R#R(String,int)", "unresolved"),
            ("R#gone", "unresolved"),
            ("R#hashCode()", "method Record.hashCode()"),
            ("R2#R2()", "local R2 at line 11"),
            ("R2#R2(int)", "local R2 at line 11"),
            ("R2#a(int)", "unresolved"),
        ],
    );
}

#[test]
fn an_interface_of_a_body_has_no_member_of_object() {
    assert_named(
        r#"class A {
    int q;
    void f() {
        interface If {
            /** {@link #q} {@link #hashCode()} {@link #i()} */
            void i();
        }
        class Use {
            /** {@link If#i()} {@link If#hashCode()} {@link If#q} */
            int y;
        }
    }
}"#,
        &[
            ("#q", "field A.q"),
            // `A` around it has one.
            ("#hashCode()", "method Object.hashCode()"),
            ("#i()", "local i at line 6"),
            ("If#i()", "local i at line 6"),
            ("If#hashCode()", "unresolved"),
            ("If#q", "unresolved"),
        ],
    );
}

/// The member types of a class of a body are its own and those of its
/// supertypes (JLS 8.5), which hide what stands around it.
#[test]
fn a_class_of_a_body_has_the_member_types_it_inherits() {
    assert_named(
        r#"class A {
    class Base { class Deep { int base; } static class Side {} }
    class Deep { int outer; }
    Object o = new Object() {
        class In { class Deep { int d; } interface Other {} }
        class Sub extends In {
          /** {@link Deep} {@link Deep#d} {@link Other} {@link Sub.Deep} {@link Sub} {@link Side} */
            int x;
        }
        class Sub2 extends Base {
            /** {@link Deep#base} {@link Side} {@link Sub2.Deep#base} */
            int x;
        }
        /** {@link Deep#outer} {@link In.Deep#d} {@link Sub.Deep#d} {@link Sub2.Deep#base}
         * {@link Sub2.Side} {@link Sub.Gone} {@link Sub2.Gone#x} {@link In.Deep#Deep()}
         * {@link Sub#Deep} {@link In[]} */
        int y;
    };
    Object p = new Base() {
        /** {@link Deep#base} {@link Side} {@link In} */
        int z;
    };
}"#,
        &[
            ("Deep", "type In.Deep"),
            ("Deep#d", "local d at line 5"),
            ("Other", "type In.Other"),
            ("Sub.Deep", "type In.Deep"),
            ("Sub", "type Sub"),
            ("Side", "not in scope"),
            ("Deep#base", "field A.Base.Deep.base"),
            ("Side", "type A.Base.Side"),
            ("Sub2.Deep#base", "field A.Base.Deep.base"),
            ("Deep#outer", "field A.Deep.outer"),
            ("In.Deep#d", "local d at line 5"),
            ("Sub.Deep#d", "local d at line 5"),
            ("Sub2.Deep#base", "field A.Base.Deep.base"),
            ("Sub2.Side", "type A.Base.Side"),
            ("Sub.Gone", "not in scope"),
            ("Sub2.Gone#x", "not in scope"),
            ("In.Deep#Deep()", "type In.Deep"),
            ("Sub#Deep", "unresolved"),
            ("In[]", "unresolved"),
            ("Deep#base", "field A.Base.Deep.base"),
            ("Side", "type A.Base.Side"),
            ("In", "not in scope"),
        ],
    );
}

/// A parameter of a class of a body is taken by that class and the ones below
/// it, and by no other class of the same name.
#[test]
fn a_class_of_a_body_is_a_parameter_type_of_its_own() {
    assert_named(
        r#"class A {
    static class Loc {}
    void n(Loc named) {}
    void f() {
        class Loc {}
        class Below extends Loc {}
        class Other {}
        class Use {
            void n(Loc local) {} void t(Loc a) {}
            void t(Other b) {} void s(String s) {} void v(Loc... many) {}
            /** {@link #n(Loc)} {@link #n(Below)} {@link #n(Other)} {@link #n(A.Loc)}
             * {@link #t(Loc)} {@link #t(Other)} {@link #t(Below)} {@link #s(Loc)}
             * {@link #v(Loc[])} {@link #v(Below[])} {@link #v(Loc)} */
            int x;
        }
    }
    void g() {
        class Loc {}
        class Use {
            void n(Loc local) {}
            /** {@link #n(Loc)} */
            int x;
        }
    }
}"#,
        &[
            ("#n(Loc)", "local n at line 9"),
            ("#n(Below)", "local n at line 9"),
            ("#n(Other)", "unresolved"),
            ("#n(A.Loc)", "method A.n(named)"),
            ("#t(Loc)", "local t at line 9"),
            ("#t(Other)", "local t at line 10"),
            ("#t(Below)", "local t at line 9"),
            ("#s(Loc)", "unresolved"),
            ("#v(Loc[])", "local v at line 10"),
            ("#v(Below[])", "local v at line 10"),
            ("#v(Loc)", "unresolved"),
            ("#n(Loc)", "local n at line 20"),
        ],
    );
}

/// Each declarator of a field declaration is a member, and each of several
/// members of one name has its own place.
#[test]
fn a_member_of_a_body_is_found_behind_others_of_its_kind() {
    assert_named(
        r#"class A {
    Object o = new Object() {
        int a, b = 1,
            c;
        void m() {} class M {} void m(int a) {
            int c;
        }
        int d;
        <T> void g(T t) {} <T extends Number> void g(T t, int i) {}
        /** {@link #a} {@link #b} {@link #c} {@link #d} {@link #m()} {@link #m(int)}
         * {@link #g(Object)} {@link #g(Number,int)} {@link #g(String,int)} */
        int e;
    };
}"#,
        &[
            ("#a", "local a at line 3"),
            ("#b", "local b at line 3"),
            ("#c", "local c at line 4"),
            ("#d", "local d at line 8"),
            ("#m()", "local m at line 5"),
            ("#m(int)", "local m at line 5"),
            ("#g(Object)", "local g at line 9"),
            ("#g(Number,int)", "local g at line 9"),
            ("#g(String,int)", "unresolved"),
        ],
    );
}

/// javac reads the comment of a declaration in a body where the declaration
/// stands, so what it declares itself isn't in scope.
#[test]
fn the_comment_of_a_declaration_in_a_body_is_read_around_it() {
    assert_named(
        r#"class A<C> {
    int a;
    /** {@link ##m} {@link #own} {@link T} */
    class Mem<T> { int own; }
    Object o = new Object() {
        int r;
        /** {@link ##m} {@link #q} {@link #r} {@link T} {@link T##v} {@link In} {@link Deep}
         * {@link #In()} {@link In#q} {@link #a} {@link In.Deep} {@link In#m(Object)} {@link C} */
        class In<T> {
            int q; void m(T t) {} class Deep {}
          /** {@link ##m} {@link #q} {@link #d} {@link #r} {@link In.Deep2#d} {@link T} {@link U} */
            class Deep2<U> { int d; }
        }
        /** {@link #K} {@link #r} {@link E#K} */
        enum E {
            /** {@link #K} {@link #r} */
            K
        }
    };
    <M> void f() {
        /** {@link ##m} {@link #q} {@link #a} {@link Loc} {@link T} {@link M} {@link Loc#q} */
        class Loc<T> { int q; }
        /** {@link #c} {@link R#c} {@link #a} {@link Loc#q} {@link Late} */
        record R(int c) {}
        class Late {}
    }
}"#,
        &[
            ("##m", "type A.Mem"),
            ("#own", "field A.Mem.own"),
            ("T", "variable T of Object"),
            ("##m", "type <anonymous>"),
            ("#q", "unresolved"),
            ("#r", "local r at line 6"),
            ("T", "not in scope"),
            ("T##v", "not in scope"),
            ("In", "type In"),
            ("Deep", "not in scope"),
            ("#In()", "unresolved"),
            ("In#q", "local q at line 10"),
            ("#a", "field A.a"),
            ("In.Deep", "type In.Deep"),
            ("In#m(Object)", "local m at line 10"),
            ("C", "variable C of Object"),
            ("##m", "type In"),
            ("#q", "local q at line 10"),
            ("#d", "unresolved"),
            ("#r", "local r at line 6"),
            ("In.Deep2#d", "local d at line 12"),
            ("T", "variable T of Object"),
            ("U", "not in scope"),
            ("#K", "unresolved"),
            ("#r", "local r at line 6"),
            ("E#K", "local K at line 17"),
            ("#K", "local K at line 17"),
            ("#r", "local r at line 6"),
            ("##m", "type A"),
            ("#q", "unresolved"),
            ("#a", "field A.a"),
            ("Loc", "type Loc"),
            ("T", "not in scope"),
            ("M", "variable M of Object"),
            ("Loc#q", "local q at line 22"),
            ("#c", "unresolved"),
            ("R#c", "local c at line 24"),
            ("#a", "field A.a"),
            ("Loc#q", "local q at line 22"),
            ("Late", "not in scope"),
        ],
    );
}

/// The type parameter of a method of a body isn't in scope in its comment,
/// and a parameter type that names nothing takes any other.
#[test]
fn a_method_of_a_body_is_not_named_by_its_own_type_parameter() {
    assert_named(
        r#"class A {
    Object o = new Object() {
        /** {@link #g(T)} {@link #g(Number)} {@link T} {@link #w(T)} {@link #w(Object)} */
        <T extends Number> void g(T t) {}
        void g(String last) {}
        <T> void w(T t) {}
        void w(Number last) {}
    };
    /** {@link #h(T)} {@link T#intValue} */
    <T extends Number> void h(T t) {}
    void h(String last) {}
}"#,
        &[
            ("#g(T)", "local g at line 5"),
            ("#g(Number)", "local g at line 4"),
            ("T", "not in scope"),
            ("#w(T)", "local w at line 7"),
            ("#w(Object)", "local w at line 6"),
            ("#h(T)", "method A.h(t)"),
            ("T#intValue", "method Number.intValue()"),
        ],
    );
}

/// The place of a member is its whole declaration with its name in focus: of
/// one that the compiler adds, the record component it comes from or the class.
#[test]
fn a_member_of_a_body_leads_to_its_declaration() {
    let source = r#"class A {
    void f() {
        class In { int p, q = 1; In(int a) {} /** Doc. */ <T> void m(T t) { } }
        enum E { ONE { int z; }, TWO }
        record R(int a) {}
        class Use {
            /** {@link In#q} {@link In#In(int)} {@link In#m} {@link E#ONE} {@link E#TWO}
             * {@link E#values()} {@link R#a} {@link R#a()} {@link R#R(int)} */
            int x;
        }
    }
}"#;
    let (db, file) = workspace("A.java", source, &[]);
    let targets = doc_reference_targets(db.db(), file);
    let mut references: Vec<_> = targets.iter().collect();
    references.sort_by_key(|r| r.range.start());
    let found: Vec<(&str, &str, &str)> = references
        .into_iter()
        .map(|r| match java_target(db.db(), file, &r.target) {
            Some(DocTarget::Local(place)) => {
                assert_eq!(place.file, file.file_id(db.db()));
                (
                    &source[r.range],
                    &source[place.focus_range],
                    &source[place.full_range],
                )
            }
            _ => (&source[r.range], "", ""),
        })
        .collect();
    assert_eq!(
        found,
        [
            ("In#q", "q", "q = 1"),
            ("In#In(int)", "In", "In(int a) {}"),
            ("In#m", "m", "<T> void m(T t) { }"),
            ("E#ONE", "ONE", "ONE { int z; }"),
            ("E#TWO", "TWO", "TWO"),
            ("E#values()", "E", "enum E { ONE { int z; }, TWO }"),
            ("R#a", "a", "int a"),
            ("R#a()", "a", "int a"),
            ("R#R(int)", "R", "record R(int a) {}"),
        ]
    );
}
