// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The nullability Java annotations give the types of a source declaration:
//! every position, the family's array rule, and the scope of the name.

use std::sync::Arc;

use vlie_core::Language;
use vlie_declaration_index::{
    normalize_java_class_declaration, normalize_java_member_declarations,
    normalized_java_declarations,
};
use vlie_item_tree::{ClassItem, Item, MemberItem, ParamItem, TypeParam, TypeRef};
use vlie_salsa::{FileId, TestDb};
use vlie_type_model::Nullability;

use super::{Archives, ClassFile, Log, cancel_at_each_query, compile, depending, id};

/// A type with its nullability after each part: `?` for nullable, `!` for
/// not null and nothing for unknown.
fn shown(ty: &TypeRef) -> String {
    let mark = |nullable: &Nullability| match nullable {
        Nullability::Nullable => "?",
        Nullability::NotNull => "!",
        Nullability::Unknown => "",
    };
    let list = |types: &[TypeRef]| types.iter().map(shown).collect::<Vec<_>>().join(",");
    match ty {
        TypeRef::Annotated { inner, .. } => shown(inner),
        TypeRef::Array { element, nullable } => format!("{}[]{}", shown(element), mark(nullable)),
        TypeRef::Wildcard { bound: None } => "*".to_owned(),
        TypeRef::Wildcard {
            bound: Some((_, bound)),
        } => format!("*{}", shown(bound)),
        TypeRef::Intersection(bounds) => bounds.iter().map(shown).collect::<Vec<_>>().join("&"),
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            qualifier_args,
            nullable,
        } => {
            let mut text = String::new();
            for (at, segment) in qualifier.iter().enumerate() {
                text.push_str(segment.as_str());
                if let Some(args) = qualifier_args.get(at).filter(|args| !args.is_empty()) {
                    text.push_str(&format!("<{}>", list(args)));
                }
                text.push('.');
            }
            text.push_str(name.as_str());
            if !type_args.is_empty() {
                text.push_str(&format!("<{}>", list(type_args)));
            }
            text + mark(nullable)
        }
        TypeRef::Primitive(primitive) => format!("{primitive:?}").to_lowercase(),
        other => panic!("not a Java type: {other:?}"),
    }
}

/// Every type a class declares, members in order and its header first.
fn types(class: &ClassItem) -> Vec<String> {
    fn bounds<'a>(params: &'a [TypeParam], out: &mut Vec<&'a TypeRef>) {
        out.extend(params.iter().flat_map(|param| param.bounds.iter()));
    }
    fn parameters<'a>(params: &'a [ParamItem], out: &mut Vec<&'a TypeRef>) {
        out.extend(params.iter().map(|param| &param.type_ref));
    }
    fn members<'a>(items: &'a [MemberItem], out: &mut Vec<&'a TypeRef>) {
        for member in items {
            match member {
                MemberItem::Field(field) => out.push(&field.type_ref),
                MemberItem::Method(method) => {
                    bounds(&method.type_params, out);
                    out.extend(&method.return_type);
                    parameters(&method.params, out);
                    out.extend(&method.throws);
                }
                MemberItem::Constructor(constructor) => {
                    bounds(&constructor.type_params, out);
                    parameters(&constructor.params, out);
                    out.extend(&constructor.throws);
                }
                MemberItem::Nested(class) => header(class, out),
                MemberItem::EnumConstant(constant) => members(&constant.body_members, out),
                _ => {}
            }
        }
    }
    fn header<'a>(class: &'a ClassItem, out: &mut Vec<&'a TypeRef>) {
        bounds(&class.type_params, out);
        out.extend(&class.superclass);
        out.extend(&class.interfaces);
        out.extend(&class.permits);
        parameters(&class.record_components, out);
        members(&class.members, out);
    }
    let mut out = Vec::new();
    header(class, &mut out);
    out.into_iter().map(shown).collect()
}

const FAMILIES: [&str; 4] = [
    "androidx.annotation",
    "javax.annotation",
    "org.jspecify.annotations",
    "org.jetbrains.annotations",
];

