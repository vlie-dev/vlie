// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
use vlie_types::{CaptureSite, Nullability, PrimitiveType, Type};

fn new_db() -> TestDb {
    TestDb::default()
}

fn int_ty(db: &dyn Db) -> Type<'_> {
    Type::new_primitive(db, PrimitiveType::Int)
}

fn printer(db: &dyn Db) -> TypePrinter<'_> {
    TypePrinter::new(db)
}

#[test]
fn error_type() {
    let db = new_db();
    let p = printer(db.db());
    assert_eq!(p.display_type(Type::new_error(db.db())), "<error>");
}

#[test]
fn postponed_type() {
    let db = new_db();
    let p = printer(db.db());
    let postponed = Type::new(
        db.db(),
        TypeKind::InferVar {
            id: vlie_types::InferVarId::new(0),
            flavour: vlie_types::InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    assert_eq!(p.display_type(postponed), "<postponed>");
}

#[test]
fn never_type() {
    let db = new_db();
    let p = printer(db.db());
    let never = Type::new_never(db.db(), Nullability::NotNull);
    assert_eq!(p.display_type(never), "Nothing");
}

#[test]
fn never_nullable() {
    let db = new_db();
    let p = printer(db.db());
    let null = Type::null_type(db.db());
    assert_eq!(p.display_type(null), "Nothing?");
}

#[test]
fn unit_type() {
    let db = new_db();
    let p = printer(db.db());
    assert_eq!(p.display_type(Type::new_unit(db.db())), "Unit");
}

#[test]
fn primitive_int() {
    let db = new_db();
    let p = printer(db.db());
    assert_eq!(p.display_type(int_ty(db.db())), "Int");
}

#[test]
fn primitive_boolean() {
    let db = new_db();
    let p = printer(db.db());
    let t = Type::new_primitive(db.db(), PrimitiveType::Boolean);
    assert_eq!(p.display_type(t), "Boolean");
}

#[test]
fn function_type_simple() {
    let db = new_db();
    let p = printer(db.db());
    let param = int_ty(db.db());
    let ret = Type::new_unit(db.db());
    let ft = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([param]),
            ret,
            suspend: false,
        },
        Nullability::NotNull,
    );
    assert_eq!(p.display_type(ft), "(Int) -> Unit");
}

#[test]
fn function_type_multi_param() {
    let db = new_db();
    let p = printer(db.db());
    let a = int_ty(db.db());
    let b = Type::new_primitive(db.db(), PrimitiveType::Boolean);
    let ret = Type::new_unit(db.db());
    let ft = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([a, b]),
            ret,
            suspend: false,
        },
        Nullability::NotNull,
    );
    assert_eq!(p.display_type(ft), "(Int, Boolean) -> Unit");
}

#[test]
fn function_type_with_receiver() {
    let db = new_db();
    let p = printer(db.db());
    let recv = Type::new_primitive(db.db(), PrimitiveType::Boolean);
    let param = int_ty(db.db());
    let ret = Type::new_unit(db.db());
    let ft = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: Some(recv),
            params: Box::new([param]),
            ret,
            suspend: false,
        },
        Nullability::NotNull,
    );
    assert_eq!(p.display_type(ft), "Boolean.(Int) -> Unit");
}

#[test]
fn function_type_suspend() {
    let db = new_db();
    let p = printer(db.db());
    let param = int_ty(db.db());
    let ret = Type::new_unit(db.db());
    let ft = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([param]),
            ret,
            suspend: true,
        },
        Nullability::NotNull,
    );
    assert_eq!(p.display_type(ft), "suspend (Int) -> Unit");
}

#[test]
fn java_void() {
    let db = new_db();
    let p = printer(db.db()).with_kotlin_style(false);
    assert_eq!(p.display_type(Type::new_unit(db.db())), "void");
}

#[test]
fn java_never() {
    let db = new_db();
    let p = printer(db.db()).with_kotlin_style(false);
    let never = Type::new_never(db.db(), Nullability::NotNull);
    assert_eq!(p.display_type(never), "<never>");
}

#[test]
fn intersection_type() {
    let db = new_db();
    let p = printer(db.db());
    let a = int_ty(db.db());
    let b = Type::new_primitive(db.db(), PrimitiveType::Boolean);
    let it = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([a, b])),
        Nullability::NotNull,
    );
    assert_eq!(p.display_type(it), "Int & Boolean");
}

