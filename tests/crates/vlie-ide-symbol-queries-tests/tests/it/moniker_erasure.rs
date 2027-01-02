// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_core::Language;
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::{DefKind, MemberId};
use vlie_ide_symbol_queries::moniker::{
    array_element_in, erased_parameters, identity, moniker, own_variable_erasure, same_erasure,
    type_descriptor,
};
use vlie_ide_symbol_queries::navigation::{symbol_at, symbol_view, type_decl};
use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_item_tree::{Name, TypeRef};
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_test_mocks::TestDb;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

fn at(text: &str, spelling: &str, occurrence: usize) -> TextSize {
    TextSize::of(&text[..text.match_indices(spelling).nth(occurrence).unwrap().0])
}

fn member<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    text: &str,
    spelling: &str,
) -> MemberId<'db> {
    let DefKind::Function(m) = symbol_at(db, file, at(text, spelling, 0)).unwrap() else {
        panic!("expected a callable at {spelling}");
    };
    m
}

#[test]
fn bounded_overloads_have_distinct_jvm_identities_in_java_and_kotlin() {
    for (language, text) in [
        (
            Language::Java,
            "package p; class Bound {} class T {} class Box { public <T extends Bound> void take(T x) {} public void take(Object x) {} }",
        ),
        (
            Language::Kotlin,
            "package p\nopen class Bound\nclass T\nclass Box { fun <T : Bound> take(x: T) {}\n fun take(x: Any) {} }",
        ),
    ] {
        let mut fixture = TestDb::new();
        fixture.add_java("package java.lang; public class Object {}");
        let (file, _) = fixture.add_file_lang(text, language);
        fixture.seal_workspace();
        let db = fixture.db();
        let declared = [0, 1].map(|n| symbol_at(db, file, at(text, "take(", n)).unwrap());
        let keys = declared
            .each_ref()
            .map(|symbol| SymbolId::of(db, symbol).unwrap());
        assert_eq!(keys[0].key, "p/Box#take(Lp/Bound;)", "{language:?}");
        assert_eq!(
            keys[1].key, "p/Box#take(Ljava/lang/Object;)",
            "{language:?}"
        );
        for (index, key) in keys.iter().enumerate() {
            assert!(
                key.resolve(db) == Some(declared[index]),
                "{language:?}: {key:?}"
            );
            assert_eq!(
                moniker(db, file, at(text, "take(", index))
                    .unwrap()
                    .identifier,
                key.key
            );
        }
    }
}

#[test]
fn constructor_array_and_nested_generic_bound_erasure_uses_declaring_scope() {
    let text = "package p; class Bound {} class U {} class Outer<T extends Bound> { <U extends Bound> Outer(U x) {} Outer(Object x) {} class Inner { void take(T[] values) {} <X extends Y, Y extends Bound> void chain(X x) {} } }";
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    let (file, _) = fixture.add_java(text);
    fixture.seal_workspace();
    let db = fixture.db();
    let view = symbol_view(db, file);
    let DefKind::Type(outer) = symbol_at(db, file, at(text, "Outer<", 0)).unwrap() else {
        panic!("expected class");
    };
    let decl = type_decl(db, view, outer);
    let members = decl.members(db);
    let constructors = members
        .iter()
        .filter(|member| matches!(member.kind, MemberDeclKind::Constructor { .. }));
    let mut keys = constructors
        .map(|member| {
            let symbol = DefKind::Constructor(MemberId::new(outer, member.member_index));
            let key = SymbolId::of(db, &symbol).unwrap();
            assert!(key.resolve(db) == Some(symbol));
            key.key
        })
        .collect::<Vec<_>>();
    keys.sort();
    assert_eq!(
        keys,
        [
            "p/Outer#<init>(Ljava/lang/Object;)",
            "p/Outer#<init>(Lp/Bound;)"
        ]
    );
    let take = member(db, file, text, "take(");
    let chain = member(db, file, text, "chain(");
    assert_eq!(
        identity(db, view, &DefKind::Function(take)).unwrap().0,
        "p/Outer$Inner#take([Lp/Bound;)"
    );
    assert_eq!(
        identity(db, view, &DefKind::Function(chain)).unwrap().0,
        "p/Outer$Inner#chain(Lp/Bound;)"
    );
    let take_parameters = erased_parameters(db, view, take.owner, take.index);
    assert_eq!(take_parameters[0].0.as_deref(), Some("[Lp/Bound;"));
    assert!(own_variable_erasure(db, view, take, &take_parameters[0].1).is_none());
    let chain_parameters = erased_parameters(db, view, chain.owner, chain.index);
    assert_eq!(
        own_variable_erasure(db, view, chain, &chain_parameters[0].1).as_deref(),
        Some("Lp/Bound;")
    );
}