/// A workspace that declares `Nullable` in each family's package.
fn families() -> TestDb {
    let mut fixture = TestDb::new();
    for package in FAMILIES {
        fixture.add_java(&format!(
            "package {package}; public @interface Nullable {{}}"
        ));
    }
    fixture.add_java("package androidx.annotation; public @interface NonNull {}");
    fixture.add_java("package org.jspecify.annotations; public @interface NonNull {}");
    fixture
}

fn first_class(fixture: &TestDb, file: FileId) -> &Arc<ClassItem> {
    let db = fixture.db();
    normalized_java_declarations(db, db.lookup_file(file).unwrap())
        .items
        .iter()
        .find_map(|item| match item {
            Item::Class(class) => Some(class),
            _ => None,
        })
        .unwrap()
}

/// The types of the first class of each text.
fn read(mut fixture: TestDb, texts: &[String]) -> Vec<Vec<String>> {
    let files: Vec<FileId> = texts.iter().map(|text| fixture.add_java(text).1).collect();
    fixture.seal_workspace();
    files
        .into_iter()
        .map(|file| types(first_class(&fixture, file)))
        .collect()
}

/// An annotation counts for the type it is written on, and for no part
/// around it or within it. `@N` stands for the annotation.
#[test]
fn an_annotation_qualifies_the_type_it_is_written_on() {
    let cases: &[(&str, &[&str])] = &[
        ("class C { @N A f; A g; }", &["A?", "A"]),
        ("class C { A<@N B> f; }", &["A<B?>"]),
        ("class C { @N A<B> f; }", &["A<B>?"]),
        ("class C { A<B, @N D<E>, @N F> f; }", &["A<B,D<E>?,F?>"]),
        ("class C { A<D<@N B>> f; }", &["A<D<B?>>"]),
        // Wildcards, by their bounds.
        ("class C { A<? extends @N B> f; }", &["A<*B?>"]),
        ("class C { A<? super @N B> f; }", &["A<*B?>"]),
        ("class C { A<?> f; A<@N ?> g; }", &["A<*>", "A<*>"]),
        // Arrays, each dimension on its own.
        ("class C { A @N [] f; }", &["A[]?"]),
        ("class C { A @N [] [] f; }", &["A[][]?"]),
        ("class C { A [] @N [] f; }", &["A[]?[]"]),
        ("class C { D<@N A[]> f; }", &["D<A?[]>"]),
        ("class C { D<A @N []> f; }", &["D<A[]?>"]),
        ("class C { void m(A @N ... a) {} }", &["void", "A[]?"]),
        // A qualified type is annotated before its last name.
        ("class C { O.@N I f; }", &["O.I?"]),
        ("class C { O<@N A>.I<B> f; }", &["O<A?>.I<B>"]),
        ("class C { O<A>.I<@N B> f; }", &["O<A>.I<B?>"]),
        ("class C { O<A>.@N I<B> f; }", &["O<A>.I<B>?"]),
        // Headers.
        ("class C extends A<@N B> {}", &["A<B?>"]),
        ("class C implements A, D<@N B> {}", &["A", "D<B?>"]),
        ("interface C extends A<@N B> {}", &["A<B?>"]),
        ("sealed class C permits A, @N B {}", &["A", "B?"]),
        ("class C<T extends @N A, U extends B> {}", &["A?", "B"]),
        ("class C<T extends A & @N B> {}", &["A&B?"]),
        ("class C<T extends A<@N T>> {}", &["A<T?>"]),
        // Methods and constructors.
        ("class C { @N A m(B b) { return null; } }", &["A?", "B"]),
        (
            "class C { A m(@N B b, D d) { return null; } }",
            &["A", "B?", "D"],
        ),
        (
            "class C { <T extends @N A> B m() { return null; } }",
            &["A?", "B"],
        ),
        (
            "class C { void m() throws X, @N Y {} }",
            &["void", "X", "Y?"],
        ),
        ("class C { C(@N A a, B b) {} }", &["A?", "B"]),
        ("class C { <T extends @N A> C(T t) {} }", &["A?", "T"]),
        ("class C { C() throws @N X, Y {} }", &["X?", "Y"]),
        // A constructor's own annotation is none of a type.
        ("class C { @N C(A a) {} }", &["A"]),
        ("@N class C { A f; }", &["A"]),
        ("class C<@N T> { T f; }", &["T"]),
        // A primitive type is never null, so it has no mark to take.
        ("class C { @N int f; @N int[] g; }", &["int", "int[]"]),
        // Class bodies further in.
        ("class C { class I { @N A f; A g; } }", &["A?", "A"]),
        (
            "class C { interface I { D<@N A> m(); } A f; }",
            &["D<A?>", "A"],
        ),
        (
            "enum C { ONE { @N A m() { return null; } A f; }, TWO; A g; }",
            &["A?", "A", "A"],
        ),
        ("enum C { ONE { class I { @N A f; } } }", &["A?"]),
        ("@interface C { @N A value(); }", &["A?"]),
    ];
    let texts: Vec<String> = cases
        .iter()
        .map(|(text, _)| {
            format!(
                "import androidx.annotation.Nullable; {}",
                text.replace("@N", "@Nullable")
            )
        })
        .collect();
    for ((text, expected), found) in cases.iter().zip(read(families(), &texts)) {
        // An enum's implicit methods and a class's implicit superclass
        // aren't written.
        let written: Vec<&str> = found
            .iter()
            .map(String::as_str)
            .filter(|ty| !ty.starts_with('C') && !ty.starts_with("String"))
            .collect();
        let expected: Vec<&str> = expected
            .iter()
            .copied()
            .filter(|ty| *ty != "void")
            .collect();
        let written: Vec<&str> = written.into_iter().filter(|ty| *ty != "void").collect();
        assert_eq!(written, expected, "{text}");
    }
}

