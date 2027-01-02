// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which fields are constant variables (JLS 4.12.4): in classes of every
//! kind, in Java and Kotlin sources and in class files, as the readers of
//! each language see them.

use vlie_hir_queries::{
    FunctionLoc, anonymous_class_type_id, function_body, local_class_type_id, local_or_anon_members,
};
use vlie_item_tree::MemberItem;
use vlie_name_resolution::constant::field_constant;
use vlie_salsa::{DeclOrigin, TypeId, VlieDatabase};
use vlie_type_model::constant::Constant as C;

use crate::constant_probe::{
    add_library, character, class, field, field_from, initializer, java_db, member_index, method,
    string, uint,
};

/// A field of each type takes the value of its initializer as its own type
/// (JLS 5.2), where assignment converts it at all.
#[test]
fn a_field_takes_its_value_in_the_type_it_is_declared_with() {
    for (declaration, expected) in [
        ("boolean v = true", Some(C::Boolean(true))),
        ("byte v = 1", Some(C::Byte(1))),
        ("byte v = -128", Some(C::Byte(-128))),
        ("byte v = 128", None),
        ("short v = 32767", Some(C::Short(i16::MAX))),
        ("short v = 32768", None),
        ("char v = 97", Some(character('a'))),
        ("char v = -1", None),
        ("int v = 'a'", Some(C::Int(97))),
        ("int v = 1L", None),
        ("long v = 2147483647 + 1", Some(C::Long(-2_147_483_648))),
        ("float v = 1", Some(C::Float(1.0))),
        ("float v = 1.0", None),
        ("double v = 1.5f", Some(C::Double(1.5))),
        ("byte v = 1L", None),
        ("boolean v = 1", None),
        ("String v = \"a\"", Some(string("a"))),
        ("String v = 1", None),
        ("java.lang.String v = \"a\"", Some(string("a"))),
        ("CharSequence v = \"a\"", None),
        ("Object v = 1", None),
        ("Integer v = 1", None),
        ("int[] v = {1}", None),
        ("void v = 1", None),
        ("Missing v = 1", None),
        ("@Deprecated int v = 1", Some(C::Int(1))),
        ("@Deprecated String v = \"a\"", Some(string("a"))),
    ] {
        let db = java_db(&[&format!("class C {{ static final {declaration}; }}")]);
        assert_eq!(field(db.db(), "C", "v"), expected, "{declaration}");
    }
}

/// A constant variable is `final`, written or implied by an interface
/// (JLS 9.3), and has an initializer. It need not be `static`.
#[test]
fn a_field_is_constant_when_it_is_final_and_initialized() {
    let source = "
        class K { final int a = 1; int b = 1; static int c = 1; static final int d;
                  static final int e = 1, f = 2; int m() { return 1; } static { d = 1; } }
        interface I { int a = 1; final int b = 2; static int c = 3; }
        @interface A { int a = 1; int value() default 1; }
        enum E { a; static final int b = 1; static int c = 1; }
        record R(int a) { static final int b = 1; }";
    let db = java_db(&[source]);
    for (class, name, expected) in [
        ("K", "a", Some(1)),
        ("K", "b", None),
        ("K", "c", None),
        ("K", "d", None),
        ("K", "e", Some(1)),
        ("K", "f", Some(2)),
        ("K", "m", None),
        ("I", "a", Some(1)),
        ("I", "b", Some(2)),
        ("I", "c", Some(3)),
        ("A", "a", Some(1)),
        ("A", "value", None),
        ("E", "a", None),
        ("E", "b", Some(1)),
        ("E", "c", None),
        ("R", "a", None),
        ("R", "b", Some(1)),
    ] {
        assert_eq!(
            field(db.db(), class, name),
            expected.map(C::Int),
            "{class}.{name}"
        );
    }
}

