// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_binary_declarations::{ClassStub, MemberKind, MemberStub, TypeRef};
use vlie_core::Language;
use vlie_ide_declaration_rendering::library::{
    render::{render_java, render_kotlin},
    *,
};
use vlie_salsa::FqName;

mod names;
mod source_scan;

pub(super) fn member(
    name: &str,
    kind: MemberKind,
    params: Vec<TypeRef>,
    ret: Option<TypeRef>,
) -> MemberStub {
    MemberStub {
        name: name.into(),
        kind,
        signature: vlie_binary_declarations::MemberSignature {
            param_types: params,
            return_type: ret,
            ..Default::default()
        },
        ..Default::default()
    }
}

pub(super) fn stub(fqn: &str, members: Vec<MemberStub>) -> ClassStub {
    ClassStub {
        fqn: fqn.into(),
        members,
        ..Default::default()
    }
}

pub(super) fn document(text: String, language: Language) -> LibraryDocument {
    LibraryDocument {
        archive: "00".into(),
        binary_name: "p/Box".into(),
        language,
        text: text.into(),
        from_source: false,
    }
}

pub(super) fn method(name: &str, params: Vec<TypeRef>, ret: Option<TypeRef>) -> MemberStub {
    member(
        name,
        MemberKind::Method {
            is_static: false,
            is_default: false,
            is_vararg: false,
        },
        params,
        ret,
    )
}

/// ADR-0448: a rendered Java stub parses, and a member's range in it
/// spans that member's declaration.
#[test]
fn a_rendered_java_stub_locates_its_members() {
    let fqn = FqName::new("p".into(), Box::new(["Box".into()]));
    let class = stub(
        "p.Box",
        vec![
            method("size", vec![], Some(TypeRef::simple("int"))),
            method(
                "put",
                vec![TypeRef::simple("java.lang.String"), TypeRef::simple("int")],
                None,
            ),
            member(
                "LIMIT",
                MemberKind::Field {
                    is_static: true,
                    is_volatile: false,
                },
                vec![],
                Some(TypeRef::simple("long")),
            ),
        ],
    );
    let doc = document(render_java(&class, &[]), Language::Java);
    assert!(
        doc.text
            .contains("public void put(String arg0, int arg1) {}"),
        "{}",
        doc.text
    );
    for m in &class.members {
        let (full, focus) =
            locate(&Parsed::of(&doc), &fqn, Some(m)).unwrap_or_else(|| panic!("{}", doc.text));
        assert_eq!(&doc.text[focus], m.name.as_str());
        assert!(full.contains_range(focus));
    }
    let (_, focus) = locate(&Parsed::of(&doc), &fqn, None).unwrap();
    assert_eq!(&doc.text[focus], "Box");
}

/// A rendered stub names a parameter the class file names, and `argN` for
/// one it leaves nameless, which a declaration needs to parse.
#[test]
fn a_rendered_stub_keeps_the_parameter_names_a_class_file_gives() {
    let mut put = method(
        "put",
        vec![TypeRef::simple("java.lang.String"), TypeRef::simple("int")],
        None,
    );
    put.signature.param_names = Box::new([Some("key".into()), None]);
    let class = stub("p.Box", vec![put]);
    let text = render_java(&class, &[]);
    assert!(
        text.contains("public void put(String key, int arg1) {}"),
        "{text}"
    );
}

/// A Kotlin class renders as Kotlin, its property once and without its
/// accessors, and the property is located by name.
#[test]
fn a_rendered_kotlin_stub_shows_properties_without_accessors() {
    let fqn = FqName::new("p".into(), Box::new(["Box".into()]));
    let mut class = stub(
        "p.Box",
        vec![
            member(
                "size",
                MemberKind::Property {
                    is_static: false,
                    is_var: true,
                    is_const: false,
                    is_lateinit: false,
                    getter: Some("getSize".into()),
                    setter: Some("setSize".into()),
                    backing_field: None,
                },
                vec![],
                Some(TypeRef::simple("int")),
            ),
            method("getSize", vec![], Some(TypeRef::simple("int"))),
            method("grow", vec![TypeRef::simple("int")], None),
        ],
    );
    class.kotlin_info = Some(vlie_binary_declarations::KotlinClassInfo::default());
    let doc = document(render_kotlin(&class, &[]), Language::Kotlin);
    assert!(doc.text.contains("var size: Int"), "{}", doc.text);
    assert!(!doc.text.contains("getSize"), "{}", doc.text);
    assert!(doc.text.contains("fun grow(arg0: Int)"), "{}", doc.text);
    let (_, focus) = locate(&Parsed::of(&doc), &fqn, Some(&class.members[0])).unwrap();
    assert_eq!(&doc.text[focus], "size");
}