#[test]
fn flexible_type_displays_lower() {
    let db = new_db();
    let p = printer(db.db());
    let lower = int_ty(db.db());
    let upper = int_ty(db.db());
    let ft = Type::new(
        db.db(),
        TypeKind::Flexible { lower, upper },
        Nullability::Unknown,
    );
    // Nullability::Unknown adds the ! suffix
    assert_eq!(p.display_type(ft), "Int!");
}

#[test]
fn nullability_suffixes() {
    let db = new_db();
    let p = printer(db.db());
    let not_null = Type::new_never(db.db(), Nullability::NotNull);
    let nullable = Type::null_type(db.db());
    let unknown = Type::new_never(db.db(), Nullability::Unknown);
    assert_eq!(p.display_type(not_null), "Nothing");
    assert_eq!(p.display_type(nullable), "Nothing?");
    assert_eq!(p.display_type(unknown), "Nothing!");
}

#[test]
fn type_arg_star() {
    let db = new_db();
    let p = printer(db.db());
    assert_eq!(p.display_type_arg(&TypeArg::Star), "*");
}

#[test]
fn type_arg_invariant() {
    let db = new_db();
    let p = printer(db.db());
    let arg = TypeArg::Invariant(int_ty(db.db()));
    assert_eq!(p.display_type_arg(&arg), "Int");
}

#[test]
fn type_arg_covariant_kotlin() {
    let db = new_db();
    let p = printer(db.db());
    let arg = TypeArg::Covariant(int_ty(db.db()));
    assert_eq!(p.display_type_arg(&arg), "out Int");
}

#[test]
fn type_arg_covariant_java() {
    let db = new_db();
    let p = printer(db.db()).with_kotlin_style(false);
    let arg = TypeArg::Covariant(int_ty(db.db()));
    assert_eq!(p.display_type_arg(&arg), "? extends int");
}

#[test]
fn type_arg_contravariant_kotlin() {
    let db = new_db();
    let p = printer(db.db());
    let arg = TypeArg::Contravariant(int_ty(db.db()));
    assert_eq!(p.display_type_arg(&arg), "in Int");
}

#[test]
fn type_arg_contravariant_java() {
    let db = new_db();
    let p = printer(db.db()).with_kotlin_style(false);
    let arg = TypeArg::Contravariant(int_ty(db.db()));
    assert_eq!(p.display_type_arg(&arg), "? super int");
}

#[test]
fn type_arg_star_java() {
    let db = new_db();
    let p = printer(db.db()).with_kotlin_style(false);
    assert_eq!(p.display_type_arg(&TypeArg::Star), "?");
}

#[test]
fn truncation_fires_at_max_depth() {
    let db = new_db();
    let p = printer(db.db()).with_max_depth(2);
    let inner = int_ty(db.db());
    let arr1 = Type::new(db.db(), TypeKind::Array(inner), Nullability::NotNull);
    let arr2 = Type::new(db.db(), TypeKind::Array(arr1), Nullability::NotNull);
    let arr3 = Type::new(db.db(), TypeKind::Array(arr2), Nullability::NotNull);
    // depth 0: Array<...> → depth 1: Array<...> → depth 2 >= max → "...";
    // the innermost primitive array never reaches its own element.
    assert_eq!(p.display_type(arr3), "Array<Array<...>>");
}

#[test]
fn truncation_fires_java_style() {
    let db = new_db();
    let p = printer(db.db()).with_max_depth(2).with_kotlin_style(false);
    let inner = int_ty(db.db());
    let arr1 = Type::new(db.db(), TypeKind::Array(inner), Nullability::NotNull);
    let arr2 = Type::new(db.db(), TypeKind::Array(arr1), Nullability::NotNull);
    assert_eq!(p.display_type(arr2), "...[][]");
}

#[test]
fn array_kotlin_style() {
    let db = new_db();
    let p = printer(db.db());
    let elem = int_ty(db.db());
    let arr = Type::new(db.db(), TypeKind::Array(elem), Nullability::NotNull);
    assert_eq!(p.display_type(arr), "IntArray");
}

