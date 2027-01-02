// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Member signatures of class files against those of sources: the descriptor
//! and the `Signature` attribute key a method as its source does (JLS 8.4.2,
//! JVMS 4.7.9.1).

use crate::member_support::{
    ACC_ABSTRACT, ACC_INTERFACE, ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC, ClassFile,
    Sources, java, kotlin, library_fixture, own_fixture,
};
use vlie_declaration_resolution::members_over_type_closure;

/// `package lib; public class Base<T extends Num>`, as javac writes it.
fn library() -> Vec<ClassFile> {
    let class = ClassFile {
        access: ACC_PUBLIC,
        ..ClassFile::default()
    };
    vec![
        ClassFile {
            name: "lib/Num",
            ..class.clone()
        },
        ClassFile {
            name: "lib/Arg",
            ..class.clone()
        },
        ClassFile {
            name: "lib/Base",
            signature: Some("<T:Llib/Num;>Ljava/lang/Object;"),
            fields: &[
                (ACC_PUBLIC, "open", "I"),
                (ACC_PRIVATE, "closed", "I"),
                (ACC_PROTECTED, "guarded", "I"),
                (0, "near", "I"),
            ],
            methods: &[
                (ACC_PUBLIC, "of", "(Llib/Num;)V", Some("(TT;)V")),
                (
                    ACC_PUBLIC,
                    "generic",
                    "(Ljava/lang/Object;)V",
                    Some("<U:Ljava/lang/Object;>(TU;)V"),
                ),
                (
                    ACC_PUBLIC,
                    "bounded",
                    "([Llib/Num;)V",
                    Some("<U:Llib/Num;>([TU;)V"),
                ),
                (ACC_PUBLIC, "named", "(Llib/Arg;)V", None),
                (ACC_PUBLIC, "ints", "([II)V", None),
                (ACC_PUBLIC | ACC_STATIC, "shared", "()V", None),
                (ACC_PRIVATE, "hidden", "()V", None),
                (0, "near", "()V", None),
            ],
            ..class.clone()
        },
        ClassFile {
            name: "lib/Mid",
            superclass: Some("lib/Base"),
            signature: Some("Llib/Base<Llib/Small;>;"),
            methods: &[(ACC_PUBLIC, "of", "(Llib/Small;)V", None)],
            ..class.clone()
        },
        ClassFile {
            name: "lib/Small",
            superclass: Some("lib/Num"),
            ..class
        },
        ClassFile {
            name: "lib/Shape",
            access: ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT,
            methods: &[
                (ACC_PUBLIC | ACC_ABSTRACT, "named", "(Llib/Arg;)V", None),
                (ACC_PUBLIC | ACC_STATIC, "make", "()V", None),
            ],
            ..ClassFile::default()
        },
    ]
}

#[test]
fn a_source_method_hides_the_class_file_method_of_its_erasure() {
    let cases: [(&str, &str, &str, &[&str]); 11] = [
        (
            "the argument for the class's parameter",
            "class S extends Base<Small> { public void of(Small a) {} }",
            "of",
            &["S.of(Small)"],
        ),
        (
            "another class",
            "class S extends Base<Small> { public void of(Arg a) {} }",
            "of",
            &["S.of(Arg)", "lib/Base.of(T)"],
        ),
        (
            "a raw superclass has the bound",
            "class S extends Base { public void of(Num a) {} }",
            "of",
            &["S.of(Num)"],
        ),
        (
            "a method's own parameter",
            "class S extends Base<Small> { public <V> void generic(V a) {} }",
            "generic",
            &["S.generic(V)"],
        ),
        (
            "an array of a bounded one",
            "class S extends Base<Small> { public void bounded(Num... a) {} }",
            "bounded",
            &["S.bounded(Num[])"],
        ),
        (
            "a class of the same simple name",
            "class S extends Base<Small> { class Arg {} public void named(Arg a) {} }",
            "named",
            &["S.named(Arg)", "lib/Base.named(Arg)"],
        ),
        (
            "primitives and arrays of them",
            "class S extends Base<Small> { public void ints(int[] a, int b) {} }",
            "ints",
            &["S.ints(int[], int)"],
        ),
        (
            "an override in a class file",
            "class S extends Mid {}",
            "of",
            &["lib/Mid.of(Small)"],
        ),
        (
            "an override of an override",
            "class S extends Mid { public void of(Small a) {} }",
            "of",
            &["S.of(Small)"],
        ),
        (
            "a concrete class file method over an interface's",
            "class S extends Mid implements Shape {}",
            "named",
            &["lib/Base.named(Arg)"],
        ),
        (
            "a static method of an interface",
            "class S implements Shape {}",
            "make",
            &[],
        ),
    ];
    for (what, class, name, expected) in cases {
        let source = format!("import lib.*; {class}");
        let sources = Sources::over_classes(&library(), &[java(&source)]);
        let found =
            members_over_type_closure(sources.db(), sources.class("S"), name, sources.file(0));
        assert_eq!(sources.show_sorted(found), expected, "{what}");
    }
}

