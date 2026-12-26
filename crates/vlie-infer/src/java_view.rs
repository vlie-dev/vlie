// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A Kotlin source declaration's type as Java reads it (SPC-0500, REQ-9914).
//!
//! javac compiles Java against the class files kotlinc emits, so a Java
//! expression typed by a Kotlin source member gets the JVM type kotlinc
//! writes there: `Int` is `int`, `Int?` and a type argument `Int` are
//! `Integer`, and `kotlin.collections.List` is `java.util.List`.

use vlie_salsa::{Db, TypeId};
use vlie_types::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

/// Where a type sits, which decides whether a Kotlin primitive is a JVM
/// primitive or its wrapper.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Position {
    /// A member's own type, which a non-null primitive keeps unboxed.
    Top,
    /// A type argument, an array element or a function type's part, which
    /// the JVM holds only as a reference.
    Reference,
}

/// `ty`, the type of a Kotlin source declaration, as Java reads it.
pub(crate) fn kotlin_type_for_java<'db>(db: &'db dyn Db, ty: Type<'db>) -> Type<'db> {
    convert(db, ty, Position::Top)
}

fn convert<'db>(db: &'db dyn Db, ty: Type<'db>, position: Position) -> Type<'db> {
    convert_node(db, ty, position, &|part, position| {
        convert(db, part, position)
    })
}

/// The outermost type of `ty`, a type argument or array element when
/// `reference` is set, as Java reads it. Its parts stay as they are, for a
/// caller that walks them under its own depth bound.
pub(crate) fn kotlin_node_for_java<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
    reference: bool,
) -> Type<'db> {
    let position = if reference {
        Position::Reference
    } else {
        Position::Top
    };
    convert_node(db, ty, position, &|part, _| part)
}

/// [`convert`] of the outermost type, with `part` reading each type inside.
fn convert_node<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
    position: Position,
    part: &dyn Fn(Type<'db>, Position) -> Type<'db>,
) -> Type<'db> {
    let nullability = ty.nullability(db);
    match ty.kind(db) {
        TypeKind::Applied { base, args, outer } => {
            let name = dotted(db, *base);
            if name == "kotlin.Unit"
                && position == Position::Top
                && nullability == Nullability::NotNull
            {
                return Type::new_unit(db);
            }
            if let Some(primitive) = kotlin_primitive(&name) {
                return if position == Position::Top && nullability != Nullability::Nullable {
                    Type::new_primitive(db, primitive)
                } else {
                    named(
                        db,
                        "java.lang",
                        primitive_wrapper(primitive),
                        Vec::new(),
                        nullability,
                    )
                    .unwrap_or(ty)
                };
            }
            // `IntArray` and its siblings are the JVM's primitive arrays.
            if let Some(element) = kotlin_primitive_array(&name) {
                let element = Type::new_primitive(db, element);
                return Type::new(db, TypeKind::Array(element), nullability);
            }
            if name == "kotlin.Nothing" {
                return named(db, "java.lang", "Void", Vec::new(), nullability).unwrap_or(ty);
            }
            if name == "kotlin.Array"
                && let [TypeArg::Invariant(element) | TypeArg::Covariant(element)] = &args[..]
            {
                let element = part(*element, Position::Reference);
                return Type::new(db, TypeKind::Array(element), nullability);
            }
            let args: Box<[TypeArg<'db>]> = args.iter().map(|arg| argument(arg, part)).collect();
            let outer = outer.map(|o| part(o, Position::Reference));
            let mapped = vlie_def::jvm_mapped_name(&name, vlie_salsa::TargetPlatform::Jvm);
            let base = if mapped == name {
                *base
            } else {
                jvm_class(db, mapped).unwrap_or(*base)
            };
            Type::new(db, TypeKind::Applied { base, args, outer }, nullability)
        }
        TypeKind::Primitive(primitive) if position == Position::Reference => named(
            db,
            "java.lang",
            primitive_wrapper(*primitive),
            Vec::new(),
            nullability,
        )
        .unwrap_or(ty),
        // A primitive array is Java's own type, which keeps its element.
        TypeKind::Array(element) if matches!(element.kind(db), TypeKind::Primitive(_)) => ty,
        TypeKind::Array(element) => {
            let element = part(*element, Position::Reference);
            Type::new(db, TypeKind::Array(element), nullability)
        }
        // `Nothing` and `Nothing?` are both `Void`, as kotlinc writes them.
        TypeKind::Never => named(db, "java.lang", "Void", Vec::new(), nullability).unwrap_or(ty),
        TypeKind::Unit if position == Position::Reference => {
            named(db, "kotlin", "Unit", Vec::new(), Nullability::NotNull).unwrap_or(ty)
        }
        TypeKind::Alias { expansion, .. } => part(*expansion, position),
        TypeKind::Function {
            receiver,
            params,
            ret,
            ..
        } => {
            let parts: Vec<TypeArg<'db>> = receiver
                .iter()
                .chain(params.iter())
                .chain(std::iter::once(ret))
                .map(|each| TypeArg::Invariant(part(*each, Position::Reference)))
                .collect();
            let class = format!("Function{}", parts.len() - 1);
            named(db, "kotlin.jvm.functions", &class, parts, nullability).unwrap_or(ty)
        }
        _ => ty,
    }
}