#[test]
fn kotlin_type_alias_bounds_and_array_dimensions_erase_to_the_expanded_bound() {
    let text = "package p\nopen class Bound\ntypealias Alias = Bound\nclass Outer<A : Alias> { inner class Inner { fun take(values: Array<A>) {}\n fun <T : Alias> own(value: T) {} } }";
    let (mut fixture, file) = TestDb::single_kotlin(text);
    fixture.seal_workspace();
    let db = fixture.db();
    let view = symbol_view(db, file);
    let take = member(db, file, text, "take(");
    let own = member(db, file, text, "own(");
    assert_eq!(
        identity(db, view, &DefKind::Function(take)).unwrap().0,
        "p/Outer$Inner#take([Lp/Bound;)"
    );
    assert_eq!(
        identity(db, view, &DefKind::Function(own)).unwrap().0,
        "p/Outer$Inner#own(Lp/Bound;)"
    );
    let params = erased_parameters(db, view, take.owner, take.index);
    assert_eq!(params[0].0.as_deref(), Some("[Lp/Bound;"));
    let (_, dimensions, boxed) = array_element_in(db, take.owner, &params[0].1);
    assert_eq!((dimensions, boxed), (1, true));
    let own_params = erased_parameters(db, view, own.owner, own.index);
    assert_eq!(
        own_variable_erasure(db, view, own, &own_params[0].1).as_deref(),
        Some("Lp/Bound;")
    );
}

#[test]
fn primitive_descriptors_match_jvm_boxing_and_array_rules() {
    let fixture = TestDb::new();
    let db = fixture.db();
    for (primitive, letter, wrapper) in [
        (PrimitiveType::Boolean, "Z", "Boolean"),
        (PrimitiveType::Byte, "B", "Byte"),
        (PrimitiveType::Short, "S", "Short"),
        (PrimitiveType::Int, "I", "Integer"),
        (PrimitiveType::Long, "J", "Long"),
        (PrimitiveType::Float, "F", "Float"),
        (PrimitiveType::Double, "D", "Double"),
        (PrimitiveType::Char, "C", "Character"),
    ] {
        let value = Type::new_primitive(db, primitive);
        assert_eq!(type_descriptor(db, value, false).as_deref(), Some(letter));
        assert_eq!(
            type_descriptor(db, value, true),
            Some(format!("Ljava/lang/{wrapper};"))
        );
        let array = Type::new(db, TypeKind::Array(value), Nullability::NotNull);
        assert_eq!(
            type_descriptor(db, array, false),
            Some(format!("[{letter}"))
        );
        assert!(vlie_ide_symbol_queries::moniker::is_box_of(
            &format!("Ljava/lang/{wrapper};"),
            letter
        ));
        assert!(!vlie_ide_symbol_queries::moniker::is_box_of(
            &format!("Ljava/lang/{wrapper};"),
            "V"
        ));
    }
    assert_eq!(
        type_descriptor(db, Type::new_unit(db), false).as_deref(),
        Some("Lkotlin/Unit;")
    );
    assert_eq!(type_descriptor(db, Type::new_error(db), false), None);
}