#[test]
fn a_class_file_member_follows_its_access_flags() {
    let sources = Sources::over_classes(
        &library(),
        &[
            java("class S extends lib.Base<lib.Small> {}"),
            java("package lib; class T extends Base<Small> {}"),
        ],
    );
    let found = |class: &str, file, name| {
        sources.show_sorted(members_over_type_closure(
            sources.db(),
            sources.class(class),
            name,
            sources.file(file),
        ))
    };
    for name in ["open", "guarded"] {
        assert_eq!(found("S", 0, name), [format!("lib/Base.{name}")]);
    }
    assert_eq!(found("S", 0, "shared"), ["lib/Base.shared()"]);
    for name in ["closed", "hidden", "near"] {
        assert!(found("S", 0, name).is_empty(), "{name} outside the package");
    }
    assert_eq!(
        found("lib/T", 1, "near"),
        ["lib/Base.near", "lib/Base.near()"]
    );
    for name in ["closed", "hidden"] {
        assert!(found("lib/T", 1, name).is_empty(), "{name} in the package");
    }
}

#[test]
fn a_class_file_member_class_sees_the_parameters_around_it() {
    // `class Outer<T extends Num> { class In { void f(T a) } }`.
    let classes = [
        ClassFile {
            name: "lib/Num",
            access: ACC_PUBLIC,
            ..ClassFile::default()
        },
        ClassFile {
            name: "lib/Outer",
            access: ACC_PUBLIC,
            signature: Some("<T:Llib/Num;>Ljava/lang/Object;"),
            inner: &[("lib/Outer$In", "lib/Outer", "In", ACC_PUBLIC)],
            ..ClassFile::default()
        },
        ClassFile {
            name: "lib/Outer$In",
            access: ACC_PUBLIC,
            methods: &[(ACC_PUBLIC, "f", "(Llib/Num;)V", Some("(TT;)V"))],
            inner: &[("lib/Outer$In", "lib/Outer", "In", ACC_PUBLIC)],
            ..ClassFile::default()
        },
    ];
    let sources = Sources::over_classes(
        &classes,
        &[java(
            "import lib.*; class Sub<T extends Num> extends Outer<T> { \
             class S extends In { public void f(Num a) {} } }",
        )],
    );
    let found =
        members_over_type_closure(sources.db(), sources.class("Sub.S"), "f", sources.file(0));
    assert_eq!(sources.show(found), ["Sub.S.f(Num)"]);
}

#[test]
fn a_kotlin_library_member_hides_by_its_receiver_and_parameters() {
    let sources = Sources::over_archives(
        &[library_fixture("kotlin-overrides.jar")],
        &[
            kotlin(
                "import lib.overrides.*\n\
                 class S : Base() {\n\
                     override fun boxed(x: Int) {}\n\
                     override fun fill(x: IntArray) {}\n\
                     override fun on(action: () -> Unit) {}\n\
                     override val String.label: String get() = this\n\
                 }\n\
                 class C : Cell<String>() { override fun set(x: String) {} }",
            ),
            java("class J extends lib.overrides.Base { public void boxed(int x) {} }"),
        ],
    );
    let found = |class: &str, name, file| {
        sources.show_sorted(members_over_type_closure(
            sources.db(),
            sources.class(class),
            name,
            sources.file(file),
        ))
    };
    assert_eq!(
        found("S", "boxed", 0),
        ["S.boxed(Int)", "lib.overrides/Base.boxed(Integer)"]
    );
    assert_eq!(
        found("S", "fill", 0),
        ["S.fill(IntArray)", "lib.overrides/Base.fill(Object[])"]
    );
    assert_eq!(
        found("S", "on", 0),
        ["S.on(() ->)", "lib.overrides/Base.on(Function1)"]
    );
    assert_eq!(
        found("S", "label", 0),
        ["S.String.label", "lib.overrides/Base.label"],
        "a member extension and a property of one name"
    );
    assert_eq!(
        found("C", "set", 0),
        ["C.set(String)", "lib.overrides/Cell.set(long)"]
    );
    assert_eq!(
        found("J", "boxed", 1),
        ["J.boxed(int)", "lib.overrides/Base.boxed(Integer)"]
    );
}

