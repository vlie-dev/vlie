// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests of `vlie_ide_source_generation::types` for Kotlin and KotlinScript
//! (`types/kotlin.rs`).

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_declaration_index::ClassViewKey;
use vlie_ide_source_generation::types::{Scope, Slot, TypeWriter, Unrepresentable, type_node};
use vlie_salsa::{Db, DeclOrigin, FqName, SourceFile, TestDb, TypeId};
use vlie_type_model::{
    CaptureSite, InferVarFlavour, InferVarId, IntegerConstant, Nullability, PrimitiveType, Type,
    TypeArg, TypeKind,
};

const STUBS: &[(Language, &str)] = &[
    (Language::Java, "package java.lang; public class Object {}"),
    (
        Language::Java,
        "package java.lang; public final class String {}",
    ),
    (
        Language::Java,
        "package java.util; public interface List<E> {}",
    ),
    (
        Language::Java,
        "package java.util; public interface Map<K, V> {}",
    ),
    (
        Language::Kotlin,
        "package kotlin\nclass Any\nclass String\nclass Int\nclass Unit\nclass Nothing",
    ),
    (
        Language::Kotlin,
        "package kotlin.collections\ninterface List<out E>\ninterface MutableList<E> : List<E>",
    ),
];

struct KotlinCase {
    db: TestDb,
    file: SourceFile,
}

impl KotlinCase {
    fn new(others: &[(Language, &str)], lang: Language, main: &str) -> Self {
        let mut db = TestDb::new();
        for &(l, text) in STUBS.iter().chain(others) {
            db.add_file_lang(text, l);
        }
        let file = db.add_file_lang(main, lang).0;
        db.seal_workspace();
        Self { db, file }
    }

    fn at(&self) -> TextSize {
        let offset = self
            .file
            .content(self.db.db())
            .find("/*^*/")
            .expect("/*^*/");
        TextSize::try_from(offset).expect("offset")
    }

    fn expr_ty(&self) -> Type<'_> {
        let text = self.file.content(self.db.db());
        let start = text.find("/*<*/").expect("start") + "/*<*/".len();
        let end = text.find("/*>*/").expect("end");
        let range = TextRange::new(
            TextSize::try_from(start).expect("start"),
            TextSize::try_from(end).expect("end"),
        );
        vlie_ide_symbol_queries::expression_types::expression_type(self.db.db(), self.file, range)
            .expect("expression type")
    }

    fn write_ty(&self, ty: Type<'_>) -> Result<(String, Vec<String>), Unrepresentable> {
        let scope = Scope {
            at: self.at(),
            slot: Slot::Other,
        };
        type_node(self.db.db(), self.file, scope, ty).map(|n| {
            (
                n.syntax.syntax().text().to_string(),
                n.imports.iter().map(ToString::to_string).collect(),
            )
        })
    }
}

fn applied<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: Vec<TypeArg<'db>>,
    outer: Option<Type<'db>>,
    nullability: Nullability,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: args.into(),
            outer,
        },
        nullability,
    )
}

#[test]
fn kotlin_writes_never_and_unit_with_and_without_nullability() {
    let case = KotlinCase::new(&[], Language::Kotlin, "package p\nfun f() { /*^*/ }\n");
    let db = case.db.db();

    let never = Type::new(db, TypeKind::Never, Nullability::NotNull);
    assert_eq!(case.write_ty(never), Ok(("Nothing".to_owned(), Vec::new())));

    let nullable_never = Type::new(db, TypeKind::Never, Nullability::Nullable);
    assert_eq!(
        case.write_ty(nullable_never),
        Ok(("Nothing?".to_owned(), Vec::new()))
    );

    let unit = Type::new(db, TypeKind::Unit, Nullability::NotNull);
    assert_eq!(case.write_ty(unit), Ok(("Unit".to_owned(), Vec::new())));
}

#[test]
fn kotlin_writes_suspend_receiver_nested_and_nullable_function_types() {
    let case = KotlinCase::new(&[], Language::Kotlin, "package p\nfun f() { /*^*/ }\n");
    let db = case.db.db();
    let str_id = vlie_declaration_index::resolve_type_id(db, "kotlin", "String").expect("String");
    let int_id = vlie_declaration_index::resolve_type_id(db, "kotlin", "Int").expect("Int");
    let str_ty = applied(db, str_id, Vec::new(), None, Nullability::NotNull);
    let int_ty = applied(db, int_id, Vec::new(), None, Nullability::NotNull);
    let unit_ty = Type::new(db, TypeKind::Unit, Nullability::NotNull);
    let never_ty = Type::new(db, TypeKind::Never, Nullability::NotNull);

    // suspend receiver function: `suspend String.(Int) -> Unit`
    let suspend_recv = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(str_ty),
            params: Box::new([int_ty]),
            ret: unit_ty,
            suspend: true,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        case.write_ty(suspend_recv),
        Ok(("suspend String.(Int) -> Unit".to_owned(), Vec::new()))
    );

    // Nullable suspend receiver function: `(suspend String.() -> Nothing)?`
    let nullable_suspend_recv = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(str_ty),
            params: Box::default(),
            ret: never_ty,
            suspend: true,
        },
        Nullability::Nullable,
    );
    assert_eq!(
        case.write_ty(nullable_suspend_recv),
        Ok(("(suspend String.() -> Nothing)?".to_owned(), Vec::new()))
    );

    // Nested higher-order function: `(() -> Int) -> String`
    let inner_fn = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::default(),
            ret: int_ty,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let outer_fn = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([inner_fn]),
            ret: str_ty,
            suspend: false,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        case.write_ty(outer_fn),
        Ok(("(() -> Int) -> String".to_owned(), Vec::new()))
    );
}