#[test]
fn kotlin_primitive_full_names() {
    let db = new_db();
    let p = printer(db.db()).with_short_names(false);
    let int = int_ty(db.db());
    assert_eq!(p.display_type(int), "kotlin.Int");
    let arr = Type::new(db.db(), TypeKind::Array(int), Nullability::NotNull);
    assert_eq!(p.display_type(arr), "kotlin.IntArray");
}

#[test]
fn kotlin_primitive_arrays_all() {
    let db = new_db();
    let p = printer(db.db());
    for (prim, name) in [
        (PrimitiveType::Boolean, "BooleanArray"),
        (PrimitiveType::Byte, "ByteArray"),
        (PrimitiveType::Short, "ShortArray"),
        (PrimitiveType::Int, "IntArray"),
        (PrimitiveType::Long, "LongArray"),
        (PrimitiveType::Float, "FloatArray"),
        (PrimitiveType::Double, "DoubleArray"),
        (PrimitiveType::Char, "CharArray"),
    ] {
        let elem = Type::new_primitive(db.db(), prim);
        let arr = Type::new(db.db(), TypeKind::Array(elem), Nullability::NotNull);
        assert_eq!(p.display_type(arr), name);
    }
}

#[test]
fn array_java_style() {
    let db = new_db();
    let p = printer(db.db()).with_kotlin_style(false);
    let elem = int_ty(db.db());
    let arr = Type::new(db.db(), TypeKind::Array(elem), Nullability::NotNull);
    assert_eq!(p.display_type(arr), "int[]");
}

#[test]
fn type_param_fallback_format() {
    let db = new_db();
    let p = printer(db.db());
    // DeclOrigin::Error yields a synthetic TypeId whose type_params list is empty,
    // so any index falls through to the "T{n}" fallback.
    let owner = TypeId::new(
        db.db(),
        DeclOrigin::Error,
        FqName::from_segments("test", &["Foo"]),
    );
    let ty = Type::new(
        db.db(),
        TypeKind::TypeParam { owner, index: 3 },
        Nullability::NotNull,
    );
    assert_eq!(p.display_type(ty), "T3");
}

#[test]
fn function_type_no_params() {
    let db = new_db();
    let p = printer(db.db());
    let ret = Type::new_unit(db.db());
    let ft = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret,
            suspend: false,
        },
        Nullability::NotNull,
    );
    assert_eq!(p.display_type(ft), "() -> Unit");
}

#[test]
fn function_type_suspend_with_receiver() {
    let db = new_db();
    let p = printer(db.db());
    let recv = int_ty(db.db());
    let ret = Type::new_unit(db.db());
    let ft = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: Some(recv),
            params: Box::new([]),
            ret,
            suspend: true,
        },
        Nullability::NotNull,
    );
    assert_eq!(p.display_type(ft), "suspend Int.() -> Unit");
}

#[test]
fn function_type_nullable() {
    let db = new_db();
    let p = printer(db.db());
    let ret = Type::new_unit(db.db());
    let ft = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([int_ty(db.db())]),
            ret,
            suspend: false,
        },
        Nullability::Nullable,
    );
    assert_eq!(p.display_type(ft), "((Int) -> Unit)?");
}

#[test]
fn intersection_nullable() {
    let db = new_db();
    let p = printer(db.db());
    let a = int_ty(db.db());
    let b = Type::new_primitive(db.db(), PrimitiveType::Boolean);
    let it = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([a, b])),
        Nullability::Nullable,
    );
    assert_eq!(p.display_type(it), "(Int & Boolean)?");
}

#[test]
fn java_primitives_all() {
    let db = new_db();
    let p = printer(db.db()).with_kotlin_style(false);
    let cases = [
        (PrimitiveType::Boolean, "boolean"),
        (PrimitiveType::Byte, "byte"),
        (PrimitiveType::Short, "short"),
        (PrimitiveType::Int, "int"),
        (PrimitiveType::Long, "long"),
        (PrimitiveType::Float, "float"),
        (PrimitiveType::Double, "double"),
        (PrimitiveType::Char, "char"),
    ];
    for (prim, expected) in cases {
        let ty = Type::new_primitive(db.db(), prim);
        assert_eq!(p.display_type(ty), expected, "Java display for {expected}");
    }
}

