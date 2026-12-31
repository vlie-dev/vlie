// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A Kotlin source declaration's type as Java reads it (SPC-0500, REQ-9914).
//!
//! javac compiles Java against the class files kotlinc emits, so a Java
//! expression typed by a Kotlin source member gets the JVM type kotlinc
//! writes there: `Int` is `int`, `Int?` and a type argument `Int` are
//! `Integer`, and `kotlin.collections.List` is `java.util.List`.

use rustc_hash::FxHashMap;
use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};
use vlie_types::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

/// Where a type sits, which decides whether a Kotlin primitive is a JVM
/// primitive or its wrapper.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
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
    let mut memo: FxHashMap<(Type<'db>, Position), Type<'db>> = FxHashMap::default();
    let mut stack: Vec<(Type<'db>, Position, bool)> = vec![(ty, position, false)];
    while let Some((current, pos, ready)) = stack.pop() {
        if memo.contains_key(&(current, pos)) {
            continue;
        }
        if !ready {
            stack.push((current, pos, true));
            let mut push = |child: Type<'db>, child_pos: Position| {
                if !memo.contains_key(&(child, child_pos)) {
                    stack.push((child, child_pos, false));
                }
            };
            push_children(db, current, pos, &mut push);
            continue;
        }
        let converted = convert_node(db, current, pos, &|child, child_pos| {
            memo.get(&(child, child_pos)).copied().unwrap_or(child)
        });
        memo.insert((current, pos), converted);
    }
    memo.get(&(ty, position)).copied().unwrap_or(ty)
}