/// In front of an array a JSR-305 annotation is about the array, and a
/// type-use annotation about its innermost element (JLS 9.7.4). A family
/// with neither rule says nothing about either.
#[test]
fn a_leading_annotation_of_an_array_follows_its_family() {
    let cases = [
        ("@N A[] f;", ["A[]", "A[]?", "A?[]", "A?[]"]),
        ("@N A[][] f;", ["A[][]", "A[][]?", "A?[][]", "A?[][]"]),
        ("@N A f[];", ["A[]", "A[]?", "A?[]", "A?[]"]),
        ("@N A f;", ["A?", "A?", "A?", "A?"]),
        ("@N int[] f;", ["int[]", "int[]?", "int[]", "int[]"]),
        ("@N A<B>[] f;", ["A<B>[]", "A<B>[]?", "A<B>?[]", "A<B>?[]"]),
        // The brackets' own annotation comes first.
        (
            "@N A @org.jspecify.annotations.NonNull [] f;",
            ["A[]!", "A[]!", "A?[]!", "A?[]!"],
        ),
    ];
    for (at, family) in FAMILIES.into_iter().enumerate() {
        for (written, expected) in cases {
            let field = written.replace("@N", "@Nullable");
            let text = format!("import {family}.Nullable; class C {{ {field} }}");
            let varargs =
                format!("import {family}.Nullable; class C {{ void m(@Nullable A... a) {{}} }}");
            let found = read(families(), &[text, varargs]);
            assert_eq!(found[0], [expected[at]], "{written} of {family}");
            assert_eq!(
                found[1].last().unwrap(),
                cases[0].1[at],
                "varargs of {family}"
            );
        }
    }
}