fn class_id<'db>(db: &'db dyn Db, package: &str, path: &[&str]) -> TypeId<'db> {
    TypeId::new(db, DeclOrigin::Error, FqName::from_segments(package, path))
}

fn applied<'db>(db: &'db dyn Db, base: TypeId<'db>, args: Vec<TypeArg<'db>>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: args.into(),
            outer: None,
        },
        Nullability::NotNull,
    )
}

#[test]
fn defaults_follow_spec() {
    let db = new_db();
    let p = TypePrinter::new(db.db());
    assert_eq!(p.max_depth, 3);
    assert!(p.use_kotlin_style);
    assert!(p.use_short_names);
}

#[test]
fn default_depth_truncates_past_three_levels() {
    let db = new_db();
    let p = printer(db.db());
    let mut ty = int_ty(db.db());
    for _ in 0..4 {
        ty = Type::new(db.db(), TypeKind::Array(ty), Nullability::NotNull);
    }
    assert_eq!(p.display_type(ty), "Array<Array<Array<...>>>");
}

#[test]
fn flexible_truncates_at_max_depth() {
    let db = new_db();
    let int = int_ty(db.db());
    let flex = Type::new(
        db.db(),
        TypeKind::Flexible {
            lower: int,
            upper: int,
        },
        Nullability::Unknown,
    );
    let arr = Type::new(db.db(), TypeKind::Array(flex), Nullability::NotNull);
    // The flexible type sits at depth 1; its `lower` would be depth 2.
    let p = printer(db.db()).with_max_depth(2);
    assert_eq!(p.display_type(arr), "Array<...!>");
    let p = printer(db.db()).with_max_depth(3);
    assert_eq!(p.display_type(arr), "Array<Int!>");
}

#[test]
fn qualified_names_top_level_and_nested() {
    let db = new_db();
    let list = class_id(db.db(), "app", &["Box"]);
    let item = class_id(db.db(), "app.model", &["Outer", "Item"]);
    let item_ty = applied(db.db(), item, vec![]);
    let ty = applied(db.db(), list, vec![TypeArg::Invariant(item_ty)]);
    let short = printer(db.db());
    assert_eq!(short.display_type(ty), "Box<Item>");
    let qualified = printer(db.db()).with_short_names(false);
    assert_eq!(qualified.display_type(ty), "app.Box<app.model.Outer.Item>");
    assert_eq!(qualified.display_type(item_ty), "app.model.Outer.Item");
    let root = class_id(db.db(), "", &["Top"]);
    assert_eq!(
        qualified.display_type(applied(db.db(), root, vec![])),
        "Top"
    );
}

#[test]
fn alias_displays_name_not_expansion() {
    let db = new_db();
    let alias_id = class_id(db.db(), "app", &["Names"]);
    let string = applied(db.db(), class_id(db.db(), "kotlin", &["String"]), vec![]);
    let list = applied(
        db.db(),
        class_id(db.db(), "kotlin.collections", &["List"]),
        vec![TypeArg::Invariant(string)],
    );
    let alias = Type::new(
        db.db(),
        TypeKind::Alias {
            alias_id,
            expansion: list,
        },
        Nullability::NotNull,
    );
    let p = printer(db.db());
    assert_eq!(p.display_type(alias), "Names");
    assert_eq!(
        printer(db.db()).with_short_names(false).display_type(alias),
        "app.Names"
    );
    let parts = p.display_parts(alias);
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].names, Some(alias_id));
}

#[test]
fn kotlin_file_spells_jvm_mapped_types_in_kotlin() {
    let db = new_db();
    let string = class_id(db.db(), "java.lang", &["String"]);
    let list = class_id(db.db(), "java.util", &["List"]);
    let ty = applied(
        db.db(),
        list,
        vec![TypeArg::Invariant(applied(db.db(), string, vec![]))],
    );
    assert_eq!(printer(db.db()).display_type(ty), "List<String>");
    assert_eq!(
        printer(db.db()).with_short_names(false).display_type(ty),
        "kotlin.collections.List<kotlin.String>"
    );
    let parts = printer(db.db()).display_parts(ty);
    assert_eq!(parts[0].names, Some(list));
}

