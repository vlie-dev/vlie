// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;

use vlie_binary_declarations::{ClassStub, MemberStub};
use vlie_binary_declarations::kotlin_model::KotlinMemberInfo;
use vlie_ide_declaration_rendering::library::{LibraryDocument, Parsed, facade::*, render::render_kotlin};

const CALLABLES: &str = include_str!(
    "../../../vlie-binary-library-tests/tests/fixtures/kotlin-callables/Callables.kt"
);
const TOOLS: &str = include_str!(
    "../../../vlie-binary-library-tests/tests/fixtures/kotlin-renamed-facade/Tools.kt"
);

fn stub_in(jar: &str, class: &str) -> ClassStub {
    let jar = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures")
        .join(jar);
    let mut reader = vlie_binary_archives::JarReader::from_path(&jar).unwrap();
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
        let (full, focus) =
            locate(&Parsed::of(&rendered), &stub, Declared::TypeAlias(at)).unwrap();
        assert_eq!(line(&rendered.text, full), shown);
        assert_eq!(&rendered.text[focus], name);
        let source = document(class, TOOLS, true);
        let (_, focus) = locate(&Parsed::of(&source), &stub, Declared::TypeAlias(at)).unwrap();
        assert_eq!(&TOOLS[focus], name);
    }
}