fn push_children<'db>(
    db: &'db dyn Db,
    mut ty: Type<'db>,
    pos: Position,
    push: &mut impl FnMut(Type<'db>, Position),
) {
    while let TypeKind::Flexible { lower, .. } = ty.kind(db) {
        ty = *lower;
    }
    match ty.kind(db) {
        TypeKind::Applied { args, outer, .. } => {
            if let Some(o) = outer {
                push(*o, Position::Reference);
            }
            for arg in args.iter() {
                if let Some(inner) = arg.inner() {
                    push(inner, Position::Reference);
                }
            }
        }
        TypeKind::Array(element) if !matches!(element.kind(db), TypeKind::Primitive(_)) => {
            push(*element, Position::Reference);
        }
        TypeKind::Alias { expansion, .. } => {
            push(*expansion, pos);
        }
        TypeKind::Function {
            receiver,
            params,
            ret,
            ..
        } => {
            if let Some(r) = receiver {
                push(*r, Position::Reference);
            }
            for &p in params.iter() {
                push(p, Position::Reference);
            }
            push(*ret, Position::Reference);
        }
        TypeKind::Intersection(parts) => {
            for &p in parts.iter() {
                push(p, Position::Reference);
            }
        }
        _ => {}
    }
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
            let kotlin_name = base
                .fqn_ref(db)
                .package
                .starts_with("kotlin")
                .then(|| dotted(db, *base));
            if let Some(name) = kotlin_name.as_deref() {
                if name == "kotlin.Unit"
                    && position == Position::Top
                    && nullability == Nullability::NotNull
                {
                    return Type::new_unit(db);
                }
                if let Some(primitive) = kotlin_primitive(name) {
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
                if let Some(element) = kotlin_primitive_array(name) {
                    let element = Type::new_primitive(db, element);
                    return Type::new(db, TypeKind::Array(element), nullability);
                }
                if name == "kotlin.Nothing" {
                    return named(db, "java.lang", "Void", Vec::new(), nullability).unwrap_or(ty);
                }
                if name == "kotlin.Array" {
                    match &args[..] {
                        [TypeArg::Invariant(element) | TypeArg::Covariant(element)] => {
                            let element = part(*element, Position::Reference);
                            return Type::new(db, TypeKind::Array(element), nullability);
                        }
                        [TypeArg::Star | TypeArg::Contravariant(_)] => {
                            let object = java_object(db, Nullability::Nullable);
                            return Type::new(db, TypeKind::Array(object), nullability);
                        }
                        _ => {}
                    }
                }
            }
            let mapped_base = if let Some(name) = kotlin_name.as_deref() {
                let mapped = vlie_def::jvm_mapped_name(name, vlie_salsa::TargetPlatform::Jvm);
                if mapped == name {
                    *base
                } else {
                    jvm_class(db, mapped).unwrap_or(*base)
                }
            } else {
                *base
            };
            let mut changed = mapped_base != *base;
            let mapped_outer = outer.map(|o| {
                let next = part(o, Position::Reference);
                if next != o {
                    changed = true;
                }
                next
            });
            let mapped_args: Box<[TypeArg<'db>]> = if args.is_empty() {
                if !changed {
                    return ty;
                }
                Box::default()
            } else {
                let mut out = Vec::with_capacity(args.len());
                for arg in args.iter() {
                    let next = argument(arg, part);
                    if next != *arg {
                        changed = true;
                    }
                    out.push(next);
                }
                if !changed {
                    return ty;
                }
                out.into_boxed_slice()
            };
            Type::new(
                db,
                TypeKind::Applied {
                    base: mapped_base,
                    args: mapped_args,
                    outer: mapped_outer,
                },
                nullability,
            )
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
            let next = part(*element, Position::Reference);
            if next == *element {
                ty
            } else {
                Type::new(db, TypeKind::Array(next), nullability)
            }
        }
        // `Nothing` and `Nothing?` are both `Void`, as kotlinc writes them.
        TypeKind::Never => named(db, "java.lang", "Void", Vec::new(), nullability).unwrap_or(ty),
        TypeKind::Unit if position == Position::Reference => {
            named(db, "kotlin", "Unit", Vec::new(), Nullability::NotNull).unwrap_or(ty)
        }
        TypeKind::Alias { expansion, .. } => part(*expansion, position),
        TypeKind::Flexible { lower, .. } => {
            let mut inner = *lower;
            while let TypeKind::Flexible { lower, .. } = inner.kind(db) {
                inner = *lower;
            }
            convert_node(db, inner, position, part).with_top_nullability(db, nullability)
        }
        TypeKind::Intersection(parts) => {
            let mut changed = false;
            let converted: Box<[Type<'db>]> = parts
                .iter()
                .map(|&p| {
                    let next = part(p, Position::Reference);
                    if next != p {
                        changed = true;
                    }
                    next
                })
                .collect();
            if changed {
                Type::new(db, TypeKind::Intersection(converted), nullability)
            } else {
                ty
            }
        }
        TypeKind::Function {
            receiver,
            params,
            ret,
            suspend,
        } => {
            let arity = usize::from(receiver.is_some()) + params.len() + usize::from(*suspend);
            let ret_ty = part(*ret, Position::Reference);
            if arity >= 23 {
                let jvm_ret = if *suspend {
                    java_object(db, Nullability::Unknown)
                } else {
                    ret_ty
                };
                return named(
                    db,
                    "kotlin.jvm.functions",
                    "FunctionN",
                    vec![TypeArg::Invariant(jvm_ret)],
                    nullability,
                )
                .unwrap_or(ty);
            }
            let mut parts: Vec<TypeArg<'db>> = receiver
                .iter()
                .chain(params.iter())
                .map(|each| TypeArg::Invariant(part(*each, Position::Reference)))
                .collect();
            if *suspend {
                let Some(continuation) = named(
                    db,
                    "kotlin.coroutines",
                    "Continuation",
                    vec![TypeArg::Contravariant(ret_ty)],
                    Nullability::NotNull,
                ) else {
                    return ty;
                };
                parts.push(TypeArg::Invariant(continuation));
                parts.push(TypeArg::Invariant(java_object(db, Nullability::Unknown)));
            } else {
                parts.push(TypeArg::Invariant(ret_ty));
            }
            let class = format!("Function{arity}");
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

/// `java.lang.Object` resolved from the classpath, falling back to a synthetic
/// identity when no JDK classpath is loaded.
fn java_object<'db>(db: &'db dyn Db, nullability: Nullability) -> Type<'db> {
    let base = vlie_def::resolve_type_id(db, "java.lang", "Object").unwrap_or_else(|| {
        TypeId::new(
            db,
            DeclOrigin::Error,
            FqName::from_segments("java.lang", &["Object"]),
        )
    });
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::default(),
            outer: None,
        },
        nullability,
    )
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
    let fqn = tid.fqn_ref(db);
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

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    #[test]
    fn flexible_java_reference_array_maps_to_jvm_array() {
        let db = TestDb::new();
        let db = db.db();
        let array_id = TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::from_segments("kotlin", &["Array"]),
        );
        let string_id = TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::from_segments("kotlin", &["String"]),
        );
        let elem = Type::new(
            db,
            TypeKind::Applied {
                base: string_id,
                args: Box::default(),
                outer: None,
            },
            Nullability::Unknown,
        );
        let lower = Type::new(
            db,
            TypeKind::Applied {
                base: array_id,
                args: Box::new([TypeArg::Invariant(elem)]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let upper = Type::new(
            db,
            TypeKind::Applied {
                base: array_id,
                args: Box::new([TypeArg::Covariant(elem)]),
                outer: None,
            },
            Nullability::Nullable,
        );
        let flexible = Type::new(
            db,
            TypeKind::Flexible { lower, upper },
            Nullability::Unknown,
        );
        let jvm = kotlin_type_for_java(db, flexible);
        assert_eq!(jvm.nullability(db), Nullability::Unknown);
        assert!(matches!(jvm.kind(db), TypeKind::Array(_)));
    }

    #[test]
    fn kotlin_star_and_contravariant_arrays_map_to_object_array() {
        let db = TestDb::new();
        let db = db.db();
        let array_id = TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::from_segments("kotlin", &["Array"]),
        );
        let string_id = TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::from_segments("kotlin", &["String"]),
        );
        let string_ty = Type::new(
            db,
            TypeKind::Applied {
                base: string_id,
                args: Box::default(),
                outer: None,
            },
            Nullability::NotNull,
        );
        for arg in [TypeArg::Star, TypeArg::Contravariant(string_ty)] {
            let kt_array = Type::new(
                db,
                TypeKind::Applied {
                    base: array_id,
                    args: Box::new([arg]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            let jvm = kotlin_type_for_java(db, kt_array);
            let TypeKind::Array(elem) = jvm.kind(db) else {
                panic!("expected JVM array, got {:?}", jvm.kind(db));
            };
            assert!(matches!(
                elem.kind(db),
                TypeKind::Applied { base, args, .. }
                    if args.is_empty()
                        && base.fqn_ref(db).package.as_str() == "java.lang"
                        && base.fqn_ref(db).class_path[..] == ["Object"]
            ));
        }
    }

    #[test]
    fn deep_nested_conversion_is_stack_safe() {
        let db = TestDb::new();
        let db = db.db();
        let array_id = TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::from_segments("kotlin", &["Array"]),
        );
        let mut ty = Type::new(
            db,
            TypeKind::Applied {
                base: TypeId::new(
                    db,
                    DeclOrigin::Bytecode,
                    FqName::from_segments("kotlin", &["Int"]),
                ),
                args: Box::default(),
                outer: None,
            },
            Nullability::NotNull,
        );
        const DEPTH: usize = 5_000;
        for _ in 0..DEPTH {
            ty = Type::new(
                db,
                TypeKind::Applied {
                    base: array_id,
                    args: Box::new([TypeArg::Invariant(ty)]),
                    outer: None,
                },
                Nullability::NotNull,
            );
        }
        let mut jvm = kotlin_type_for_java(db, ty);
        let mut dims = 0usize;
        while let TypeKind::Array(inner) = jvm.kind(db) {
            dims += 1;
            jvm = *inner;
        }
        assert_eq!(dims, DEPTH);
    }
}