#[test]
fn java_file_spells_kotlin_mapped_types_in_java() {
    let db = new_db();
    let string = class_id(db.db(), "kotlin", &["String"]);
    let list = class_id(db.db(), "kotlin.collections", &["List"]);
    let ty = applied(
        db.db(),
        list,
        vec![TypeArg::Invariant(applied(db.db(), string, vec![]))],
    );
    let p = printer(db.db()).with_kotlin_style(false);
    assert_eq!(p.display_type(ty), "List<String>");
    let q = p.with_short_names(false);
    assert_eq!(q.display_type(ty), "java.util.List<java.lang.String>");
    let parts = q.display_parts(ty);
    assert_eq!(parts[0].names, Some(list));
}

#[test]
fn unmapped_class_is_spelled_alike_in_both_styles() {
    let db = new_db();
    let ty = applied(db.db(), class_id(db.db(), "app", &["Helper"]), vec![]);
    assert_eq!(printer(db.db()).display_type(ty), "Helper");
    let java = printer(db.db())
        .with_kotlin_style(false)
        .with_short_names(false);
    assert_eq!(java.display_type(ty), "app.Helper");
}

#[test]
fn nested_mapped_class_is_spelled_in_both_languages() {
    let db = new_db();
    let jvm = applied(
        db.db(),
        class_id(db.db(), "java.util", &["Map", "Entry"]),
        vec![],
    );
    let kotlin = applied(
        db.db(),
        class_id(db.db(), "kotlin.collections", &["Map", "Entry"]),
        vec![],
    );
    let qualified = printer(db.db()).with_short_names(false);
    assert_eq!(qualified.display_type(jvm), "kotlin.collections.Map.Entry");
    assert_eq!(printer(db.db()).display_type(jvm), "Entry");
    let java = qualified.with_kotlin_style(false);
    assert_eq!(java.display_type(kotlin), "java.util.Map.Entry");
}

#[test]
fn f_bounded_capture_decodes_self_placeholder() {
    let db = new_db();
    let enum_id = class_id(db.db(), "java.lang", &["Enum"]);
    let self_ph = Type::capture_self_placeholder(db.db(), enum_id, 0);
    let enum_of_self = applied(db.db(), enum_id, vec![TypeArg::Invariant(self_ph)]);
    let cap = Type::new(
        db.db(),
        TypeKind::Captured {
            owner: enum_id,
            index: 0,
            upper: enum_of_self,
            lower: None,
            site: CaptureSite::Expression(0),
        },
        Nullability::Unknown,
    );
    let p = printer(db.db()).with_kotlin_style(false);
    assert_eq!(
        p.display_type(cap),
        "capture#1 of ? extends Enum<capture#1>"
    );
}

#[test]
fn mutually_recursive_captures_decode_enclosing_placeholders() {
    let db = new_db();
    let pair_id = class_id(db.db(), "app", &["Pair"]);
    let foo_id = class_id(db.db(), "app", &["Foo"]);
    let bar_id = class_id(db.db(), "app", &["Bar"]);
    let ph_a = Type::capture_self_placeholder(db.db(), pair_id, 0);
    let cap_b = Type::new(
        db.db(),
        TypeKind::Captured {
            owner: pair_id,
            index: 1,
            upper: applied(db.db(), bar_id, vec![TypeArg::Invariant(ph_a)]),
            lower: None,
            site: CaptureSite::Expression(0),
        },
        Nullability::Unknown,
    );
    let cap_a = Type::new(
        db.db(),
        TypeKind::Captured {
            owner: pair_id,
            index: 0,
            upper: applied(db.db(), foo_id, vec![TypeArg::Invariant(cap_b)]),
            lower: None,
            site: CaptureSite::Expression(0),
        },
        Nullability::Unknown,
    );
    let p = printer(db.db()).with_kotlin_style(false).with_max_depth(6);
    assert_eq!(
        p.display_type(cap_a),
        "capture#1 of ? extends Foo<capture#2 of ? extends Bar<capture#1>>"
    );
}

#[test]
fn orphan_capture_self_placeholder_does_not_leak_internal_index() {
    let db = new_db();
    let enum_id = class_id(db.db(), "java.lang", &["Enum"]);
    let self_ph = Type::capture_self_placeholder(db.db(), enum_id, 0);
    let p = printer(db.db()).with_kotlin_style(false);
    // DeclOrigin::Error has no declared parameter names, so it falls back to
    // the decoded index `T0`, never `T32768`.
    assert_eq!(p.display_type(self_ph), "T0");
}