#[test]
fn unresolved_written_types_are_compared_conservatively() {
    let unknown = |name| TypeRef::Named {
        qualifier: Box::default(),
        name: Name::new(name),
        type_args: Box::default(),
        qualifier_args: Box::default(),
        nullable: Nullability::Unknown,
    };
    let a = unknown("A");
    let b = unknown("B");
    assert!(same_erasure(&[(None, a.clone())], &[(None, a.clone())]));
    assert!(!same_erasure(&[(None, a.clone())], &[(None, b)]));
    assert!(same_erasure(
        &[(None, TypeRef::Error)],
        &[(None, a.clone())]
    ));
    assert!(!same_erasure(
        &[(Some("I".into()), a.clone())],
        &[(Some("J".into()), a.clone())]
    ));
    assert!(!same_erasure(&[(None, a)], &[]));
}

#[test]
fn type_descriptor_of_function_types_uses_receiver_and_suspend_arity() {
    let fixture = TestDb::new();
    let db = fixture.db();
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let unit = Type::new_unit(db);
    for (receiver, count, suspend, expected) in [
        (None, 0, false, "Lkotlin/jvm/functions/Function0;"),
        (Some(int), 2, false, "Lkotlin/jvm/functions/Function3;"),
        (Some(int), 20, true, "Lkotlin/jvm/functions/Function22;"),
        (Some(int), 21, true, "Lkotlin/jvm/functions/FunctionN;"),
    ] {
        let function = Type::new(
            db,
            TypeKind::Function {
                receiver,
                params: vec![int; count].into_boxed_slice(),
                ret: unit,
                suspend,
            },
            Nullability::NotNull,
        );
        assert_eq!(
            type_descriptor(db, function, false).as_deref(),
            Some(expected)
        );
    }
}

#[test]
fn enclosing_type_variable_bounds_resolve_in_the_declaration_that_wrote_them() {
    for (language, text) in [
        (
            Language::Java,
            "package p; class Bound {} class Outer<T extends Bound> { class Inner { class Bound {} void take(T value) {} } }",
        ),
        (
            Language::Kotlin,
            "package p\nopen class Bound\nclass Outer<T : Bound> { inner class Inner { inner class Bound\n fun take(value: T) {} } }",
        ),
    ] {
        let mut fixture = TestDb::new();
        let (file, _) = fixture.add_file_lang(text, language);
        fixture.seal_workspace();
        let db = fixture.db();
        let id = member(db, file, text, "take(");
        let view = symbol_view(db, file);
        let symbol = DefKind::Function(id);
        assert_eq!(
            identity(db, view, &symbol).unwrap().0,
            "p/Outer$Inner#take(Lp/Bound;)",
            "{language:?}"
        );
        let params = erased_parameters(db, view, id.owner, id.index);
        assert_eq!(params[0].0.as_deref(), Some("Lp/Bound;"), "{language:?}");
        assert!(own_variable_erasure(db, view, id, &params[0].1).is_none());
    }
}

#[test]
fn source_erasure_preserves_boxed_primitive_arrays_variance_and_nested_dimensions() {
    let text = "fun sink(a: Array<out Int>, b: Array<in Int>, c: Array<*>, d: Array<Array<Int?>>, e: IntArray, f: Int?, g: (Int) -> Unit) {}";
    let (mut fixture, file) = TestDb::single_kotlin(text);
    fixture.seal_workspace();
    let db = fixture.db();
    let view = symbol_view(db, file);
    let id = member(db, file, text, "sink(");
    let params = erased_parameters(db, view, id.owner, id.index);
    let descriptors: Vec<_> = params.iter().map(|(erased, _)| erased.as_deref()).collect();
    assert_eq!(
        descriptors,
        [
            Some("[Ljava/lang/Integer;"),
            Some("[Ljava/lang/Object;"),
            Some("[Ljava/lang/Object;"),
            Some("[[Ljava/lang/Integer;"),
            Some("[I"),
            Some("Ljava/lang/Integer;"),
            Some("Lkotlin/jvm/functions/Function1;")
        ]
    );
    let expected = "([Ljava/lang/Integer;[Ljava/lang/Object;[Ljava/lang/Object;[[Ljava/lang/Integer;[ILjava/lang/Integer;Lkotlin/jvm/functions/Function1;)";
    let moniker = identity(db, view, &DefKind::Function(id)).unwrap().0;
    assert!(moniker.ends_with(expected), "{moniker}");
}

