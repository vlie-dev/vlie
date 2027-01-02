// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Types both languages know by name, and what a type is or unboxes to.

use vlie_declaration_index::ClassViewKey;
use vlie_salsa::{Db, DeclOrigin, FqName, TypeId, WellKnownType};
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeArg, TypeKind};
use vlie_type_views::kotlin_view;

use crate::context::InferenceContext;

/// The `TypeId` for a well-known `java.lang` type.
pub fn well_known_type_id<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    name: &str,
) -> TypeId<'db> {
    vlie_declaration_index::resolve_type_id_in_view(db, view, "java.lang", name).unwrap_or_else(
        || {
            TypeId::new(
                db,
                DeclOrigin::Error,
                FqName::from_segments("java.lang", &[name]),
            )
        },
    )
}

/// The non-null, non-generic class `java.lang.<name>`.
pub fn java_lang_type<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, name: &str) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base: well_known_type_id(db, view, name),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// The non-null class of a string in `view`'s language, `java.lang.String`
/// or `kotlin.String`.
pub fn string_type<'db>(db: &'db dyn Db, view: ClassViewKey<'db>) -> Type<'db> {
    if kotlin_view::is_kotlin(view) {
        return kotlin_view::builtin(db, view, "String");
    }
    java_lang_type(db, view, "String")
}

/// The non-null top class of `view`'s language, `java.lang.Object` or
/// `kotlin.Any`.
pub fn object_type<'db>(db: &'db dyn Db, view: ClassViewKey<'db>) -> Type<'db> {
    kotlin_view::top_class(db, view)
}

/// Build `java.lang.Class<T>` for a Java `.class` literal.
pub fn java_class_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    inner: Type<'db>,
) -> Type<'db> {
    class_of(db, view, TypeArg::Invariant(inner))
}

/// Build `java.lang.Class<? extends T>`, the type of a `getClass()` call on
/// an expression whose erased type is `erased` (JLS 4.3.2).
pub fn java_get_class_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    erased: Type<'db>,
) -> Type<'db> {
    class_of(db, view, TypeArg::Covariant(erased))
}

/// The non-null `java.lang.Class<arg>`.
fn class_of<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, arg: TypeArg<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base: well_known_type_id(db, view, "Class"),
            args: Box::new([arg]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// Whether `ty` is `kotlin.String` or `java.lang.String`.
pub fn is_string<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    let TypeKind::Applied { base, .. } = ty.kind(db) else {
        return false;
    };
    base.is(db, WellKnownType::JavaLangString)
        || vlie_declaration_index::kotlin_builtin_type_id(db, "String") == Some(*base)
}

/// Extract the primitive type if `ty` is `TypeKind::Primitive`.
fn as_primitive<'db>(ty: Type<'db>, db: &'db dyn Db) -> Option<PrimitiveType> {
    match ty.kind(db) {
        TypeKind::Primitive(p) => Some(*p),
        _ => None,
    }
}

/// The primitive `ty` denotes directly, or unboxes to — `int` for both `int`
/// and `java.lang.Integer` (JLS §5.1.8). `None` for anything else, including a
/// non-wrapper reference type and `Error`.
pub fn unboxed_primitive<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<PrimitiveType> {
    if let Some(p) = as_primitive(ty, db) {
        return Some(p);
    }
    // A capture unboxes as its upper bound does (javac's `Types.unboxedType`).
    let TypeKind::Applied { base, .. } = ty.capture_upper_bound(db).kind(db) else {
        return None;
    };
    vlie_type_relations::castability::boxed_primitive_of(db, *base)
}

/// Primitive type denoted by `ty`, including numeric literals and Java boxed
/// wrappers (`java.lang.Integer` -> `Int`, `InferTy::IntLiteral` -> `Int`).
pub fn unboxed_primitive_infer<'db>(db: &'db dyn Db, ty: &InferTy<'db>) -> Option<PrimitiveType> {
    match ty {
        InferTy::IntLiteral => Some(PrimitiveType::Int),
        InferTy::LongLiteral => Some(PrimitiveType::Long),
        InferTy::FloatLiteral => Some(PrimitiveType::Float),
        InferTy::DoubleLiteral => Some(PrimitiveType::Double),
        InferTy::Resolved(t) => unboxed_primitive(db, *t),
        InferTy::Var(_) => None,
    }
}

/// The primitive that the number, `Char` or `Boolean` type `ty` stands for,
/// as a Kotlin class, a Java type or a literal.
pub fn number<'db>(db: &'db dyn Db, ty: &InferTy<'db>) -> Option<PrimitiveType> {
    unboxed_primitive_infer(db, ty).or_else(|| match ty {
        InferTy::Resolved(ty) => kotlin_view::primitive_of_kotlin_class(db, *ty),
        _ => None,
    })
}

/// Only non-null `Nothing` diverges: `Never`, or the class `kotlin.Nothing`
/// returned by a diverging Kotlin call. Kotlin and Java null literals also use
/// Never.
pub fn is_never<'db>(ctx: &InferenceContext<'db>, ty: &InferTy<'db>) -> bool {
    matches!(ty, InferTy::Resolved(t) if t.is_nothing(ctx.db))
}

/// Whether `ty` contains `TypeKind::Error` or `TypeKind::InferVar`, which
/// [`vlie_type_display::TypePrinter`] would render as `<error>` or `<postponed>`.
///
/// Unlike [`Type::has_error`], this does not treat stdlib-less modeled Kotlin
/// builtins (`DeclOrigin::Error`) as unprintable.
pub fn has_unprintable_type<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    ty.has_infer_var(db)
        || (ty.has_error(db)
            && !kotlin_view::type_graph_all(db, ty, |part, _| {
                !matches!(part.kind(db), TypeKind::Error)
            }))
}