#[test]
fn a_class_file_clause_gives_an_enclosing_class_its_arguments() {
    // `class Outer<T> { class In { void f(T a) } }` and
    // `class Mid extends Outer<Arg>.In`.
    let inner = &[("lib/Outer$In", "lib/Outer", "In", ACC_PUBLIC)][..];
    let classes = [
        ClassFile {
            name: "lib/Arg",
            access: ACC_PUBLIC,
            ..ClassFile::default()
        },
        ClassFile {
            name: "lib/Outer",
            access: ACC_PUBLIC,
            signature: Some("<T:Ljava/lang/Object;>Ljava/lang/Object;"),
            inner,
            ..ClassFile::default()
        },
        ClassFile {
            name: "lib/Outer$In",
            access: ACC_PUBLIC,
            methods: &[(ACC_PUBLIC, "f", "(Ljava/lang/Object;)V", Some("(TT;)V"))],
            inner,
            ..ClassFile::default()
        },
        ClassFile {
            name: "lib/Mid",
            access: ACC_PUBLIC,
            superclass: Some("lib/Outer$In"),
            signature: Some("Llib/Outer<Llib/Arg;>.In;"),
            inner,
            ..ClassFile::default()
        },
    ];
    let sources = Sources::over_classes(
        &classes,
        &[java(
            "import lib.*; class S extends Mid { public void f(Arg a) {} } \
             class M extends Mid { public void f(Object a) {} }",
        )],
    );
    for (class, expected) in [
        ("S", &["S.f(Arg)"][..]),
        ("M", &["M.f(Object)", "lib/Outer.In.f(T)"]),
    ] {
        let found =
            members_over_type_closure(sources.db(), sources.class(class), "f", sources.file(0));
        assert_eq!(sources.show_sorted(found), expected, "{class}");
    }
}

#[test]
fn a_kotlin_library_member_hides_by_its_context_and_its_class_bound() {
    let sources = Sources::over_archives(
        &[own_fixture("kotlin-gates.jar")],
        &[
            kotlin(
                "import kotlin.gates.*\n\
                 class S : Contexts() {\n\
                     context(b: First) override fun c() {}\n\
                     context(b: First) override fun Second.r(x: Int) {}\n\
                 }",
            ),
            java(
                "import kotlin.gates.*; class J extends Contexts { public void c(First a) {} \
                 public void r(First a, Second b, int x) {} public void f(Num a) {} } \
                 class M extends Contexts { public void r(Second b, First a, int x) {} \
                 public void f(Bound a) {} }",
            ),
        ],
    );
    let base = "kotlin.gates/Contexts";
    for (class, name, file, expected) in [
        (
            "S",
            "c",
            0,
            vec!["S.c()".to_owned(), format!("{base}.c(Second)")],
        ),
        ("S", "r", 0, vec!["S.Second.r(Int)".to_owned()]),
        (
            "J",
            "c",
            1,
            vec!["J.c(First)".to_owned(), format!("{base}.c(Second)")],
        ),
        ("J", "r", 1, vec!["J.r(First, Second, int)".to_owned()]),
        ("J", "f", 1, vec!["J.f(Num)".to_owned()]),
        (
            "M",
            "f",
            1,
            vec!["M.f(Bound)".to_owned(), format!("{base}.f(T)")],
        ),
    ] {
        let found = sources.show_sorted(members_over_type_closure(
            sources.db(),
            sources.class(class),
            name,
            sources.file(file),
        ));
        assert_eq!(found, expected, "{class}.{name}");
    }
    let both = members_over_type_closure(sources.db(), sources.class("M"), "r", sources.file(1));
    assert_eq!(both.len(), 2, "the receiver comes after the context");
}

#[test]
fn a_static_import_tells_class_file_overloads_by_their_qualified_parameters() {
    let classes = [
        ClassFile {
            name: "a/Arg",
            access: ACC_PUBLIC,
            ..ClassFile::default()
        },
        ClassFile {
            name: "b/Arg",
            access: ACC_PUBLIC,
            ..ClassFile::default()
        },
        ClassFile {
            name: "lib/Up",
            access: ACC_PUBLIC,
            methods: &[
                (ACC_PUBLIC | ACC_STATIC, "f", "(La/Arg;)V", None),
                (ACC_PUBLIC | ACC_STATIC, "g", "(La/Arg;)V", None),
            ],
            ..ClassFile::default()
        },
        ClassFile {
            name: "lib/Low",
            access: ACC_PUBLIC,
            superclass: Some("lib/Up"),
            methods: &[
                (ACC_PUBLIC | ACC_STATIC, "f", "(Lb/Arg;)V", None),
                (ACC_PUBLIC | ACC_STATIC, "g", "(La/Arg;)V", None),
            ],
            ..ClassFile::default()
        },
    ];
    for (name, expected) in [
        ("f", &["lib/Low.f(Arg)", "lib/Up.f(Arg)"][..]),
        ("g", &["lib/Low.g(Arg)"]),
    ] {
        let source = format!("import static lib.Low.{name}; class C {{}}");
        let sources = Sources::over_classes(&classes, &[java(&source)]);
        let map = vlie_declaration_resolution::file_import_map(sources.db(), sources.files[0]);
        let bound = map.explicit.get(name).into_iter().flatten();
        let bound = bound.filter_map(|target| {
            vlie_declaration_resolution::resolve::visibility::import_target_to_resolved(
                sources.db(),
                sources.file(0),
                target,
            )
        });
        assert_eq!(sources.show_sorted(bound), expected, "{name}");
    }
}
