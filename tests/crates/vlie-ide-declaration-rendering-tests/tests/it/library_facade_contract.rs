// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;

use vlie_binary_declarations::kotlin_model::KotlinMemberInfo;
use vlie_binary_declarations::{ClassStub, MemberStub};
use vlie_ide_declaration_rendering::library::{
    LibraryDocument, Parsed, facade::*, render::render_kotlin,
};

const CALLABLES: &str =
    include_str!("../../../vlie-binary-library-tests/tests/fixtures/kotlin-callables/Callables.kt");
const TOOLS: &str = include_str!(
    "../../../vlie-binary-library-tests/tests/fixtures/kotlin-renamed-facade/Tools.kt"
);

fn stub_in(jar: &str, class: &str) -> ClassStub {
    let bytes = match jar {
        "kotlin-callables.jar" => {
            include_bytes!("../../../vlie-binary-library-tests/tests/fixtures/kotlin-callables.jar")
                .as_slice()
        }
        "kotlin-renamed-facade.jar" => include_bytes!(
            "../../../vlie-binary-library-tests/tests/fixtures/kotlin-renamed-facade.jar"
        )
        .as_slice(),
        _ => panic!("unknown fixture {jar}"),
    };
    let mut reader =
        vlie_binary_archives::JarReader::from_bytes(std::sync::Arc::from(bytes)).unwrap();
    reader.read_class(&format!("{class}.class")).unwrap()
}

fn document(class: &str, text: &str, from_source: bool) -> LibraryDocument {
    LibraryDocument {
        archive: String::new(),
        binary_name: class.to_owned(),
        language: Language::Kotlin,
        text: text.into(),
        from_source,
    }
}

/// The line of `text` that declares what `range` spans, whole where the
/// declaration is on one line.
fn line(text: &str, range: rowan::TextRange) -> &str {
    text[range].lines().next().unwrap_or_default()
}

/// Each declaration of a facade is found under its Kotlin name in the
/// facade's source and in a document rendered from the stub. The
/// declaration found is that of no other member, so the member at it is
/// the one looked for.
#[test]
fn every_facade_declaration_has_its_own_place_in_both_documents() {
    for (jar, class, source, expected) in [
        (
            "kotlin-callables.jar",
            "lib/calls/CallablesKt",
            CALLABLES,
            24,
        ),
        ("kotlin-renamed-facade.jar", "lib/tools/Tools", TOOLS, 16),
    ] {
        let stub = stub_in(jar, class);
        let source = document(class, source, true);
        let rendered = document(class, &render_kotlin(&stub, &[]), false);
        let found = |document: &LibraryDocument| pairs(&Parsed::of(document), &stub);
        for document in [&source, &rendered] {
            let found = found(document);
            let mut places: Vec<u32> = found.iter().map(|(_, id)| id.0).collect();
            places.sort_unstable();
            places.dedup();
            assert_eq!(places.len(), found.len(), "{class}");
        }
        for (at, member) in stub.members.iter().enumerate() {
            let name = match &member.kotlin_info {
                Some(KotlinMemberInfo::Function(f)) => &f.name,
                Some(KotlinMemberInfo::Property(p)) => &p.name,
                _ => continue,
            };
            let at = Declared::Member(at);
            let (_, focus) =
                locate(&Parsed::of(&source), &stub, at).expect("a declaration in source");
            assert_eq!(&source.text[focus], name.as_str());
            if member.visibility != vlie_binary_declarations::Visibility::Private {
                let (_, focus) = locate(&Parsed::of(&rendered), &stub, at)
                    .unwrap_or_else(|| panic!("{name} is in {}", rendered.text));
                assert_eq!(&rendered.text[focus], name.as_str());
            }
        }
        assert!(found(&source).len() >= expected, "{}", found(&source).len());
    }
}