/// A member index past the class's members names no field.
#[test]
fn an_index_past_the_members_has_no_value() {
    let db = java_db(&["class C { static final int A = 1; }"]);
    let db = db.db();
    let owner = class(db, "C");
    let DeclOrigin::Source(file) = owner.origin(db) else {
        panic!("C is a source class");
    };
    assert_eq!(field_constant(db, file, owner, 0), Some(C::Int(1)));
    assert_eq!(field_constant(db, file, owner, 1), None);
}

/// A constant reads those of other classes and files, by static import, by
/// inheritance and by qualified name.
#[test]
fn a_field_reads_the_constants_of_other_files() {
    let db = java_db(&[
        "package p; public class Base { public static final int A = 2; }",
        "package p; public interface I { int B = Base.A + 1; }",
        "package q; import static p.Base.A; import static p.I.*; import p.Base;
         class C extends Base implements p.I {
            static final int IMPORTED = A * 10;
            static final int STAR = B * 10;
            static final int QUALIFIED = p.I.B + Base.A;
            static final int CHAINED = IMPORTED + STAR;
         }
         class Plain { static final int NONE = Base.A + I.B; }
         class Heir extends Base { static final int INHERITED = A; }",
    ]);
    for (path, name, expected) in [
        ("q/C", "IMPORTED", Some(20)),
        ("q/C", "STAR", Some(30)),
        ("q/C", "QUALIFIED", Some(5)),
        ("q/C", "CHAINED", Some(50)),
        ("q/Plain", "NONE", None),
        ("q/Heir", "INHERITED", Some(2)),
    ] {
        assert_eq!(
            field(db.db(), path, name),
            expected.map(C::Int),
            "{path}.{name}"
        );
    }
}

/// Fields that read each other have no value, in one file and across several,
/// whichever is asked for first, and a field that reads one has none.
#[test]
fn a_loop_of_constants_has_no_value_from_any_entry() {
    let sources = [
        "class A { static final int X = B.X + 1; static final int OUTSIDE = 1; }",
        "class B { static final int X = C.X + 1; static final int READS = A.X + 1; }",
        "class C { static final int X = A.X + 1; static final int SELF = C.SELF; }",
    ];
    let fields = [
        ("A", "X", None),
        ("B", "X", None),
        ("C", "X", None),
        ("B", "READS", None),
        ("C", "SELF", None),
        ("A", "OUTSIDE", Some(C::Int(1))),
    ];
    for first in 0..fields.len() {
        let db = java_db(&sources);
        for step in 0..fields.len() {
            let (class, name, expected) = &fields[(first + step) % fields.len()];
            let entry = &fields[first];
            assert_eq!(
                field(db.db(), class, name),
                *expected,
                "{class}.{name}, asked from {}.{} on",
                entry.0,
                entry.1
            );
        }
    }
}

/// A field an initializer reads before its declaration is the same constant
/// (JLS 8.3.3 lets a qualified name do so, and javac folds it).
#[test]
fn a_constant_reads_one_declared_after_it() {
    let db = java_db(&["class C { static final int A = C.B + 1; static final int B = 1; }"]);
    assert_eq!(field(db.db(), "C", "A"), Some(C::Int(2)));
}

/// The value of field `name` of a class a body declares.
fn inner_field(
    db: &VlieDatabase,
    func: FunctionLoc<'_>,
    owner: TypeId<'_>,
    name: &str,
) -> Option<C> {
    let members = local_or_anon_members(db, owner).unwrap();
    let index = members
        .iter()
        .position(|m| match m {
            MemberItem::Field(field) => field.name.as_str() == name,
            MemberItem::Method(method) => method.name.as_str() == name,
            MemberItem::EnumConstant(constant) => constant.name.as_str() == name,
            _ => false,
        })
        .unwrap_or_else(|| panic!("no member {name}"));
    field_constant(db, func.file(db), owner, u32::try_from(index).unwrap())
}

