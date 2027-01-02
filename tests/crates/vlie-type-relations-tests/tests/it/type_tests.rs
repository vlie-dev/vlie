// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::{ClassViewKey, declared_nested_type_id_in, workspace_type_index};
use vlie_hir_queries::{
    BindingId, Body, Expr, ExprId, ExprTypeMap, InferenceExtras, InferenceResult, SparseKey as _,
    SparseMap, TypeRefSource, file_functions, function_body,
};
use vlie_salsa::{Db, DeclOrigin, FileId, FqName, SourceFile, TestDb, TypeId};
use vlie_type_model::{
    CaptureSite, InferVarFlavour, InferVarId, Nullability, PrimitiveType, Type, TypeArg, TypeKind,
};
use vlie_type_relations::{
    tests_castable_type, tests_non_reifiable_type, tests_unconditional_pattern,
};

const JDK_STUBS_JAVA_LANG: &str = r#"
package java.lang;
public class Object {}
public abstract class Record {}
public interface Cloneable {}
public interface Comparable<T> {}
public interface CharSequence {}
public interface Iterable<T> {}
public final class String implements java.io.Serializable, Comparable<String>, CharSequence {}
public abstract class Number implements java.io.Serializable {}
public final class Boolean implements java.io.Serializable, Comparable<Boolean> {}
public final class Integer extends Number implements Comparable<Integer> {}
public final class Long extends Number implements Comparable<Long> {}
"#;

const JDK_STUBS_JAVA_IO: &str = r#"
package java.io;
public interface Serializable {}
"#;

const JDK_STUBS_JAVA_UTIL: &str = r#"
package java.util;
public interface Collection<E> extends java.lang.Iterable<E> {}
public interface List<E> extends Collection<E> {}
public interface Map<K, V> {}
public class ArrayList<E> implements List<E>, java.lang.Cloneable, java.io.Serializable {}
"#;

fn java_fixture(user_src: &str) -> (TestDb, SourceFile, FileId) {
    let mut db = TestDb::new();
    db.add_java(JDK_STUBS_JAVA_LANG);
    db.add_java(JDK_STUBS_JAVA_IO);
    db.add_java(JDK_STUBS_JAVA_UTIL);
    let (sf, fid) = db.add_java(user_src);
    db.seal_workspace();
    (db, sf, fid)
}

fn lookup<'db>(db: &'db dyn Db, pkg: &str, name: &str) -> TypeId<'db> {
    workspace_type_index(db)
        .lookup(pkg, name)
        .first()
        .copied()
        .unwrap_or_else(|| panic!("expected declared type {pkg}.{name}"))
}

fn nested<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    parent: TypeId<'db>,
    name: &str,
) -> TypeId<'db> {
    declared_nested_type_id_in(db, view, parent, name)
        .unwrap_or_else(|| panic!("expected nested type {name}"))
}

fn applied<'db>(db: &'db dyn Db, base: TypeId<'db>, args: &[TypeArg<'db>]) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::from(args),
            outer: None,
        },
        Nullability::NotNull,
    )
}

fn applied_outer<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: &[TypeArg<'db>],
    outer: Type<'db>,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::from(args),
            outer: Some(outer),
        },
        Nullability::NotNull,
    )
}

fn array<'db>(db: &'db dyn Db, elem: Type<'db>) -> Type<'db> {
    Type::new(db, TypeKind::Array(elem), Nullability::NotNull)
}

fn tparam<'db>(db: &'db dyn Db, owner: TypeId<'db>, index: u16) -> Type<'db> {
    Type::new(
        db,
        TypeKind::TypeParam { owner, index },
        Nullability::NotNull,
    )
}

fn captured<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    index: u16,
    upper: Type<'db>,
    lower: Option<Type<'db>>,
    site: u32,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Captured {
            owner,
            index,
            upper,
            lower,
            site: CaptureSite::Expression(site),
            siblings: Box::new([]),
        },
        Nullability::NotNull,
    )
}

fn expr_type_map<'db>(entries: &[(ExprId<'db>, Type<'db>)]) -> ExprTypeMap<'db> {
    let max_idx = entries
        .iter()
        .map(|(id, _)| id.key_u32() as usize)
        .max()
        .map_or(0, |m| m + 1);
    let mut slots = vec![None; max_idx];
    for &(id, ty) in entries {
        slots[id.key_u32() as usize] = Some(ty);
    }
    ExprTypeMap::from_slots(slots)
}

fn build_inference<'db>(
    expr_types: &[(ExprId<'db>, Type<'db>)],
    type_refs: &[(TypeRefSource<'db>, Type<'db>)],
    bindings: &[(BindingId<'db>, Type<'db>)],
) -> InferenceResult<'db> {
    let mut refs = type_refs.to_vec();
    refs.sort_by_key(|(src, _)| src.sort_key());
    let extras = InferenceExtras {
        type_ref_resolutions: refs.into_boxed_slice(),
        ..InferenceExtras::default()
    };
    InferenceResult::new(
        expr_type_map(expr_types),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::from_entries(bindings.to_vec()),
        Vec::new(),
        extras,
    )
}

/// Lower the first function body in `sf` that contains at least one `Expr::TypeCheck`.
fn body_with_type_check<'db>(db: &'db dyn Db, sf: SourceFile) -> Body<'db> {
    for func in file_functions(db, sf) {
        let bwsm = function_body(db, func);
        if bwsm
            .body
            .exprs
            .iter()
            .any(|(_, expr)| matches!(expr, Expr::TypeCheck { .. }))
        {
            return bwsm.body.clone();
        }
    }
    panic!("expected a function body containing Expr::TypeCheck");
}

struct TypeCheckInfo<'db> {
    expr_id: ExprId<'db>,
    operand: ExprId<'db>,
    binding: Option<BindingId<'db>>,
    has_pattern: bool,
    negated: bool,
}

fn collect_type_checks<'db>(body: &Body<'db>) -> Vec<TypeCheckInfo<'db>> {
    body.exprs
        .iter()
        .filter_map(|(expr_id, expr)| match expr {
            Expr::TypeCheck {
                expr: operand,
                binding,
                pattern,
                negated,
                ..
            } => Some(TypeCheckInfo {
                expr_id,
                operand: *operand,
                binding: *binding,
                has_pattern: pattern.is_some(),
                negated: *negated,
            }),
            _ => None,
        })
        .collect()
}

mod castable;
mod non_reifiable;
mod unconditional;