/// The names `matching_parameter_names` gives the member `name` of the
/// stub parameter types `params` in the class `text`, joined by commas.
fn matched_names(text: &str, name: &str, params: Vec<TypeRef>) -> Option<String> {
    let doc = document(text.to_owned(), Language::Java);
    let parsed = Parsed::of(&doc);
    let fqn = FqName::new("p".into(), Box::new(["Box".into()]));
    let class = vlie_declaration_index::class_item_for_fqn(parsed.tree(), &fqn).unwrap();
    let member = method(name, params, None);
    let names = parameters::matching_parameter_names(class, &[member], Language::Java);
    names[0].as_ref().map(|names| names.join(","))
}

/// REQ-8706: overloads are told apart by their parameter types, a type
/// variable matching only the variable a class file's `Signature` keeps, and
/// an overload no one declaration fits gets no names rather than another's.
#[test]
fn a_source_overload_is_matched_by_its_parameter_types() {
    let text = "package p;\nclass Box<E> {\n\
        <T> void put(T value) {}\n void put(String text) {}\n\
        static <E> void of(E e1) {}\n static <E> void of(E... elements) {}\n\
        <U> void same(U first) {}\n <V> void same(V second) {}\n}";
    let string = TypeRef::simple("java.lang.String");
    let var = |name: &str| TypeRef::TypeVariable(name.into());
    assert_eq!(
        matched_names(text, "put", vec![var("T")]).as_deref(),
        Some("value")
    );
    assert_eq!(
        matched_names(text, "put", vec![string]).as_deref(),
        Some("text")
    );
    assert_eq!(
        matched_names(text, "of", vec![var("E")]).as_deref(),
        Some("e1")
    );
    assert_eq!(
        matched_names(text, "of", vec![TypeRef::array(var("E"), 1)]).as_deref(),
        Some("elements")
    );
    // A class file without a `Signature` erases `T` to its bound.
    assert_eq!(
        matched_names(text, "put", vec![TypeRef::simple("java.lang.Object")]).as_deref(),
        Some("value")
    );
    // Two declarations fit alike: neither name is known to be right.
    assert_eq!(
        matched_names(text, "same", vec![TypeRef::simple("java.lang.Object")]),
        None
    );
}

/// A Kotlin parameter named with a hard keyword is quoted, so the rendered
/// declaration parses.
#[test]
fn a_rendered_kotlin_stub_quotes_a_keyword_parameter_name() {
    let mut grow = method("grow", vec![TypeRef::simple("int")], None);
    grow.signature.param_names = Box::new([Some("in".into())]);
    let mut class = stub("p.Box", vec![grow]);
    class.kotlin_info = Some(vlie_binary_declarations::KotlinClassInfo::default());
    let text = render_kotlin(&class, &[]);
    assert!(text.contains("fun grow(`in`: Int)"), "{text}");
}

#[test]
fn annotated_java_overloads_keep_their_erased_types() {
    let source = "package p; class Box { void put(java.lang.@Nullable String text) {} void put(Object @Nullable ... values) {} }";
    assert_eq!(
        matched_names(source, "put", vec![TypeRef::simple("java.lang.String")]).as_deref(),
        Some("text")
    );
    assert_eq!(
        matched_names(
            source,
            "put",
            vec![TypeRef::array(TypeRef::simple("java.lang.Object"), 1)]
        )
        .as_deref(),
        Some("values")
    );
}