/// The classes a body declares have constant fields as others do, and read
/// the constant variables of the body (JLS 4.12.4, 14.3).
#[test]
fn a_local_class_has_constant_fields() {
    let db = java_db(&["class C { void m() {
        final int captured = 4;
        int mutable = 5;
        class K {
            static final int A = 1; final int b = captured + A; int c = 1; final int d = mutable;
            final Object e = 1; void method() {}
        }
        interface I { int A = 2; }
        enum E { ONE; static final int A = 3; }
        record R() { static final int A = K.A + I.A + E.A; }
    } }"]);
    let db = db.db();
    let func = method(db, "C", "m");
    let body = function_body(db, func);
    for (index, name, expected) in [
        (0, "A", Some(1)),
        (0, "b", Some(5)),
        (0, "c", None),
        (0, "d", None),
        (0, "e", None),
        (0, "method", None),
        (1, "A", Some(2)),
        (2, "ONE", None),
        (2, "A", Some(3)),
        (3, "A", Some(6)),
    ] {
        let owner = local_class_type_id(db, &body.body, func, index).unwrap();
        assert_eq!(
            inner_field(db, func, owner, name),
            expected.map(C::Int),
            "class {index}, {name}"
        );
    }
}

#[test]
fn an_anonymous_class_has_constant_fields() {
    let db = java_db(&["class C { void m() {
        final String captured = \"c\";
        Object o = new Object() {
            final String a = captured + 1; String b = \"b\"; static final char D = 'd';
        };
    } }"]);
    let db = db.db();
    let func = method(db, "C", "m");
    let owner = anonymous_class_type_id(db, func, 0);
    for (name, expected) in [
        ("a", Some(string("c1"))),
        ("b", None),
        ("D", Some(character('d'))),
    ] {
        assert_eq!(inner_field(db, func, owner, name), expected, "{name}");
    }
}

/// The initializer of the local `name` of the method `method` of the local
/// class at `index` of `func`.
fn local_class_method_value(
    db: &VlieDatabase,
    func: FunctionLoc<'_>,
    index: u32,
    name: &str,
) -> Option<C> {
    use vlie_hir_queries::{InnerClass, InnerMember, InnerStep};
    let inner = func.child(
        db,
        InnerStep {
            class: InnerClass::Local(index),
            member: InnerMember::Method(0),
        },
    );
    let value = initializer(&function_body(db, inner).body, name);
    vlie_name_resolution::constant::constant_value(db, inner, value)
}

/// A name in a class that a body declares reads the variables of every body
/// around it, and those its own class and method declare before them.
#[test]
fn a_local_class_reads_the_constants_around_it() {
    let db = java_db(&["class C { static final int F = 1; void m() {
        final int a = 10;
        int mutable = 20;
        final int hidden = 30;
        class K { static final int S = 2; final int i = 3; int n = 4; static final int hidden = 40;
            void run() {
                Object ofClass = F;
                Object ofBody = a;
                Object ofMutable = mutable;
                Object own = S + i;
                Object ownQualified = K.S;
                Object ownInstance = K.i;
                Object ownMutable = n;
                Object nearest = hidden;
                Object nearestQualified = K.hidden;
            } }
        enum E { K; static final int S = 5; void run() {
            Object constantTakesTheName = K.S;
            Object ofEnum = E.S;
        } }
        interface I { int S = 6; default void run() { Object ofInterface = I.S; } }
    } }"]);
    let db = db.db();
    let func = method(db, "C", "m");
    for (class, name, expected) in [
        (0, "ofClass", Some(1)),
        (0, "ofBody", Some(10)),
        (0, "ofMutable", None),
        (0, "own", Some(5)),
        (0, "ownQualified", Some(2)),
        (0, "ownInstance", None),
        (0, "ownMutable", None),
        (0, "nearest", Some(40)),
        (0, "nearestQualified", Some(40)),
        (1, "constantTakesTheName", None),
        (1, "ofEnum", Some(5)),
        (2, "ofInterface", Some(6)),
    ] {
        assert_eq!(
            local_class_method_value(db, func, class, name),
            expected.map(C::Int),
            "{name}"
        );
    }
}