#[test]
fn kotlin_writes_inner_class_with_generic_outer_arguments() {
    let outer_kt = "package lib\nclass Outer<T> { inner class Inner<U>\n class Nested }\n";
    let case = KotlinCase::new(
        &[(Language::Kotlin, outer_kt)],
        Language::Kotlin,
        "package p\nfun f() { /*^*/ }\n",
    );
    let db = case.db.db();
    let view = ClassViewKey::of_file(db, case.file.file_id(db));
    let outer_id = vlie_declaration_index::resolve_type_id(db, "lib", "Outer").expect("Outer");
    let inner_id = vlie_declaration_index::declared_nested_type_id_in(db, view, outer_id, "Inner")
        .expect("Inner");
    let nested_id =
        vlie_declaration_index::declared_nested_type_id_in(db, view, outer_id, "Nested")
            .expect("Nested");
    let str_id = vlie_declaration_index::resolve_type_id(db, "kotlin", "String").expect("String");
    let int_id = vlie_declaration_index::resolve_type_id(db, "kotlin", "Int").expect("Int");
    let str_ty = applied(db, str_id, Vec::new(), None, Nullability::NotNull);
    let int_ty = applied(db, int_id, Vec::new(), None, Nullability::NotNull);

    let outer_ty = applied(
        db,
        outer_id,
        vec![TypeArg::Invariant(str_ty)],
        None,
        Nullability::NotNull,
    );
    let inner_ty = applied(
        db,
        inner_id,
        vec![TypeArg::Invariant(int_ty)],
        Some(outer_ty),
        Nullability::NotNull,
    );
    assert_eq!(
        case.write_ty(inner_ty),
        Ok((
            "Outer<String>.Inner<Int>".to_owned(),
            vec!["lib.Outer".to_owned()]
        ))
    );

    // Non-inner nested class imports `lib.Outer.Nested` directly.
    let nested_ty = applied(db, nested_id, Vec::new(), None, Nullability::NotNull);
    assert_eq!(
        case.write_ty(nested_ty),
        Ok(("Nested".to_owned(), vec!["lib.Outer.Nested".to_owned()]))
    );
}

#[test]
fn kotlin_writes_raw_java_generic_classes_with_star_projections() {
    let java_raw = "package lib;\n\
                    import java.util.List;\n\
                    import java.util.Map;\n\
                    public class RawSource {\n\
                        public static List rawList() { return null; }\n\
                        public static Map rawMap() { return null; }\n\
                    }\n";
    let main_list = "package p\nfun f() { /*^*/ val x = /*<*/lib.RawSource.rawList()/*>*/ }\n";
    let case_list = KotlinCase::new(&[(Language::Java, java_raw)], Language::Kotlin, main_list);
    assert_eq!(
        case_list.write_ty(case_list.expr_ty()),
        Ok(("MutableList<*>?".to_owned(), Vec::new()))
    );

    let main_map = "package p\nfun f() { /*^*/ val x = /*<*/lib.RawSource.rawMap()/*>*/ }\n";
    let case_map = KotlinCase::new(&[(Language::Java, java_raw)], Language::Kotlin, main_map);
    let (text, _) = case_map.write_ty(case_map.expr_ty()).expect("raw map");
    assert!(text.ends_with("<*, *>?"), "{text}");
}

#[test]
fn kotlin_writes_all_four_type_projection_variances() {
    let box_kt = "package lib\nclass Box<T>\n";
    let case = KotlinCase::new(
        &[(Language::Kotlin, box_kt)],
        Language::Kotlin,
        "package p\nimport lib.Box\nfun f() { /*^*/ }\n",
    );
    let db = case.db.db();
    let box_id = vlie_declaration_index::resolve_type_id(db, "lib", "Box").expect("Box");
    let str_id = vlie_declaration_index::resolve_type_id(db, "kotlin", "String").expect("String");
    let str_ty = applied(db, str_id, Vec::new(), None, Nullability::NotNull);

    for (arg, expected) in [
        (TypeArg::Invariant(str_ty), "Box<String>"),
        (TypeArg::Covariant(str_ty), "Box<out String>"),
        (TypeArg::Contravariant(str_ty), "Box<in String>"),
        (TypeArg::Star, "Box<*>"),
    ] {
        let ty = applied(db, box_id, vec![arg], None, Nullability::NotNull);
        assert_eq!(case.write_ty(ty), Ok((expected.to_owned(), Vec::new())));
    }
}