/// The selected overload's range is recovered from Kotlin and annotated Java source.
#[test]
fn library_overloads_match_kotlin_and_annotated_java_parameters() {
    let kotlin = concat!(
        "package p\nclass Box {\n",
        "fun nextBytes(n: Int): Int = 0\n",
        "fun nextBytes(buffer: ByteArray): Int = 0\n",
        "fun put(value: Any) {}\n",
        "fun put(value: Array<String>) {}\n",
        "fun apply(value: (Int) -> String) {}\n",
        "fun apply(value: Int) {}\n}"
    );
    let java = concat!(
        "package p; class Box { void put(String args) {} ",
        "void put(@Nullable Object @Nullable ... args) {} }"
    );
    let fqn = FqName::new("p".into(), Box::new(["Box".into()]));
    let mut doc = document(kotlin.into(), Language::Kotlin);
    doc.from_source = true;
    for (name, ty, header) in [
        ("nextBytes", TypeRef::simple("int"), "nextBytes(n: Int)"),
        (
            "nextBytes",
            TypeRef::array(TypeRef::simple("byte"), 1),
            "nextBytes(buffer: ByteArray)",
        ),
        (
            "put",
            TypeRef::simple("java.lang.Object"),
            "put(value: Any)",
        ),
        (
            "put",
            TypeRef::array(TypeRef::simple("java.lang.String"), 1),
            "put(value: Array<String>)",
        ),
        (
            "apply",
            TypeRef::simple("kotlin.jvm.functions.Function1"),
            "apply(value: (Int) -> String)",
        ),
    ] {
        let (_, focus) = locate(&Parsed::of(&doc), &fqn, Some(&method(name, vec![ty], None)))
            .unwrap_or_else(|| panic!("{header}"));
        assert_eq!(
            usize::from(focus.start()),
            kotlin.find(header).unwrap(),
            "{header}"
        );
    }
    let unmatched = method("nextBytes", vec![TypeRef::simple("long")], None);
    assert!(locate(&Parsed::of(&doc), &fqn, Some(&unmatched)).is_none());
    let doc = document(java.into(), Language::Java);
    let (_, focus) = locate(
        &Parsed::of(&doc),
        &fqn,
        Some(&method(
            "put",
            vec![TypeRef::array(TypeRef::simple("java.lang.Object"), 1)],
            None,
        )),
    )
    .unwrap();
    assert_eq!(
        usize::from(focus.start()),
        java.find("put(@Nullable").unwrap()
    );
}

/// Rendered Java declares names as Java writes them: a Kotlin keyword is one
/// as it stands, a Java keyword a class file names a parameter with gives
/// way to `argN`, and a member no Java name can spell is left out.
#[test]
fn a_rendered_java_stub_uses_java_names() {
    let mut when = method("when", vec![TypeRef::simple("int")], None);
    when.signature.param_names = Box::new([Some("default".into())]);
    let class = stub(
        "p.Box",
        vec![
            when,
            method("two-words", vec![], None),
            method("fun", vec![], None),
        ],
    );
    let doc = document(render_java(&class, &[]), Language::Java);
    assert!(
        doc.text.contains("public void when(int arg0) {}"),
        "{}",
        doc.text
    );
    assert!(!doc.text.contains("two-words"), "{}", doc.text);
    let fqn = FqName::new("p".into(), Box::new(["Box".into()]));
    for index in [0, 2] {
        let member = &class.members[index];
        let (_, focus) = locate(&Parsed::of(&doc), &fqn, Some(member)).unwrap();
        assert_eq!(&doc.text[focus], member.name.as_str());
    }
}