/// A Java reader takes the signed JVM value of a Kotlin unsigned constant,
/// and a Kotlin reader the unsigned one.
#[test]
fn java_reads_the_jvm_field_of_a_kotlin_constant() {
    let mut db = java_db(&[]);
    db.add_kotlin(
        "package kotlin\nclass Int\nclass UInt\nclass ULong\nclass UByte\nclass String\n",
    );
    let (kotlin, kotlin_file) = db.add_file_at(
        "src/Consts.kt",
        "package k
        const val TOP = 1
        const val UNSIGNED = 4294967295u
        const val WIDE = 18446744073709551615uL
        const val SMALL: UByte = 255u
        val ordinary = 1
        class Box { companion object { const val IN_COMPANION = 2; val plain = 1 } }
        object Single { const val IN_OBJECT = \"o\" }
        interface Face { companion object { const val IN_INTERFACE = 3 } }",
        vlie_salsa::Language::Kotlin,
    );
    let (_, java_file) = db.add_java("package j; class Reader {}");
    db.seal_workspace();
    let db = db.db();
    let facade = vlie_declaration_index::source_facade(db, kotlin).unwrap();
    let top = |from, name: &str| {
        field_constant(db, from, facade, {
            let decl = vlie_declaration_index::type_decl_from(db, from, facade);
            decl.members(db)
                .iter()
                .find(|m| m.name.as_str() == name)
                .unwrap_or_else(|| panic!("no member {name}"))
                .member_index
        })
    };
    for (name, java, kotlin) in [
        ("TOP", Some(C::Int(1)), Some(C::Int(1))),
        ("UNSIGNED", Some(C::Int(-1)), Some(uint(u32::MAX))),
        (
            "WIDE",
            Some(C::Long(-1)),
            Some(C::Unsigned(
                vlie_type_model::constant::UnsignedConstant::Long(u64::MAX),
            )),
        ),
        (
            "SMALL",
            Some(C::Byte(-1)),
            Some(C::Unsigned(
                vlie_type_model::constant::UnsignedConstant::Byte(255),
            )),
        ),
        ("ordinary", None, None),
    ] {
        assert_eq!(top(java_file, name), java, "Java reads {name}");
        assert_eq!(top(kotlin_file, name), kotlin, "Kotlin reads {name}");
    }
    assert_eq!(
        field_from(db, kotlin_file, "k/Box.Companion", "IN_COMPANION"),
        Some(C::Int(2))
    );
}

/// The constant of a Kotlin companion object is a field of the class around
/// it, and one of an object a field of its own class, which Java names.
#[test]
fn java_names_a_kotlin_constant_through_its_class() {
    let mut db = java_db(&[]);
    db.add_kotlin("package kotlin\nclass Int\nclass UInt\nclass String\n");
    db.add_file_at(
        "src/Consts.kt",
        "package k
        const val TOP = 1
        const val UNSIGNED = 4294967295u
        class Box { companion object { const val A = 2; val plain = 1 } }
        object Single { const val A = \"o\" }
        interface Face { companion object { const val A = 3 } }",
        vlie_salsa::Language::Kotlin,
    );
    db.add_java(
        "package j; import k.*; class Reader {
            static final int TOP = ConstsKt.TOP + 1;
            static final int UNSIGNED = ConstsKt.UNSIGNED;
            static final int COMPANION = Box.A;
            static final int THROUGH_COMPANION = Box.Companion.A;
            static final String OBJECT = Single.A;
            static final int INTERFACE = Face.A;
        }",
    );
    db.seal_workspace();
    for (name, expected) in [
        ("TOP", Some(C::Int(2))),
        ("UNSIGNED", Some(C::Int(-1))),
        ("COMPANION", Some(C::Int(2))),
        ("THROUGH_COMPANION", None),
        ("OBJECT", Some(string("o"))),
        ("INTERFACE", Some(C::Int(3))),
    ] {
        assert_eq!(field(db.db(), "j/Reader", name), expected, "{name}");
    }
}

/// A field of a class file is constant when it has a `ConstantValue`
/// attribute and is `static`; javac writes one for an instance field too
/// (JVMS 4.7.2), which no reader can name through the class.
#[test]
fn a_class_file_gives_the_constants_it_stores() {
    let mut db = java_db(&["package j; import com.example.Consts; class Reader {
        static final int SUM = Consts.I + Consts.B;
        static final String TEXT = Consts.S + Consts.C;
        static final int NONE = Consts.NOT_CONSTANT;
        static final int INSTANCE = Consts.instance;
    }"]);
    let (_, reader) = db.add_java("package j; class Other {}");
    db.seal_workspace();
    add_library(&mut db, &["java-fixtures.jar"]);
    let db = db.db();
    for (name, expected) in [
        ("I", Some(C::Int(7))),
        ("B", Some(C::Byte(-3))),
        ("C", Some(character('x'))),
        ("Z", Some(C::Boolean(true))),
        ("L", Some(C::Long(1 << 40))),
        ("F", Some(C::Float(0.1))),
        ("D", Some(C::Double(1e7))),
        ("S", Some(string("a1"))),
        ("NOT_CONSTANT", None),
        ("notFinal", None),
    ] {
        let value = field_from(db, reader, "com.example/Consts", name);
        assert_eq!(value, expected, "{name}");
    }
    for (name, expected) in [
        ("SUM", Some(C::Int(4))),
        ("TEXT", Some(string("a1x"))),
        ("NONE", None),
        ("INSTANCE", None),
    ] {
        assert_eq!(field(db, "j/Reader", name), expected, "{name}");
    }
}

/// A Kotlin library's unsigned constant is unsigned for a Kotlin reader, who
/// finds it in the companion object, and signed for a Java one, who finds it
/// in the class around that.
#[test]
fn each_language_reads_a_kotlin_library_constant_as_its_own() {
    let mut db = java_db(&[]);
    let (_, java) = db.add_java("class J {}");
    let (_, kotlin) = db.add_kotlin("class K\n");
    db.seal_workspace();
    add_library(&mut db, &["companion-value-props.jar"]);
    let db = db.db();
    let read = |from, path: &str, name: &str| {
        let owner = class(db, path);
        let decl = vlie_declaration_index::type_decl_from(db, from, owner);
        decl.members(db)
            .iter()
            .filter(|m| m.name.as_str() == name)
            .filter_map(|m| field_constant(db, from, owner, m.member_index))
            .collect::<Vec<_>>()
    };
    assert_eq!(read(java, "lib/Base", "LIMIT"), [C::Int(5)]);
    assert_eq!(read(kotlin, "lib/Base.Companion", "LIMIT"), [uint(5)]);
    assert_eq!(read(java, "lib/Base", "ZERO"), []);
}

/// A field of a class of no source and no class file, such as the built-in
/// types of Kotlin, has no value.
#[test]
fn a_member_of_a_missing_file_has_no_value() {
    let db = java_db(&["class C { static final int A = 1; }"]);
    let db = db.db();
    let owner = class(db, "C");
    let missing = vlie_salsa::FileId::new(1000);
    assert!(db.lookup_file(missing).is_none());
    let elsewhere = TypeId::new(db, DeclOrigin::Source(missing), owner.fqn(db));
    assert_eq!(field_constant(db, missing, elsewhere, 0), None);
    assert_eq!(
        field_constant(db, missing, owner, member_index(db, owner, "A")),
        Some(C::Int(1)),
        "the reader's file decides nothing for a Java field"
    );
}