/// Overloads that differ past their first parameter, in a type argument
/// or in nullability are told apart, in both documents.
#[test]
fn an_overload_is_found_by_its_whole_signature() {
    let class = "lib/tools/Tools";
    let stub = stub_in("kotlin-renamed-facade.jar", class);
    let source = document(class, TOOLS, true);
    let rendered = document(class, &render_kotlin(&stub, &[]), false);
    for (descriptor, written, shown) in [
        (
            "(Ljava/lang/String;I)I",
            "fun pick(name: String, count: Int): Int = count",
            "fun pick(name: String, count: Int): Int",
        ),
        (
            "(Ljava/lang/String;Ljava/lang/String;)I",
            "fun pick(name: String, other: String): Int = 2",
            "fun pick(name: String, other: String): Int",
        ),
        (
            "(Ljava/lang/String;Ljava/util/List;)I",
            "fun pick(name: String, names: List<String>): Int = 3",
            "fun pick(name: String, names: List<String>): Int",
        ),
    ] {
        let named = |m: &MemberStub| m.name == "pick" && m.jvm_descriptor == descriptor;
        let at = Declared::Member(stub.members.iter().position(named).expect(descriptor));
        let (full, _) = locate(&Parsed::of(&source), &stub, at).unwrap();
        assert_eq!(line(&source.text, full), written);
        let (full, _) = locate(&Parsed::of(&rendered), &stub, at).unwrap();
        assert_eq!(line(&rendered.text, full), shown);
    }
    let numbers = stub.members.iter().position(|m| m.name == "pickNumbers");
    let at = Declared::Member(numbers.unwrap());
    let (full, _) = locate(&Parsed::of(&source), &stub, at).unwrap();
    assert!(source.text[full].contains("numbers: List<Int>"));
}

/// A typealias has a declaration in both documents, a function type in
/// the rendered one as Kotlin writes it.
#[test]
fn a_typealias_is_located() {
    let class = "lib/tools/Tools";
    let stub = stub_in("kotlin-renamed-facade.jar", class);
    let rendered = document(class, &render_kotlin(&stub, &[]), false);
    let aliases = &stub.kotlin_info.as_ref().unwrap().type_aliases;
    for (name, shown) in [
        ("Row", "typealias Row = Map<String, Int>"),
        (
            "Later",
            "typealias Later<T> = suspend () -> suspend () -> T",
        ),
    ] {
        let at = aliases.iter().position(|a| a.name == name).unwrap();
        let (full, focus) = locate(&Parsed::of(&rendered), &stub, Declared::TypeAlias(at)).unwrap();
        assert_eq!(line(&rendered.text, full), shown);
        assert_eq!(&rendered.text[focus], name);
        let source = document(class, TOOLS, true);
        let (_, focus) = locate(&Parsed::of(&source), &stub, Declared::TypeAlias(at)).unwrap();
        assert_eq!(&TOOLS[focus], name);
    }
}

#[test]
fn metadata_type_aliases_share_source_type_spelling_and_recovery() {
    use vlie_binary_declarations::KotlinClassInfo;
    use vlie_binary_declarations::kotlin_model::{
        KotlinClassifier, KotlinType, KotlinTypeAlias, KotlinTypeProjection, KotlinVariance,
        KotlinVisibility,
    };

    let projection = |variance, ty| KotlinTypeProjection::Type { variance, ty };
    let mut escaped = KotlinType::class("p.Foo$Bar");
    escaped.raw_class_id = Some(Box::new("p/Foo$Bar".into()));
    let mut outer = KotlinType::class("p.Outer");
    outer.arguments = vec![projection(
        KotlinVariance::Invariant,
        KotlinType::class("kotlin.String"),
    )];
    let mut inner = KotlinType::class("p.Outer$Inner");
    inner.outer = Some(Box::new(outer));
    inner.arguments = vec![projection(
        KotlinVariance::Invariant,
        KotlinType::class("kotlin.Int"),
    )];
    inner.nullable = true;
    let mut unresolved = KotlinType::class("kotlin.Any");
    unresolved.classifier = KotlinClassifier::Unresolved;
    let mut args = KotlinType::class("kotlin.collections.List");
    args.arguments = vec![projection(KotlinVariance::Out, unresolved)];
    let alias = |name: &str, ty| KotlinTypeAlias {
        name: name.into(),
        visibility: KotlinVisibility::Public,
        type_parameters: Vec::new(),
        underlying_type: None,
        expanded_type: Some(ty),
        annotations: Vec::new(),
        hidden_api_since: None,
    };
    let mut hidden = alias("Hidden", KotlinType::class("kotlin.Int"));
    hidden.visibility = KotlinVisibility::Private;
    let mut absent = alias("Absent", KotlinType::class("kotlin.Int"));
    absent.expanded_type = None;
    let mut underlying = alias("Underlying", KotlinType::class("kotlin.Int"));
    underlying.underlying_type = underlying.expanded_type.take();
    let stub = ClassStub {
        fqn: "lib.AliasesKt".into(),
        kotlin_info: Some(KotlinClassInfo {
            is_file_facade: true,
            type_aliases: vec![
                alias("Escaped", escaped),
                alias("Nested", inner),
                alias("Recovered", args),
                hidden,
                absent,
                underlying,
            ],
            ..Default::default()
        }),
        ..Default::default()
    };
    let text = render_kotlin(&stub, &[]);
    let document = LibraryDocument {
        archive: "01".into(),
        binary_name: "lib/AliasesKt".into(),
        language: Language::Kotlin,
        text: text.into(),
        from_source: false,
    };
    let parsed = Parsed::of(&document);
    for (index, name, expected) in [
        (0, "Escaped", "typealias Escaped = p.`Foo$Bar`"),
        (
            1,
            "Nested",
            "typealias Nested = p.Outer<String>.Inner<Int>?",
        ),
        (2, "Recovered", "typealias Recovered = List<out Any>"),
        (5, "Underlying", "typealias Underlying = Int"),
    ] {
        let (full, focus) = locate(&parsed, &stub, Declared::TypeAlias(index)).unwrap();
        assert_eq!(&document.text[focus], name);
        assert_eq!(line(&document.text, full), expected);
    }
    assert!(!document.text.contains("typealias Hidden"));
    assert!(!document.text.contains("typealias Absent"));
    assert!(locate(&parsed, &stub, Declared::TypeAlias(3)).is_none());
    assert!(locate(&parsed, &stub, Declared::TypeAlias(4)).is_none());
}

