// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java enhanced switch exhaustiveness classification, pattern predicates, and base type lookup.

use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{
    Body, Expr, ExprTypeMap, FunctionLoc, InferenceResult, Literal, LiteralKind, MatchArm, Pat,
    anonymous_class_type_id, function_body, local_class_type_id,
};
use vlie_inference_branch_coverage::flow_match::{
    base_type_id, expected_exhaustive_switches, has_default_pat, has_pattern_or_null_label,
};
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::{CaptureSite, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::support::nominal;

#[test]
fn deep_or_pattern_checks_without_stack_overflow() {
    let mut body = Body::default();
    let mut wild_or = body.pats.alloc(Pat::Wild);
    for _ in 0..20_000 {
        wild_or = body.pats.alloc(Pat::Or(Box::new([wild_or])));
    }
    assert!(has_default_pat(&body, wild_or));
    assert!(!has_pattern_or_null_label(&body, wild_or));

    let mut test_or = body.pats.alloc(Pat::TypeTest {
        type_ref: vlie_item_tree::TypeRef::Error,
        binding: None,
        negated: false,
    });
    for _ in 0..20_000 {
        test_or = body.pats.alloc(Pat::Or(Box::new([test_or])));
    }
    assert!(has_pattern_or_null_label(&body, test_or));
    assert!(!has_default_pat(&body, test_or));
}

#[test]
fn java_null_and_record_patterns_make_a_switch_enhanced() {
    let mut body = Body::default();
    let null = body.exprs.alloc(Expr::Literal(Literal {
        kind: LiteralKind::Null,
    }));
    let integer = body.exprs.alloc(Expr::Literal(Literal {
        kind: LiteralKind::Int(0),
    }));
    let non_literal_expr = body.exprs.alloc(Expr::Missing);
    let null_pat = body.pats.alloc(Pat::Literal(null));
    let int_pat = body.pats.alloc(Pat::Literal(integer));
    let expr_pat = body.pats.alloc(Pat::Literal(non_literal_expr));
    let record_pat = body.pats.alloc(Pat::Destructure {
        type_ref: None,
        fields: Box::new([]),
    });
    let missing = body.pats.alloc(Pat::Missing);
    let wild = body.pats.alloc(Pat::Wild);
    let combined = body.pats.alloc(Pat::Or(Box::new([int_pat, null_pat])));
    let default_combined = body.pats.alloc(Pat::Or(Box::new([record_pat, wild])));
    for (pat, enhanced, default) in [
        (null_pat, true, false),
        (int_pat, false, false),
        (expr_pat, false, false),
        (record_pat, true, false),
        (missing, false, false),
        (wild, false, true),
        (combined, true, false),
        (default_combined, true, true),
    ] {
        assert_eq!(
            has_pattern_or_null_label(&body, pat),
            enhanced,
            "{:?}",
            body.pats[pat]
        );
        assert_eq!(has_default_pat(&body, pat), default, "{:?}", body.pats[pat]);
    }
}

#[test]
fn base_type_id_extracts_nominal_applied_types_only() {
    let (mut fixture, _) = TestDb::single_java("class Sample<T> {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let sample =
        resolve_type_id_in_view(db, ClassViewKey::POOL, "", "Sample").expect("Sample class");
    let applied = nominal(db, sample);
    assert_eq!(base_type_id(db, applied), Some(sample));

    let type_param = Type::new(
        db,
        TypeKind::TypeParam {
            owner: sample,
            index: 0,
        },
        Nullability::NotNull,
    );
    let array = Type::new(db, TypeKind::Array(applied), Nullability::NotNull);
    for non_nominal in [
        Type::new_primitive(db, PrimitiveType::Int),
        Type::new_unit(db),
        Type::new_error(db),
        Type::new_never(db, Nullability::NotNull),
        type_param,
        array,
    ] {
        assert_eq!(
            base_type_id(db, non_nominal),
            None,
            "{:?}",
            non_nominal.kind(db)
        );
    }
}

#[test]
fn java_switch_exhaustiveness_depends_on_expression_labels_and_selector_type() {
    let db = TestDb::default();
    let db = db.db();
    let mut body = Body::default();
    let mut types = Vec::new();
    let mut expected = Vec::new();
    // Non-Match expression in the body arena must never be returned.
    let _standalone = body.exprs.alloc(Expr::Literal(Literal {
        kind: LiteralKind::Int(42),
    }));
    for (selector_type, expression, pattern, exhaustive) in [
        (Some(PrimitiveType::Byte), false, false, false),
        (Some(PrimitiveType::Short), false, false, false),
        (Some(PrimitiveType::Char), false, false, false),
        (Some(PrimitiveType::Int), false, false, false),
        (Some(PrimitiveType::Int), true, false, true),
        (Some(PrimitiveType::Boolean), false, false, true),
        (Some(PrimitiveType::Long), false, false, true),
        (Some(PrimitiveType::Float), false, false, true),
        (Some(PrimitiveType::Double), false, false, true),
        (None, false, false, false),
        (None, true, false, true),
        (None, false, true, true),
    ] {
        let selector = body.exprs.alloc(Expr::Missing);
        types.push((
            selector,
            selector_type.map(|ty| Type::new_primitive(db, ty)),
        ));
        let pattern = if pattern {
            body.pats.alloc(Pat::TypeTest {
                type_ref: vlie_item_tree::TypeRef::Error,
                binding: None,
                negated: false,
            })
        } else {
            let one = body.exprs.alloc(Expr::Literal(Literal {
                kind: LiteralKind::Int(1),
            }));
            body.pats.alloc(Pat::Literal(one))
        };
        let result = body.exprs.alloc(Expr::Missing);
        let switch = body.exprs.alloc(Expr::Match {
            scrutinee: selector,
            arms: Box::new([MatchArm {
                pat: pattern,
                guard: None,
                body: result,
                falls_through: false,
            }]),
            is_expression: expression,
        });
        if exhaustive {
            expected.push(switch);
        }
    }
    let mut slots = vec![None; body.exprs.len()];
    for (selector, ty) in types {
        slots[selector.into_raw().into_u32() as usize] = ty;
    }
    let mut infer = InferenceResult::empty();
    infer.expr_types = ExprTypeMap::from_slots(slots);
    assert_eq!(
        expected_exhaustive_switches(db, ClassViewKey::POOL, &body, &infer),
        expected
    );
}

#[test]
fn java_generic_captured_intersection_and_local_selectors_follow_jls_enhanced_switch_rules() {
    let java_lang = "\
package java.lang;
public class Object {}
public final class String {}
public final class Byte {}
public final class Short {}
public final class Character {}
public final class Integer {}
public final class Long {}
public final class Boolean {}
public interface CharSequence {}
public interface Comparable<T> {}
public interface Runnable {}
public interface Cloneable {}";

    let declarations = "\
enum MyEnum { A, B }
sealed interface Sealed permits Sub {}
final class Sub implements Sealed {}
class Host<
    TUnbounded,
    TSealed extends Sealed,
    TEnum extends MyEnum,
    TString extends String,
    TLong extends Long,
    TBool extends Boolean,
    TInt extends Integer,
    TShort extends Short,
    TByte extends Byte,
    TChar extends Character,
    TChainedInt extends TInt,
    TIntCmp extends Integer & Comparable<Integer>,
    TRunClone extends Runnable & Cloneable,
    TSelfCmp extends Comparable<TSelfCmp>,
    TMissing extends UnknownBound,
    TCyclicA extends TCyclicB,
    TCyclicB extends TCyclicA,
    TTwoClasses extends Object & String
> {
    void body() {
        class LocalClass {}
        enum LocalEnum { X }
        Object anon = new Object() {};
    }
}";

    let (mut fixture, sf) = TestDb::single_java(declarations);
    fixture.add_java(java_lang);
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));

    let ty_in = |pkg: &str, name: &str| {
        nominal(
            db,
            resolve_type_id_in_view(db, view, pkg, name).expect(name),
        )
    };
    let host = resolve_type_id_in_view(db, view, "", "Host").expect("Host");
    let host_param = |index: u16| {
        Type::new(
            db,
            TypeKind::TypeParam { owner: host, index },
            Nullability::NotNull,
        )
    };
    fn captured_of<'db>(
        db: &'db dyn vlie_salsa::Db,
        owner: TypeId<'db>,
        index: u16,
        upper: Type<'db>,
    ) -> Type<'db> {
        Type::new(
            db,
            TypeKind::Captured {
                owner,
                index,
                upper,
                lower: None,
                site: CaptureSite::Expression(0),
                siblings: Box::default(),
            },
            Nullability::NotNull,
        )
    }

    // Extract real `DeclOrigin::Local` (LocalClass, LocalEnum) and `DeclOrigin::Anonymous`
    // TypeIds from `Host.body()` (`Host` is top-level item 3 after MyEnum, Sealed, and Sub).
    let func = FunctionLoc::of_member(db, sf.file_id(db), ItemLoc::top_level(3), 0);
    let lowered = function_body(db, func);
    let local_class_id = local_class_type_id(db, &lowered.body, func, 0).expect("LocalClass");
    let local_enum_id = local_class_type_id(db, &lowered.body, func, 1).expect("LocalEnum");
    let anon_class_id = anonymous_class_type_id(db, func, 0);

    let object_ty = ty_in("java.lang", "Object");
    let string_ty = ty_in("java.lang", "String");
    let byte_box = ty_in("java.lang", "Byte");
    let short_box = ty_in("java.lang", "Short");
    let char_box = ty_in("java.lang", "Character");
    let int_box = ty_in("java.lang", "Integer");
    let long_box = ty_in("java.lang", "Long");
    let bool_box = ty_in("java.lang", "Boolean");
    let char_seq = ty_in("java.lang", "CharSequence");
    let comparable = ty_in("java.lang", "Comparable");
    let runnable = ty_in("java.lang", "Runnable");
    let cloneable = ty_in("java.lang", "Cloneable");
    let my_enum = ty_in("", "MyEnum");
    let sealed_ty = ty_in("", "Sealed");
    let unloadable_bytecode = nominal(
        db,
        TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::from_segments("pkg", &["MissingBytecode"]),
        ),
    );
    let out_of_range_param = host_param(99);

    let cases: Vec<(&str, Type<'_>, bool)> = vec![
        // Direct reference types and arrays (JLS 14.11.2)
        ("String", string_ty, false),
        ("Byte box", byte_box, false),
        ("Short box", short_box, false),
        ("Character box", char_box, false),
        ("Integer box", int_box, false),
        ("MyEnum", my_enum, false),
        ("Long box", long_box, true),
        ("Boolean box", bool_box, true),
        ("Object", object_ty, true),
        ("Sealed", sealed_ty, true),
        (
            "int[]",
            Type::new(
                db,
                TypeKind::Array(Type::new_primitive(db, PrimitiveType::Int)),
                Nullability::NotNull,
            ),
            true,
        ),
        // Local & anonymous classes (Bug 4)
        ("LocalClass", nominal(db, local_class_id), true),
        ("LocalEnum", nominal(db, local_enum_id), false),
        ("AnonymousClass", nominal(db, anon_class_id), true),
        // Type parameters (Bug 4: JLS 14.11.2 + JLS 5.1.8 unboxing)
        ("TUnbounded", host_param(0), true),
        ("TSealed", host_param(1), true),
        ("TEnum", host_param(2), true),
        ("TString", host_param(3), true),
        ("TLong", host_param(4), true),
        ("TBool", host_param(5), true),
        ("TInt (unboxes to int)", host_param(6), false),
        ("TShort (unboxes to short)", host_param(7), false),
        ("TByte (unboxes to byte)", host_param(8), false),
        ("TChar (unboxes to char)", host_param(9), false),
        ("TChainedInt (U -> Integer)", host_param(10), false),
        ("TIntCmp (Integer & Comparable)", host_param(11), false),
        ("TRunClone (Runnable & Cloneable)", host_param(12), true),
        ("TSelfCmp (Comparable<T>)", host_param(13), true),
        // Captured wildcards (Bug 4: `? extends String` & `? extends MyEnum` are enhanced!)
        (
            "? extends Object",
            captured_of(db, host, 0, object_ty),
            true,
        ),
        (
            "? extends String",
            captured_of(db, host, 3, string_ty),
            true,
        ),
        ("? extends MyEnum", captured_of(db, host, 2, my_enum), true),
        (
            "? extends Integer",
            captured_of(db, host, 6, int_box),
            false,
        ),
        // Direct intersections (Bug 4)
        (
            "(Runnable & Cloneable)",
            Type::new(
                db,
                TypeKind::Intersection(Box::new([runnable, cloneable])),
                Nullability::NotNull,
            ),
            true,
        ),
        (
            "(String & CharSequence)",
            Type::new(
                db,
                TypeKind::Intersection(Box::new([string_ty, char_seq])),
                Nullability::NotNull,
            ),
            true,
        ),
        (
            "(Integer & Comparable)",
            Type::new(
                db,
                TypeKind::Intersection(Box::new([int_box, comparable])),
                Nullability::NotNull,
            ),
            false,
        ),
        // Erroneous / unresolved / cyclic / poison selectors must stay false
        ("TMissing (unresolved bound)", host_param(14), false),
        ("TCyclicA (cyclic bound)", host_param(15), false),
        ("TTwoClasses (two class bounds)", host_param(17), false),
        ("out-of-range TypeParam", out_of_range_param, false),
        ("unloadable bytecode class", unloadable_bytecode, false),
        ("TypeKind::Error", Type::new_error(db), false),
        (
            "Error[]",
            Type::new(
                db,
                TypeKind::Array(Type::new_error(db)),
                Nullability::NotNull,
            ),
            false,
        ),
        (
            "Comparable<Error>",
            Type::new(
                db,
                TypeKind::Applied {
                    base: resolve_type_id_in_view(db, view, "java.lang", "Comparable")
                        .expect("Comparable"),
                    args: Box::new([TypeArg::Invariant(Type::new_error(db))]),
                    outer: None,
                },
                Nullability::NotNull,
            ),
            false,
        ),
        ("TypeKind::Unit", Type::new_unit(db), false),
    ];

    let mut body = Body::default();
    let one = body.exprs.alloc(Expr::Literal(Literal {
        kind: LiteralKind::Int(1),
    }));
    let const_pat = body.pats.alloc(Pat::Literal(one));
    let arm_body = body.exprs.alloc(Expr::Missing);

    let mut selector_slots = Vec::new();
    let mut switches = Vec::new();
    for (label, ty, should_be_exhaustive) in cases {
        let selector = body.exprs.alloc(Expr::Missing);
        let switch = body.exprs.alloc(Expr::Match {
            scrutinee: selector,
            arms: Box::new([MatchArm {
                pat: const_pat,
                guard: None,
                body: arm_body,
                falls_through: false,
            }]),
            is_expression: false,
        });
        selector_slots.push((selector, ty));
        switches.push((label, switch, should_be_exhaustive));
    }

    let mut slots = vec![None; body.exprs.len()];
    for (selector, ty) in selector_slots {
        slots[selector.into_raw().into_u32() as usize] = Some(ty);
    }
    let mut infer = InferenceResult::empty();
    infer.expr_types = ExprTypeMap::from_slots(slots);
    let actual = expected_exhaustive_switches(db, view, &body, &infer);
    for (label, switch, should_be_exhaustive) in switches {
        assert_eq!(
            actual.contains(&switch),
            should_be_exhaustive,
            "selector case `{label}`"
        );
    }
}