#[test]
fn kotlin_refuses_invalid_identifier_segments_with_invalid_name() {
    let case = KotlinCase::new(&[], Language::Kotlin, "package p\nfun f() { /*^*/ }\n");
    let db = case.db.db();
    let bad_id = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("lib", &["bad`name"]),
    );
    let bad_ty = applied(db, bad_id, Vec::new(), None, Nullability::NotNull);
    assert_eq!(case.write_ty(bad_ty), Err(Unrepresentable::InvalidName));
}

#[test]
fn kotlin_refuses_not_denotable_kinds_captured_integer_literal_infer_var_and_error() {
    let case = KotlinCase::new(&[], Language::Kotlin, "package p\nfun f() { /*^*/ }\n");
    let db = case.db.db();
    let list_id =
        vlie_declaration_index::resolve_type_id(db, "kotlin.collections", "List").expect("List");
    let any_id = vlie_declaration_index::resolve_type_id(db, "kotlin", "Any").expect("Any");
    let any_ty = applied(db, any_id, Vec::new(), None, Nullability::NotNull);

    let captured = Type::new(
        db,
        TypeKind::Captured {
            owner: list_id,
            index: 0,
            upper: any_ty,
            lower: None,
            site: CaptureSite::Expression(1),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    let int_lit = Type::new(
        db,
        TypeKind::IntegerLiteral(IntegerConstant {
            value: Some(42),
            unsigned: false,
        }),
        Nullability::NotNull,
    );
    let infer_var = Type::new(
        db,
        TypeKind::InferVar {
            id: InferVarId::new(3),
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let err_ty = Type::new(db, TypeKind::Error, Nullability::NotNull);

    for bad in [captured, int_lit, infer_var, err_ty] {
        assert_eq!(
            case.write_ty(bad),
            Err(Unrepresentable::NotDenotable),
            "{bad:?}"
        );
    }
}

#[test]
fn kotlin_maps_primitive_and_array_through_kotlin_reading() {
    let case = KotlinCase::new(&[], Language::Kotlin, "package p\nfun f() { /*^*/ }\n");
    let db = case.db.db();
    let int_prim = Type::new(
        db,
        TypeKind::Primitive(PrimitiveType::Int),
        Nullability::NotNull,
    );
    assert_eq!(case.write_ty(int_prim), Ok(("Int".to_owned(), Vec::new())));

    let int_arr = Type::new(db, TypeKind::Array(int_prim), Nullability::NotNull);
    assert_eq!(
        case.write_ty(int_arr),
        Ok(("IntArray".to_owned(), Vec::new()))
    );
}

#[test]
fn kotlin_script_files_write_types_and_roll_back_imports_on_error() {
    let box_kt = "package lib\nclass Box<T>\n";
    let case = KotlinCase::new(
        &[(Language::Kotlin, box_kt)],
        Language::KotlinScript,
        "val x = 1\n/*^*/\n",
    );
    let db = case.db.db();
    let box_id = vlie_declaration_index::resolve_type_id(db, "lib", "Box").expect("Box");
    let str_id = vlie_declaration_index::resolve_type_id(db, "kotlin", "String").expect("String");
    let str_ty = applied(db, str_id, Vec::new(), None, Nullability::NotNull);
    let anon_id = TypeId::new(
        db,
        DeclOrigin::Anonymous {
            file: case.file.file_id(db),
            top_level: Some(0),
            nesting: Box::default(),
            owner: vlie_salsa::BodyOwner::Member(0),
            inner: Box::default(),
            anon_index: 0,
        },
        FqName::from_segments("", &["$anon"]),
    );
    let anon_ty = applied(db, anon_id, Vec::new(), None, Nullability::NotNull);

    let mut writer = TypeWriter::new(db, case.file, case.at());
    // Refused nested type must not leak `lib.Box` into imports.
    let bad = applied(
        db,
        box_id,
        vec![TypeArg::Invariant(anon_ty)],
        None,
        Nullability::NotNull,
    );
    assert_eq!(
        writer.write(bad, Slot::Other).map(|_| ()),
        Err(Unrepresentable::Anonymous)
    );
    assert!(writer.imports().is_empty());

    let good = applied(
        db,
        box_id,
        vec![TypeArg::Invariant(str_ty)],
        None,
        Nullability::NotNull,
    );
    let syntax = writer.write(good, Slot::Other).expect("kts write");
    assert_eq!(syntax.syntax().text().to_string(), "Box<String>");
    assert_eq!(writer.imports(), ["lib.Box"]);
}