/// Two annotations of one type: one on the type comes before one on the
/// declaration, and the first of a list before the rest.
#[test]
fn the_closest_annotation_decides() {
    let cases = [
        ("@Nullable @NonNull A f;", "A?"),
        ("@NonNull @Nullable A f;", "A!"),
        ("@Unknown @NonNull A f;", "A!"),
        ("@Unknown A f;", "A"),
        ("@Nullable O.@NonNull I f;", "O.I!"),
        ("@NonNull O.@Unknown I f;", "O.I!"),
        ("B<@Nullable @NonNull A> f;", "B<A?>"),
        ("B<@NonNull @Nullable A> f;", "B<A!>"),
        ("B<@Unknown @Nullable A> f;", "B<A?>"),
        ("B<@Nullable O.I> f;", "B<O.I>"),
        ("B<@Nullable O.@NonNull I> f;", "B<O.I!>"),
    ];
    let texts = cases.map(|(field, _)| {
        format!("import androidx.annotation.*; class C {{ {field} @interface Unknown {{}} }}")
    });
    for ((field, expected), found) in cases.iter().zip(read(families(), &texts)) {
        assert_eq!(found, [*expected], "{field}");
    }
}

/// A record's implicit field and accessor have the component's type. An
/// accessor the record writes has its own (JLS 8.10.3).
#[test]
fn a_record_component_gives_its_type_to_what_it_declares() {
    let header = "import androidx.annotation.Nullable; ";
    let texts = [
        "record C(@Nullable A a, B b) {}",
        "record C(@Nullable A a) { public A a() { return a; } }",
        "record C(D<@Nullable A> a) { @Nullable A other() { return null; } static @Nullable A b; }",
    ]
    .map(|text| format!("{header}{text}"));
    let mut fixture = families();
    let files = texts.map(|text| fixture.add_java(&text).1);
    fixture.seal_workspace();
    let of = |file: FileId| {
        let class = first_class(&fixture, file);
        let mut fields = Vec::new();
        let mut methods = Vec::new();
        for member in &class.members {
            match member {
                MemberItem::Field(field) => {
                    fields.push(format!("{}:{}", field.name, shown(&field.type_ref)));
                }
                MemberItem::Method(method) if method.params.is_empty() => {
                    let ty = method.return_type.as_ref().unwrap();
                    methods.push(format!("{}:{}", method.name, shown(ty)));
                }
                _ => {}
            }
        }
        fields.sort();
        methods.sort();
        methods.retain(|name| !name.starts_with("hashCode") && !name.starts_with("toString"));
        (fields, methods)
    };
    let owned = |texts: &[&str]| {
        texts
            .iter()
            .map(|text| (*text).to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        of(files[0]),
        (owned(&["a:A?", "b:B"]), owned(&["a:A?", "b:B"]))
    );
    assert_eq!(of(files[1]), (owned(&["a:A?"]), owned(&["a:A"])));
    assert_eq!(
        of(files[2]),
        (owned(&["a:D<A?>", "b:A?"]), owned(&["a:D<A?>", "other:A?"]))
    );
}

/// The scopes a simple name is read in, nearest first (JLS 6.4.1): the
/// classes around it, a single import, the package, and what is imported on
/// demand.
#[test]
fn a_nearer_declaration_takes_the_name() {
    let cases = [
        // The same class imported twice is one class (JLS 7.5.1).
        (
            "import {f}.Nullable; import {f}.Nullable; class C { {N} A f; }",
            "A?",
        ),
        (
            "import {f}.Nullable; import {f}.*; class C { {N} A f; }",
            "A?",
        ),
        (
            "import other.Nullable; import {f}.*; class C { {N} A f; }",
            "A",
        ),
        (
            "import other.*; import {f}.Nullable; class C { {N} A f; }",
            "A?",
        ),
        ("import empty.*; import {f}.*; class C { {N} A f; }", "A?"),
        // A class that can't be seen from here is none to import
        // (JLS 7.5.2).
        ("import hidden.*; import {f}.*; class C { {N} A f; }", "A?"),
        ("package hidden; import {f}.*; class C { {N} A f; }", "A"),
        // `java.lang` is a star import like any other.
        ("import {f}.*; class C { @Deprecated A f; }", "A"),
        // Classes around the use.
        (
            "import {f}.*; class C { class I { {N} A f; } @interface Nullable {} }",
            "A",
        ),
        (
            "import {f}.*; class C { {N} A f; class I { @interface Nullable {} } }",
            "A?",
        ),
        (
            "import {f}.*; enum C { ONE { {N} A f; @interface Nullable {} } }",
            "A",
        ),
        (
            "import {f}.*; enum C { ONE { {N} A f; }; @interface Nullable {} }",
            "A",
        ),
        (
            "import {f}.*; enum C { ONE { @interface Nullable {} }, TWO { {N} A f; } }",
            "A?",
        ),
        // A qualified name begins with a package only where no class has
        // its first name (JLS 6.5.2).
        ("class C { @{f}.Nullable A f; }", "A?"),
        ("import q.androidx; class C { @{f}.Nullable A f; }", "A"),
        ("import q.*; class C { @{f}.Nullable A f; }", "A"),
        ("package q; class C { @{f}.Nullable A f; }", "A"),
        (
            "class C { class I { @{f}.Nullable A f; } class androidx {} }",
            "A",
        ),
        ("class C { @{f}.Nullable A f; class annotation {} }", "A?"),
        ("class C { @{f}.Other A f; @{f}.deeper.Nullable A g; }", "A"),
        ("class C { @Nullable.Nullable A f; }", "A"),
    ];
    let mut fixture = families();
    fixture.add_java("package other; public @interface Nullable {}");
    fixture.add_java("package empty; public class Unrelated {}");
    fixture.add_java("package hidden; @interface Nullable {}");
    fixture.add_java("package q; public class androidx {}");
    let texts = cases.map(|(text, _)| {
        text.replace("{f}", "androidx.annotation")
            .replace("{N}", "@Nullable")
    });
    for ((text, expected), found) in texts
        .iter()
        .zip(cases.map(|c| c.1))
        .zip(read(fixture, &texts))
    {
        let found: Vec<&String> = found.iter().filter(|ty| ty.starts_with('A')).collect();
        assert!(!found.is_empty(), "{text}");
        assert!(found.iter().all(|ty| *ty == expected), "{text}: {found:?}");
    }
}

/// Two modules imported whole are ambiguous about a name both export, and a
/// star import comes before either (JLS 7.5.5).
#[test]
fn module_imports_are_the_last_scope() {
    let mut fixture = TestDb::new();
    for (module, package) in [
        ("one", "androidx.annotation"),
        ("two", "org.jspecify.annotations"),
        ("plain", "unrelated"),
    ] {
        let java = Language::Java;
        let info = format!("module {module} {{ exports {package}; }}");
        fixture.add_file_at(&format!("/w/{module}/module-info.java"), &info, java);
        let directory = package.replace('.', "/");
        let (class, kind) = if module == "plain" {
            ("Plain", "class")
        } else {
            ("Nullable", "@interface")
        };
        fixture.add_file_at(
            &format!("/w/{module}/{directory}/{class}.java"),
            &format!("package {package}; public {kind} {class} {{}}"),
            java,
        );
    }
    fixture.add_file_at(
        "/w/other/other/Nullable.java",
        "package other; public @interface Nullable {}",
        Language::Java,
    );
    let cases = [
        ("import module one;", "A?"),
        ("import module two;", "A?"),
        ("import module one; import module one;", "A?"),
        ("import module one; import module plain;", "A?"),
        ("import module plain;", "A"),
        ("import module gone; import module one;", "A?"),
        ("import module one; import module two;", "A"),
        (
            "import module one; import module two; import androidx.annotation.*;",
            "A?",
        ),
        ("import module one; import other.*;", "A"),
        (
            "import module one; import module two; import other.Nullable;",
            "A",
        ),
    ];
    let files: Vec<FileId> = cases
        .iter()
        .enumerate()
        .map(|(at, (imports, _))| {
            let text = format!("{imports} class C {{ @Nullable A f; }}");
            fixture
                .add_file_at(&format!("/w/app/C{at}.java"), &text, Language::Java)
                .1
        })
        .collect();
    fixture.seal_workspace();
    for ((imports, expected), file) in cases.into_iter().zip(files) {
        assert_eq!(types(first_class(&fixture, file)), [expected], "{imports}");
    }
}

/// An annotation is read from the archives too, and only by a file whose
/// compilation has it.
#[test]
fn an_annotation_comes_from_what_the_file_can_see() {
    let mut archives = Archives::new();
    archives.add(
        "library.jar",
        &[
            ClassFile {
                flags: 0x2601,
                ..ClassFile::new("javax/annotation/Nullable")
            },
            // Package access.
            ClassFile {
                flags: 0x2600,
                ..ClassFile::new("lombok/NonNull")
            },
        ],
    );
    let mut fixture = TestDb::new();
    let (_, source) =
        fixture.add_java("package androidx.annotation; public @interface Nullable {}");
    let text = "class C { @javax.annotation.Nullable A a; @androidx.annotation.Nullable A b; \
                @lombok.NonNull A c; }";
    let (_, seeing) = fixture.add_java(text);
    let (_, alone) = fixture.add_java(text);
    let (_, lombok) = fixture.add_java("package lombok; class C { @NonNull A a; }");
    fixture.seal_workspace();
    archives.install(&mut fixture);
    compile(
        &mut fixture,
        &[
            (source, "lib"),
            (seeing, "app"),
            (alone, "other"),
            (lombok, "app"),
        ],
        [
            ("lib", depending(&[])),
            ("app", depending(&["lib"])),
            ("other", depending(&[])),
        ],
    );
    assert_eq!(types(first_class(&fixture, seeing)), ["A?", "A?", "A"]);
    assert_eq!(types(first_class(&fixture, alone)), ["A?", "A", "A"]);
    assert_eq!(types(first_class(&fixture, lombok)), ["A!"]);
    assert_eq!(id("app").name, "app");
}

/// A class an annotation changes nothing of stays the parsed one, and its
/// neighbor is copied.
#[test]
fn only_a_changed_class_is_copied() {
    let mut fixture = families();
    let (source, _) = fixture.add_java(
        "import androidx.annotation.Nullable; class Plain { A f; } \
         class Primitive { @Nullable int f; } class Changed { @Nullable A f; } \
         class Shadow { @Nullable A f; @interface Nullable {} }",
    );
    let (unresolved, _) = fixture.add_java("class C { @Nullable A f; }");
    fixture.seal_workspace();
    let db = fixture.db();
    let raw = vlie_item_tree::queries::item_tree(db, source);
    let made = normalized_java_declarations(db, source);
    let kept: Vec<bool> = raw
        .items
        .iter()
        .zip(&made.items)
        .map(|(raw, made)| match (raw, made) {
            (Item::Class(raw), Item::Class(made)) => Arc::ptr_eq(raw, made),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(kept, [true, true, false, true]);
    let raw = vlie_item_tree::queries::item_tree(db, unresolved);
    assert!(Arc::ptr_eq(
        raw,
        normalized_java_declarations(db, unresolved)
    ));
}

/// The two functions for classes of bodies read a Java file's scope, and
/// leave Kotlin declarations as they are.
#[test]
fn only_java_declarations_are_classified() {
    let mut fixture = families();
    let text = "import androidx.annotation.Nullable; class C { @Nullable A f; A g; \
                class Nullable2 {} }";
    let (java, file) = fixture.add_java(text);
    let (kotlin, _) = fixture.add_kotlin("import androidx.annotation.Nullable\nclass K");
    fixture.seal_workspace();
    let db = fixture.db();
    let Item::Class(raw) = &vlie_item_tree::queries::item_tree(db, java).items[0] else {
        panic!("no class")
    };
    let raw = ClassItem::clone(raw);
    assert_eq!(types(&raw), ["A", "A"]);
    for (source, expected) in [(java, first_class(&fixture, file).as_ref()), (kotlin, &raw)] {
        let mut class = raw.clone();
        normalize_java_class_declaration(db, source, &mut class);
        assert_eq!(&class, expected);
        let mut members = raw.members.clone();
        normalize_java_member_declarations(db, source, &mut members);
        assert_eq!(members, expected.members);
    }
    // A body has no name of its own, but its member classes count.
    let mut shadowing = fixture_members("class C { @Nullable A f; @interface Nullable {} }");
    let before = shadowing.clone();
    normalize_java_member_declarations(db, java, &mut shadowing);
    assert_eq!(shadowing, before);
}

fn fixture_members(text: &str) -> Box<[MemberItem]> {
    let (fixture, source) = TestDb::single_java(text);
    let Item::Class(class) = &vlie_item_tree::queries::item_tree(fixture.db(), source).items[0]
    else {
        panic!("no class")
    };
    class.members.clone()
}

/// An edit that changes what an annotation means gives what a new workspace
/// gives, and a body edit in the annotation's file runs nothing.
#[test]
fn an_edit_of_the_annotation_classifies_again() {
    let (mut fixture, log) = Log::of_new_db();
    let (annotation, _) =
        fixture.add_java("package androidx.annotation; public @interface Nullable {}");
    let (other, _) = fixture.add_java("package other; class Unrelated {}");
    let (source, file) = fixture
        .add_java("import androidx.annotation.*; import other.*; class C { @Nullable A f; }");
    let (_, plain) = fixture.add_java("class Plain { A f; }");
    fixture.seal_workspace();
    let read = |fixture: &TestDb| types(first_class(fixture, file));
    assert_eq!(read(&fixture), ["A?"]);
    assert_eq!(types(first_class(&fixture, plain)), ["A"]);
    for (edited, text, expected) in [
        (other, "package other; public @interface Nullable {}", "A"),
        (other, "package other; @interface Nullable {}", "A?"),
        (
            annotation,
            "package androidx.annotation; @interface Nullable {}",
            "A",
        ),
        (
            annotation,
            "package androidx.annotation; public @interface Nullable {}",
            "A?",
        ),
        (
            source,
            "import androidx.annotation.*; class C { @Nullable A f; class Nullable {} }",
            "A",
        ),
        (source, "import other.*; class C { @Nullable A f; }", "A"),
        (
            source,
            "import androidx.annotation.*; class C { @Nullable A f; }",
            "A?",
        ),
    ] {
        fixture.set_file_text(edited, text);
        assert_eq!(read(&fixture), [expected], "{text}");
        let again = log.runs("normalized_java_declarations", || {
            assert_eq!(types(first_class(&fixture, plain)), ["A"]);
        });
        assert_eq!(again, 0, "a file without an annotation ran after {text}");
    }
    fixture.set_file_text(
        other,
        "package other; class Unrelated { void m() { int a; } }",
    );
    let again = log.runs("normalized_java_declarations", || {
        assert_eq!(read(&fixture), ["A?"]);
    });
    assert!(again <= 1);
    fixture.set_file_text(
        other,
        "package other; class Unrelated { void m() { int b; } }",
    );
    let again = log.runs("normalized_java_declarations", || {
        assert_eq!(read(&fixture), ["A?"]);
    });
    assert_eq!(again, 0);
}

/// A classification stopped at any of its queries is whole the next time.
#[test]
fn a_cancelled_classification_is_made_again() {
    let queries = cancel_at_each_query(
        |fixture| {
            fixture.add_java("package androidx.annotation; public @interface Nullable {}");
            fixture.add_java("package other; public @interface Plain {}");
            fixture.add_java(
                "import androidx.annotation.*; import other.*; \
                 class C { @Nullable A f; B<@Nullable A> g; }",
            );
            fixture.seal_workspace();
        },
        |db| {
            let source = db.lookup_file(FileId::new(2)).unwrap();
            let Item::Class(class) = &normalized_java_declarations(db, source).items[0] else {
                panic!("no class")
            };
            let found = types(class);
            assert_eq!(found, ["A?", "B<A?>"]);
            found
        },
    );
    assert!(queries > 3, "{queries}");
}