#[test]
fn malformed_type_variable_cycles_and_static_boundaries_have_conservative_erasure() {
    let text = "class Bound {} class Outer<T extends Bound> { static <U> void own(U x) {} static class Static { void unbound(T x) {} } <A extends B, B extends A> void cycle(A x) {} }";
    let (mut fixture, file) = TestDb::single_java(text);
    fixture.seal_workspace();
    let db = fixture.db();
    let view = symbol_view(db, file);
    for name in ["own(", "unbound(", "cycle("] {
        let id = member(db, file, text, name);
        let params = erased_parameters(db, view, id.owner, id.index);
        let expected = if name == "unbound(" {
            None
        } else {
            Some("Ljava/lang/Object;")
        };
        assert_eq!(params[0].0.as_deref(), expected, "{name}");
        assert!(
            identity(db, view, &DefKind::Function(id))
                .unwrap()
                .0
                .ends_with("(Ljava/lang/Object;)")
        );
    }
}

/// The JVM prepends an enclosing receiver to an inner constructor, while
/// its source callable has only the declared parameters. Both Java and
/// Kotlin preserve the same logical moniker on the two sides.
#[test]
fn inner_constructor_monikers_match_source_and_classfile_parameters() {
    use rowan::TextSize;
    use vlie_declaration_types::MemberDeclKind;
    use vlie_hir_queries::{DefKind, MemberId};
    use vlie_ide_symbol_queries::moniker::identity;
    use vlie_ide_symbol_queries::navigation::type_decl;
    use vlie_salsa::{Language, TestDb};
    use vlie_test_mocks::MemoryBinaryArchiveReader;

    fn constructors<'db>(
        db: &'db dyn vlie_salsa::Db,
        view: vlie_declaration_index::ClassViewKey<'db>,
        owner: vlie_salsa::TypeId<'db>,
    ) -> Vec<String> {
        let declaration = type_decl(db, view, owner);
        declaration
            .members(db)
            .iter()
            .filter(|member| matches!(member.kind, MemberDeclKind::Constructor { .. }))
            .map(|member| {
                let kind = DefKind::Constructor(MemberId::new(owner, member.member_index));
                identity(db, view, &kind).unwrap().0
            })
            .collect::<Vec<_>>()
    }
    for (language, text, archive, package, outer, inner, expected) in [
        (
            Language::Java,
            "class Outer { class Plain { Plain(int x) {} } }",
            "inner",
            "",
            "Outer",
            "Plain",
            "Outer$Plain#<init>(I)",
        ),
        (
            Language::Java,
            "class Outer { class SelfTyped { SelfTyped(Outer x) {} } }",
            "inner",
            "",
            "Outer",
            "SelfTyped",
            "Outer$SelfTyped#<init>(LOuter;)",
        ),
        (
            Language::Kotlin,
            "package shaded.ann\nclass Foo\nclass AnnotatedHolder<T : Foo> { inner class Inner(x: Foo) {} }",
            "relocated-annotations.jar",
            "shaded.ann",
            "AnnotatedHolder",
            "Inner",
            "shaded/ann/AnnotatedHolder$Inner#<init>(Lshaded/ann/Foo;)",
        ),
    ] {
        let mut source = TestDb::new();
        let (file, _) = source.add_file_at(
            if language == Language::Java {
                "Outer.java"
            } else {
                "Outer.kt"
            },
            text,
            language,
        );
        source.seal_workspace();
        let at =
            TextSize::of(&text[..text.find(&format!("class {inner}")).unwrap() + "class ".len()]);
        let DefKind::Type(source_owner) =
            vlie_ide_symbol_queries::navigation::symbol_at(source.db(), file, at).unwrap()
        else {
            panic!("expected class");
        };
        let view = vlie_ide_symbol_queries::navigation::symbol_view(source.db(), file);
        assert_eq!(constructors(source.db(), view, source_owner), [expected]);
        let mut compiler = TestDb::new();
        compiler.add_java("package java.lang; public class Object {}");
        compiler.seal_workspace();
        let mut reader = MemoryBinaryArchiveReader::default();
        let entry = if archive == "inner" {
            let outer_class = vlie_test_mocks::class_file("Outer", 52);
            reader.insert_zip("virtual/inner.jar".into(), &[
                ("Outer.class", &outer_class),
                ("Outer$Plain.class", include_bytes!("../../../vlie-binary-library-tests/tests/fixtures/inner/Outer$Plain.class")),
                ("Outer$SelfTyped.class", include_bytes!("../../../vlie-binary-library-tests/tests/fixtures/inner/Outer$SelfTyped.class")),
            ])
        } else {
            reader.insert_archive(
                "virtual/relocated.jar".into(),
                include_bytes!(
                    "../../../vlie-binary-library-tests/tests/fixtures/relocated-annotations.jar"
                ),
            )
        };
        reader.install(compiler.db_mut(), vec![entry]);
        let db = compiler.db();
        let compiled_owner = vlie_ide_symbol_queries::archive::type_in_archive(
            db,
            0,
            package,
            &[outer.into(), inner.into()],
        )
        .unwrap();
        assert_eq!(
            constructors(
                db,
                vlie_declaration_index::ClassViewKey::POOL,
                compiled_owner
            ),
            [expected]
        );
    }
}