#[test]
fn facade_property_overloads_match_qualified_receivers_and_context_parameters() {
    use vlie_binary_declarations::kotlin_model::{
        KotlinModifiers, KotlinProperty, KotlinType, KotlinValueParameter,
    };
    use vlie_binary_declarations::{MemberKind, TypeRef};

    let class = "p/BoxKt";
    let source = document(
        class,
        "package p\ncontext(ctx: second.Value) val first.Receiver.item: Int get() = 1\ncontext(ctx: first.Value) val second.Receiver.item: Int get() = 2\ncontext(ctx: first.Value) val first.Receiver.item: Int get() = 3",
        true,
    );
    let mut stub = ClassStub {
        fqn: "p.BoxKt".into(),
        kotlin_info: Some(vlie_binary_declarations::KotlinClassInfo {
            is_file_facade: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    let cases = [
        ("first.Value", "first.Receiver", "3"),
        ("first.Value", "second.Receiver", "2"),
        ("second.Value", "first.Receiver", "1"),
    ];
    for (context, receiver, _) in cases {
        let property = KotlinProperty {
            name: "item".into(),
            visibility: Default::default(),
            modality: Default::default(),
            member_kind: Default::default(),
            modifiers: KotlinModifiers::default(),
            type_parameters: Vec::new(),
            receiver: Some(KotlinType::class(receiver)),
            context_receivers: Vec::new(),
            context_parameters: vec![KotlinValueParameter {
                name: "ctx".into(),
                ty: KotlinType::class(context),
                declares_default: false,
                vararg_element_type: None,
                crossinline: false,
                noinline: false,
                annotations: Vec::new(),
            }],
            return_type: KotlinType::class("kotlin.Int"),
            getter: None,
            getter_contract: None,
            setter: None,
            setter_parameter: None,
            jvm: Default::default(),
            annotations: Vec::new(),
            hidden_api_since: None,
        };
        stub.members.push(MemberStub {
            name: "item".into(),
            kind: MemberKind::Property {
                is_static: true,
                is_var: false,
                is_const: false,
                is_lateinit: false,
                getter: None,
                setter: None,
                backing_field: None,
            },
            signature: vlie_binary_declarations::MemberSignature {
                return_type: Some(TypeRef::simple("int")),
                ..Default::default()
            },
            kotlin_info: Some(KotlinMemberInfo::Property(Box::new(property))),
            ..Default::default()
        });
    }
    let rendered = document(class, &render_kotlin(&stub, &[]), false);
    let attached = Parsed::of(&source);
    let generated = Parsed::of(&rendered);
    for (index, (context, receiver, body)) in cases.into_iter().enumerate() {
        let declaration = Declared::Member(index);
        let (full, focus) = locate(&attached, &stub, declaration).unwrap();
        assert_eq!(&source.text[focus], "item");
        let header = format!("context(ctx: {context}) val {receiver}.item: Int");
        assert_eq!(&source.text[full], format!("{header} get() = {body}"));
        let (full, focus) = locate(&generated, &stub, declaration).unwrap();
        assert_eq!(&rendered.text[focus], "item");
        assert_eq!(&rendered.text[full], header);
    }
}