/// A record without components is a record, and a sealed type names the
/// types it permits.
#[test]
fn a_rendered_java_stub_keeps_records_and_sealed_types() {
    let mut empty = stub("p.Empty", vec![]);
    empty.superclass = Some(TypeRef::simple("java.lang.Record"));
    let text = render_java(&empty, &[]);
    assert!(text.contains("record Empty() {"), "{text}");
    let mut shape = stub("p.Shape", vec![]);
    shape.kind = vlie_binary_declarations::ClassKind::Interface;
    shape.modality = vlie_binary_declarations::Modality::Sealed;
    shape.permitted_subclasses = vec![TypeRef::simple("p.Square"), TypeRef::simple("p.Circle")];
    let text = render_java(&shape, &[]);
    assert!(
        text.contains("public sealed interface Shape permits p.Square, p.Circle {"),
        "{text}"
    );
}

/// Rendered Kotlin quotes a package segment and a class that a keyword
/// names, and declares an enum class's entries, so each is located.
#[test]
fn a_rendered_kotlin_stub_quotes_names_and_declares_entries() {
    let mut class = stub(
        "in.co.object",
        vec![
            member("RED", MemberKind::EnumConstant, vec![], None),
            member("when", MemberKind::EnumConstant, vec![], None),
            method("mix", vec![], None),
        ],
    );
    class.kotlin_info = Some(vlie_binary_declarations::KotlinClassInfo {
        kind: vlie_binary_declarations::KotlinClassKind::EnumClass,
        ..Default::default()
    });
    let doc = document(render_kotlin(&class, &[]), Language::Kotlin);
    assert!(doc.text.contains("package `in`.co\n"), "{}", doc.text);
    assert!(doc.text.contains("enum class `object` {"), "{}", doc.text);
    let parsed = Parsed::of(&doc);
    let package = parsed.tree().package.as_ref().expect("rendered package");
    assert_eq!(
        package
            .segments()
            .iter()
            .map(|name| name.as_str())
            .collect::<Vec<_>>(),
        ["in", "co"]
    );
    let fqn = FqName::new("in.co".into(), Box::new(["object".into()]));
    for (index, written) in [(0, "RED"), (1, "`when`"), (2, "mix")] {
        let (_, focus) = locate(&Parsed::of(&doc), &fqn, Some(&class.members[index]))
            .unwrap_or_else(|| panic!("{written}: {}", doc.text));
        assert_eq!(&doc.text[focus], written);
    }
}

/// A type of another package is written by its qualified name, which a
/// keyword in it would end without backticks.
#[test]
fn a_rendered_kotlin_stub_quotes_a_keyword_in_a_type_name() {
    let mut class = stub(
        "p.Box",
        vec![method("open", vec![TypeRef::simple("in.co.object")], None)],
    );
    class.kotlin_info = Some(vlie_binary_declarations::KotlinClassInfo::default());
    let text = render_kotlin(&class, &[]);
    assert!(text.contains("fun open(arg0: `in`.co.`object`)"), "{text}");
}

/// A use of a type parameter named by a Kotlin keyword has the backticks of
/// its declaration. Java's rendering has none, and neither has a plain name.
#[test]
fn a_rendered_stub_quotes_a_type_parameter_where_it_is_used() {
    let of = |name: &str| TypeRef::TypeVariable(name.into());
    let mut class = stub(
        "p.Box",
        vec![method(
            "swap",
            vec![of("object"), of("T")],
            Some(of("object")),
        )],
    );
    class.type_params = ["object", "T"]
        .map(|name| vlie_binary_declarations::TypeParam {
            name: name.into(),
            bounds: vec![],
        })
        .into();
    let java = render_java(&class, &[]);
    assert!(
        java.contains("public object swap(object arg0, T arg1)"),
        "{java}"
    );
    class.kotlin_info = Some(vlie_binary_declarations::KotlinClassInfo::default());
    let kotlin = render_kotlin(&class, &[]);
    assert!(kotlin.contains("class Box<`object`, T>"), "{kotlin}");
    assert!(
        kotlin.contains("fun swap(arg0: `object`, arg1: T): `object`"),
        "{kotlin}"
    );
}

/// A source file is read no further than the limit, whatever size the
/// archive states.
#[test]
fn an_endless_source_file_is_not_read() {
    assert!(sources::read_source(std::io::repeat(b' ')).is_none());
    assert_eq!(
        sources::read_source(&b"class A {}"[..]).unwrap(),
        "class A {}"
    );
}