fn argument<'db>(
    arg: &TypeArg<'db>,
    part: &dyn Fn(Type<'db>, Position) -> Type<'db>,
) -> TypeArg<'db> {
    let part = |t: &Type<'db>| part(*t, Position::Reference);
    match arg {
        TypeArg::Invariant(t) => TypeArg::Invariant(part(t)),
        TypeArg::Covariant(t) => TypeArg::Covariant(part(t)),
        TypeArg::Contravariant(t) => TypeArg::Contravariant(part(t)),
        TypeArg::Star => TypeArg::Star,
    }
}

/// The class `package.name` applied to `args`, or `None` when the
/// classpath doesn't have it.
fn named<'db>(
    db: &'db dyn Db,
    package: &str,
    name: &str,
    args: Vec<TypeArg<'db>>,
    nullability: Nullability,
) -> Option<Type<'db>> {
    let base = vlie_def::resolve_type_id(db, package, name)?;
    Some(Type::new(
        db,
        TypeKind::Applied {
            base,
            args: args.into(),
            outer: None,
        },
        nullability,
    ))
}

/// The JVM class a mapped name names; `java.util.Map.Entry` is nested in
/// `java.util.Map`.
fn jvm_class<'db>(db: &'db dyn Db, mapped: &str) -> Option<TypeId<'db>> {
    if let Some(entry) = mapped.strip_suffix(".Entry") {
        let (package, outer) = entry.rsplit_once('.')?;
        let map = vlie_def::resolve_type_id(db, package, outer)?;
        return vlie_def::declared_nested_type_id(db, map, "Entry");
    }
    let (package, name) = mapped.rsplit_once('.')?;
    vlie_def::resolve_type_id(db, package, name)
}

fn dotted(db: &dyn Db, tid: TypeId<'_>) -> String {
    let fqn = tid.fqn(db);
    let class = fqn.class_path.join(".");
    if fqn.package.is_empty() {
        class
    } else {
        format!("{}.{class}", fqn.package)
    }
}

fn kotlin_primitive(name: &str) -> Option<PrimitiveType> {
    Some(match name {
        "kotlin.Boolean" => PrimitiveType::Boolean,
        "kotlin.Byte" => PrimitiveType::Byte,
        "kotlin.Short" => PrimitiveType::Short,
        "kotlin.Int" => PrimitiveType::Int,
        "kotlin.Long" => PrimitiveType::Long,
        "kotlin.Float" => PrimitiveType::Float,
        "kotlin.Double" => PrimitiveType::Double,
        "kotlin.Char" => PrimitiveType::Char,
        _ => return None,
    })
}

fn kotlin_primitive_array(name: &str) -> Option<PrimitiveType> {
    let element = name.strip_suffix("Array")?;
    kotlin_primitive(element)
}

fn primitive_wrapper(primitive: PrimitiveType) -> &'static str {
    let boxed = primitive.boxed_class_name();
    boxed.rsplit('.').next().unwrap_or(boxed)
}