#[test]
fn enum_constructor_monikers_match_source_and_compiled_enum_parameters() {
    use rowan::TextSize;
    use vlie_declaration_index::ClassViewKey;
    use vlie_declaration_types::MemberDeclKind;
    use vlie_hir_queries::{DefKind, MemberId};
    use vlie_ide_symbol_queries::{
        archive::type_in_archive, moniker::identity, navigation::type_decl, symbol_at,
    };
    use vlie_salsa::{Language, TestDb};
    use vlie_test_mocks::MemoryBinaryArchiveReader;

    fn keys<'db>(db: &'db dyn vlie_salsa::Db, owner: vlie_salsa::TypeId<'db>) -> Vec<String> {
        let view = ClassViewKey::POOL;
        let mut keys = type_decl(db, view, owner)
            .members(db)
            .iter()
            .filter(|m| matches!(m.kind, MemberDeclKind::Constructor { .. }))
            .map(|m| {
                identity(
                    db,
                    view,
                    &DefKind::Constructor(MemberId::new(owner, m.member_index)),
                )
                .unwrap()
                .0
            })
            .collect::<Vec<_>>();
        keys.sort();
        keys
    }
    for (language, name, text) in [
        (
            Language::Java,
            "JavaChoice",
            "package fixture; enum JavaChoice { A, B(1); JavaChoice() {} JavaChoice(int count) {} }",
        ),
        (
            Language::Kotlin,
            "KotlinChoice",
            "package fixture\nenum class KotlinChoice(val count: Int) { A(1), B; constructor() : this(0) }",
        ),
    ] {
        let mut source = TestDb::new();
        let file = source.add_file_lang(text, language).0;
        source.seal_workspace();
        let at = TextSize::of(&text[..text.find(name).unwrap()]);
        let DefKind::Type(owner) = symbol_at(source.db(), file, at).unwrap() else {
            panic!("enum");
        };
        let expected = vec![
            format!("fixture/{name}#<init>()"),
            format!("fixture/{name}#<init>(I)"),
        ];
        assert_eq!(keys(source.db(), owner), expected);
        let mut reader = MemoryBinaryArchiveReader::default();
        let jar = reader.insert_archive(
            "virtual/owner.jar".into(),
            include_bytes!("../../../vlie-test-mocks/fixtures/owner-contracts.jar"),
        );
        let mut compiled = TestDb::new();
        compiled.seal_workspace();
        reader.install(compiled.db_mut(), vec![jar]);
        let owner = type_in_archive(compiled.db(), 0, "fixture", &[name.into()]).unwrap();
        assert_eq!(keys(compiled.db(), owner), expected);
    }
}