#[test]
fn distinct_captures_get_distinct_numbers_in_one_rendering() {
    let db = new_db();
    let list_id = class_id(db.db(), "java.util", &["List"]);
    let object_ty = applied(db.db(), class_id(db.db(), "java.lang", &["Object"]), vec![]);
    let cap1 = Type::new(
        db.db(),
        TypeKind::Captured {
            owner: list_id,
            index: 0,
            upper: object_ty,
            lower: None,
            site: CaptureSite::Receiver,
        },
        Nullability::Unknown,
    );
    let cap2 = Type::new(
        db.db(),
        TypeKind::Captured {
            owner: list_id,
            index: 0,
            upper: object_ty,
            lower: None,
            site: CaptureSite::Argument(0),
        },
        Nullability::Unknown,
    );
    let list1 = applied(db.db(), list_id, vec![TypeArg::Invariant(cap1)]);
    let list2 = applied(db.db(), list_id, vec![TypeArg::Invariant(cap2)]);
    let p = printer(db.db()).with_kotlin_style(false);
    assert_eq!(p.display_type(list1), "List<capture#1 of ?>");
    assert_eq!(p.display_type(list2), "List<capture#2 of ?>");
    // Printing the first capture again keeps its assigned number.
    assert_eq!(p.display_type(cap1), "capture#1 of ?");
}

#[test]
fn mutually_bounded_pass1_and_final_captures_share_one_number() {
    let db = new_db();
    let owner = class_id(db.db(), "app", &["R"]);
    let comparable = class_id(db.db(), "java.lang", &["Comparable"]);
    let site = CaptureSite::Expression(0);

    // Pass 1 captures: each upper bound holds the sibling's self-placeholder.
    let ph_a = Type::capture_self_placeholder(db.db(), owner, 0);
    let ph_b = Type::capture_self_placeholder(db.db(), owner, 1);
    let cap_a_pass1 = Type::new(
        db.db(),
        TypeKind::Captured {
            owner,
            index: 0,
            upper: applied(db.db(), comparable, vec![TypeArg::Invariant(ph_b)]),
            lower: None,
            site,
        },
        Nullability::Unknown,
    );
    let cap_b_pass1 = Type::new(
        db.db(),
        TypeKind::Captured {
            owner,
            index: 1,
            upper: applied(db.db(), comparable, vec![TypeArg::Invariant(ph_a)]),
            lower: None,
            site,
        },
        Nullability::Unknown,
    );

    // Pass 2 finalized captures: each upper bound substitutes the sibling's
    // pass-1 capture, giving two distinct interned `Type` values per capture
    // that share `(owner, index, site)`.
    let cap_a_final = Type::new(
        db.db(),
        TypeKind::Captured {
            owner,
            index: 0,
            upper: applied(db.db(), comparable, vec![TypeArg::Invariant(cap_b_pass1)]),
            lower: None,
            site,
        },
        Nullability::Unknown,
    );
    let cap_b_final = Type::new(
        db.db(),
        TypeKind::Captured {
            owner,
            index: 1,
            upper: applied(db.db(), comparable, vec![TypeArg::Invariant(cap_a_pass1)]),
            lower: None,
            site,
        },
        Nullability::Unknown,
    );

    let p = printer(db.db()).with_kotlin_style(false);
    assert_eq!(
        p.display_type(cap_a_final),
        "capture#1 of ? extends Comparable<capture#2 of ? extends ...>"
    );
    assert_eq!(
        p.display_type(cap_b_final),
        "capture#2 of ? extends Comparable<capture#1 of ? extends ...>"
    );

    // With higher depth, a re-entered pass-1 form inside its own finalized
    // capture resolves to `capture#1` instead of minting a new number.
    let deep = printer(db.db()).with_kotlin_style(false).with_max_depth(6);
    assert_eq!(
        deep.display_type(cap_a_final),
        "capture#1 of ? extends Comparable<capture#2 of ? extends Comparable<capture#1>>"
    );
    assert_eq!(
        deep.display_type(cap_b_final),
        "capture#2 of ? extends Comparable<capture#1 of ? extends Comparable<capture#2>>"
    );
}
