// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The value types of each language, and a Java declaration's type as
//! Kotlin reads it (SPC-0500, SPC-0530).
//!
//! `int` and `void` are types only Java has. Kotlin's `Int` and `Unit` are
//! classes with members and supertypes, and kotlinc reads a Java member's
//! JVM primitive as the Kotlin class that stands for it, `void` as `Unit`
//! and an array as the array class. A class view says which language reads,
//! so every type made for a reader is made here from the reader's view.

use rustc_hash::FxHashSet;
use vlie_declaration_index::{ClassViewKey, SourceView};
use vlie_salsa::{Db, DeclOrigin, WellKnownType};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

/// Whether `view` reads types as Kotlin does.
pub fn is_kotlin(view: ClassViewKey<'_>) -> bool {
    view.source_view() == SourceView::Declared
}

/// A modeled builtin supplies a classifier, variance and hierarchy even
/// when the reader has no standard library to supply its members.
pub fn type_is_known_for_comparison<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    !ty.has_error(db)
        || type_graph_all(db, ty, |ty, _| match ty.kind(db) {
            TypeKind::Error => false,
            TypeKind::Applied { base, .. } => {
                !matches!(base.origin_ref(db), DeclOrigin::Error)
                    || vlie_declaration_index::is_kotlin_builtin(base.fqn_ref(db))
            }
            _ => true,
        })
}

/// Visit each component of a type once, allowing the predicate to add
/// related types to the worklist.
pub fn type_graph_all<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
    mut check: impl FnMut(Type<'db>, &mut Vec<Type<'db>>) -> bool,
) -> bool {
    let mut pending = vec![ty];
    let mut visited = FxHashSet::default();
    while let Some(ty) = pending.pop() {
        if !visited.insert(ty) {
            continue;
        }
        if !check(ty, &mut pending) {
            return false;
        }
        if let Some(enhancement) = ty.warning_enhancement(db) {
            pending.push(enhancement.ty);
        }
        match ty.kind(db) {
            TypeKind::Applied { args, outer, .. } => {
                pending.extend(args.iter().filter_map(TypeArg::inner));
                pending.extend(outer.iter().copied());
            }
            TypeKind::Array(element) => {
                pending.push(*element);
            }
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                pending.extend(receiver.iter().copied());
                pending.extend(params.iter().copied());
                pending.push(*ret);
            }
            TypeKind::Intersection(parts) => pending.extend(parts.iter().copied()),
            TypeKind::Flexible { lower, upper } => pending.extend([*lower, *upper]),
            captured @ TypeKind::Captured { .. } => {
                pending.extend(captured.capture_bounds());
            }
            TypeKind::Never
            | TypeKind::Unit
            | TypeKind::Primitive(_)
            | TypeKind::IntegerLiteral(_)
            | TypeKind::TypeParam { .. }
            | TypeKind::InferVar { .. }
            | TypeKind::Error => {}
        }
    }
    true
}

/// The type of a `primitive` value to `view`'s reader: `int` to Java and
/// `kotlin.Int` to Kotlin.
pub fn value_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    primitive: PrimitiveType,
) -> Type<'db> {
    if is_kotlin(view)
        && let Some(class) = kotlin_class(db, view, primitive.kotlin_name(), Box::default())
    {
        return class;
    }
    Type::new_primitive(db, primitive)
}

/// The type of what yields no value to `view`'s reader: `void` to Java and
/// `kotlin.Unit` to Kotlin.
pub fn unit_type<'db>(db: &'db dyn Db, view: ClassViewKey<'db>) -> Type<'db> {
    if is_kotlin(view)
        && let Some(unit) = kotlin_class(db, view, "Unit", Box::default())
    {
        return unit;
    }
    Type::new_unit(db)
}

/// The non-null class every class type of `view`'s reader is a subtype of:
/// `java.lang.Object` to Java and `kotlin.Any` to Kotlin.
pub fn top_class<'db>(db: &'db dyn Db, view: ClassViewKey<'db>) -> Type<'db> {
    if is_kotlin(view)
        && let Some(any) = kotlin_class(db, view, "Any", Box::default())
    {
        return any;
    }
    let base = vlie_declaration_index::resolve_type_id_in_view(db, view, "java.lang", "Object")
        .unwrap_or_else(|| {
            vlie_salsa::TypeId::new(
                db,
                vlie_salsa::DeclOrigin::Error,
                vlie_salsa::FqName::from_segments("java.lang", &["Object"]),
            )
        });
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// The primitive whose values `ty` holds: Java's `int` or Kotlin's
/// `kotlin.Int`, and not `kotlin.Int?` or `java.lang.Integer`, which the JVM
/// boxes.
pub fn primitive_of<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<PrimitiveType> {
    match ty.kind(db) {
        TypeKind::Primitive(primitive) => Some(*primitive),
        TypeKind::Applied { base, args, .. }
            if args.is_empty() && ty.nullability(db) != Nullability::Nullable =>
        {
            kotlin_primitive_class(db, *base)
        }
        _ => None,
    }
}

/// The JVM primitive the Kotlin class `ty` stands for, `int` for
/// `kotlin.Int`, whatever `ty`'s nullability; `None` for any other type.
pub fn primitive_of_kotlin_class<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<PrimitiveType> {
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => kotlin_primitive_class(db, *base),
        _ => None,
    }
}

/// The primitive the Kotlin class `class` stands for.
pub fn kotlin_primitive_class<'db>(
    db: &'db dyn Db,
    class: vlie_salsa::TypeId<'db>,
) -> Option<PrimitiveType> {
    let fqn = class.fqn_ref(db);
    match &fqn.class_path[..] {
        [name] if fqn.package.as_str() == "kotlin" => PrimitiveType::from_kotlin_name(name),
        _ => None,
    }
}

/// Whether `ty` is the type of what yields no value to `view`'s reader:
/// Java's `void` for Java, and `void` or non-null `kotlin.Unit` for Kotlin.
///
/// In Java, `kotlin.Unit` is an ordinary reference class (such as the return
/// type argument of `kotlin.jvm.functions.Function1<T, Unit>`), not `void`.
pub fn is_unit<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> bool {
    matches!(ty.kind(db), TypeKind::Unit)
        || (is_kotlin(view)
            && ty.nullability(db) != Nullability::Nullable
            && ty.is_bare(db, WellKnownType::KotlinUnit))
}

/// `ty` as Kotlin reads it where the outermost type is one only Java has or
/// a class that stands for one Kotlin class: `java.lang.String` is
/// `kotlin.String` and `java.lang.Integer` is `kotlin.Int`. A collection
/// interface stays as it is, since `java.util.List` stands for both `List`
/// and `MutableList`. `element` gives what a part of `ty` is read as.
pub fn java_type_for_kotlin<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
    element: impl Fn(Type<'db>) -> Type<'db>,
) -> Option<Type<'db>> {
    let nullability = ty.nullability(db);
    match ty.kind(db) {
        TypeKind::Primitive(primitive) => Some(value_type(db, view, *primitive)),
        TypeKind::Unit => Some(unit_type(db, view)),
        TypeKind::Array(of) => match of.kind(db) {
            TypeKind::Primitive(primitive) => {
                let name = primitive.kotlin_array_class_name();
                let simple = name.strip_prefix("kotlin.").unwrap_or(name);
                kotlin_class_with_nullability(db, view, simple, Box::default(), nullability)
            }
            _ => {
                // Kotlin reads a Java reference array `T[]` as the flexible
                // array type `Array<(out) T!>!` (`(Array<T!>..Array<out T!>?)`),
                // so `Array<String>` and `Array<out String>` are accepted by
                // Java `Object[]` / `String[]` parameters while reads retain
                // invariant `Array<T!>`.
                let elem = element(*of);
                let lower_nullability = if nullability == Nullability::Nullable {
                    Nullability::Nullable
                } else {
                    Nullability::NotNull
                };
                let upper_nullability = if nullability == Nullability::NotNull {
                    Nullability::NotNull
                } else {
                    Nullability::Nullable
                };
                let lower = kotlin_class_with_nullability(
                    db,
                    view,
                    "Array",
                    Box::new([TypeArg::Invariant(elem)]),
                    lower_nullability,
                )?;
                let upper = kotlin_class_with_nullability(
                    db,
                    view,
                    "Array",
                    Box::new([TypeArg::Covariant(elem)]),
                    upper_nullability,
                )?;
                Some(Type::new(
                    db,
                    TypeKind::Flexible { lower, upper },
                    nullability,
                ))
            }
        },
        TypeKind::Applied {
            base,
            args,
            outer: None,
        } => {
            let class = mapped_class(db, *base)?;
            let args = args
                .iter()
                .map(|arg| match arg {
                    TypeArg::Invariant(t) => TypeArg::Invariant(element(*t)),
                    TypeArg::Covariant(t) => TypeArg::Covariant(element(*t)),
                    TypeArg::Contravariant(t) => TypeArg::Contravariant(element(*t)),
                    TypeArg::Star => TypeArg::Star,
                })
                .collect();
            kotlin_class_with_nullability(db, view, class, args, nullability)
        }
        _ => None,
    }
}

/// The outermost type of `ty` as Kotlin source writes it: a JVM primitive or
/// array as its Kotlin class, a mapped Java class as the Kotlin class that
/// stands for it, a collection as the mutable interface, which has every
/// member the Java one has. Its parts stay as they are, for a caller that
/// walks them under its own depth bound, and nullability is unchanged.
pub fn java_node_for_kotlin<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    match ty.kind(db) {
        TypeKind::Primitive(_) | TypeKind::Unit | TypeKind::Array(_) => {
            java_type_for_kotlin(db, view, ty, |part| part).unwrap_or(ty)
        }
        TypeKind::Applied { base, args, outer } => match written_class(db, view, *base) {
            Some(base) => {
                let (args, outer) = (args.clone(), *outer);
                let kind = TypeKind::Applied { base, args, outer };
                Type::new(db, kind, ty.nullability(db))
            }
            None => ty,
        },
        _ => ty,
    }
}

/// The Kotlin class that stands for the Java class `java` in Kotlin source.
fn written_class<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    java: vlie_salsa::TypeId<'db>,
) -> Option<vlie_salsa::TypeId<'db>> {
    let fqn = java.fqn_ref(db);
    if !fqn.package.starts_with("java.") {
        return None;
    }
    let dotted = format!("{}.{}", fqn.package, fqn.class_path.join("."));
    if let Some(primitive) = PrimitiveType::from_boxed_class_name(&dotted) {
        let name = primitive.kotlin_name();
        return vlie_declaration_index::kotlin_builtin_type_id_in_view(db, view, name);
    }
    let mapped = vlie_metadata_kotlin::kotlin_inherited_name(&dotted)?;
    vlie_name_resolution::mapped_kotlin_class(db, view, mapped, |_, name| {
        vlie_declaration_index::kotlin_builtin_type_id_in_view(db, view, name)
    })
}

/// The JVM class from which a mapped Kotlin type exposes additional members.
/// The returned class is read only for members allowed by the caller's ordinary
/// or supertype lookup policy.
pub fn mapped_java_member_class<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    kotlin: vlie_salsa::TypeId<'db>,
) -> Option<vlie_salsa::TypeId<'db>> {
    let platform = view.target_platform(db);
    if !is_kotlin(view) || !platform.uses_jvm() {
        return None;
    }
    if kotlin.is(db, WellKnownType::KotlinAny) {
        return None;
    }
    let fqn = kotlin.fqn_ref(db);
    if !fqn.package.starts_with("kotlin") {
        return None;
    }
    let kotlin_name = fqn.display();
    let mapped = vlie_declaration_types::jvm_mapped_name(&kotlin_name, platform);
    if mapped == kotlin_name {
        return None;
    }
    vlie_name_resolution::mapped_kotlin_class(db, view, mapped, |package, name| {
        vlie_declaration_index::resolve_type_id_in_view(db, view, package, name)
    })
}

/// The simple name of the one class of the package `kotlin` that the class
/// `java` stands for to Kotlin.
fn mapped_class<'db>(db: &'db dyn Db, java: vlie_salsa::TypeId<'db>) -> Option<&'static str> {
    let fqn = java.fqn_ref(db);
    let [name] = &fqn.class_path[..] else {
        return None;
    };
    Some(match (fqn.package.as_str(), name.as_str()) {
        ("java.lang", "Boolean") => "Boolean",
        ("java.lang", "Byte") => "Byte",
        ("java.lang", "Short") => "Short",
        ("java.lang", "Integer") => "Int",
        ("java.lang", "Long") => "Long",
        ("java.lang", "Float") => "Float",
        ("java.lang", "Double") => "Double",
        ("java.lang", "Character") => "Char",
        ("java.lang", "Object") => "Any",
        ("java.lang", "String") => "String",
        ("java.lang", "CharSequence") => "CharSequence",
        ("java.lang", "Comparable") => "Comparable",
        ("java.lang", "Number") => "Number",
        ("java.lang", "Throwable") => "Throwable",
        ("java.lang", "Cloneable") => "Cloneable",
        ("java.lang", "Enum") => "Enum",
        ("java.lang.annotation", "Annotation") => "Annotation",
        _ => return None,
    })
}

/// The array a Kotlin function reads its `vararg` parameter as, whose
/// arguments are each an `element`: `IntArray` for `Int` and
/// `Array<out String>` for `String`.
pub fn vararg_parameter<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    element: Type<'db>,
) -> Type<'db> {
    let array = match (primitive_of(db, element), unsigned_name(db, element)) {
        (Some(primitive), _) => {
            let name = primitive.kotlin_array_class_name();
            let simple = name.strip_prefix("kotlin.").unwrap_or(name);
            kotlin_class(db, view, simple, Box::default())
        }
        (None, Some(name)) => kotlin_class(db, view, &format!("{name}Array"), Box::default()),
        (None, None) => kotlin_class(db, view, "Array", Box::new([TypeArg::Covariant(element)])),
    };
    array.unwrap_or_else(|| Type::new_error(db))
}

/// The name of the unsigned integer class `ty` is.
pub fn unsigned_name<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<&'static str> {
    if ty.nullability(db) == Nullability::Nullable {
        return None;
    }
    [
        (WellKnownType::KotlinUByte, "UByte"),
        (WellKnownType::KotlinUShort, "UShort"),
        (WellKnownType::KotlinUInt, "UInt"),
        (WellKnownType::KotlinULong, "ULong"),
    ]
    .into_iter()
    .find_map(|(class, name)| ty.is_bare(db, class).then_some(name))
}

/// What an arithmetic operator function gives for two unsigned integers:
/// `ULong` where one is a `ULong`, and `UInt` otherwise. `None` where one
/// isn't unsigned.
pub fn unsigned_arithmetic_result<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    a: Type<'db>,
    b: Type<'db>,
) -> Option<Type<'db>> {
    let (a, b) = (unsigned_name(db, a)?, unsigned_name(db, b)?);
    let result = if a == "ULong" || b == "ULong" {
        "ULong"
    } else {
        "UInt"
    };
    Some(builtin(db, view, result))
}

/// Whether kotlinc takes a parameter of the number type `a` over one of the
/// unrelated number type `b`, whatever the nullability of either: an `Int`
/// over any other integer and a `Short` over a `Byte`, the unsigned types
/// alike, and a `Double` over a `Float`. Nothing decides between a `Long` and
/// a `Short`.
pub fn is_preferred_number<'db>(db: &'db dyn Db, a: Type<'db>, b: Type<'db>) -> bool {
    use PrimitiveType::{Byte, Double, Float, Int, Long, Short};
    let bare = |t: Type<'db>| t.with_nullability_stripped(db);
    let (a, b) = (bare(a), bare(b));
    match (primitive_of(db, a), primitive_of(db, b)) {
        (Some(Int), Some(Long | Short | Byte))
        | (Some(Short), Some(Byte))
        | (Some(Double), Some(Float)) => true,
        _ => matches!(
            (unsigned_name(db, a), unsigned_name(db, b)),
            (Some("UInt"), Some("ULong" | "UShort" | "UByte")) | (Some("UShort"), Some("UByte"))
        ),
    }
}

/// The element a spread of the array `array` supplies: that of a Kotlin or a
/// Java array.
pub fn array_element<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    mut array: Type<'db>,
) -> Option<Type<'db>> {
    const MAX_UNWRAP: usize = 32;
    for _ in 0..MAX_UNWRAP {
        match array.kind(db) {
            TypeKind::Flexible { lower, .. } => array = *lower,
            _ => break,
        }
    }
    match array.kind(db) {
        TypeKind::Array(element) => Some(*element),
        TypeKind::Applied { base, args, .. } => {
            let fqn = base.fqn_ref(db);
            let [name] = &fqn.class_path[..] else {
                return None;
            };
            if fqn.package.as_str() != "kotlin" {
                return None;
            }
            let element = name.strip_suffix("Array")?;
            if element.is_empty() {
                return match args.as_ref() {
                    [TypeArg::Invariant(element) | TypeArg::Covariant(element)] => Some(*element),
                    [TypeArg::Star | TypeArg::Contravariant(_)] => Some(Type::new(
                        db,
                        TypeKind::Applied {
                            base: vlie_declaration_index::kotlin_builtin_type_id_in_view(
                                db, view, "Any",
                            )?,
                            args: Box::default(),
                            outer: None,
                        },
                        Nullability::Nullable,
                    )),
                    _ => None,
                };
            }
            if let Some(primitive) = PrimitiveType::from_kotlin_name(element) {
                return Some(value_type(db, view, primitive));
            }
            matches!(element, "UByte" | "UShort" | "UInt" | "ULong")
                .then(|| builtin(db, view, element))
        }
        _ => None,
    }
}

/// The reference array `array` with `element` in place of its element, in
/// both bounds of one that Kotlin reads from Java. Any other type is
/// returned as it is.
pub fn with_array_element<'db>(db: &'db dyn Db, array: Type<'db>, element: Type<'db>) -> Type<'db> {
    let kind = match array.kind(db) {
        TypeKind::Flexible { lower, upper } => TypeKind::Flexible {
            lower: with_array_element(db, *lower, element),
            upper: with_array_element(db, *upper, element),
        },
        TypeKind::Array(_) => TypeKind::Array(element),
        TypeKind::Applied { base, args, outer } => {
            let arg = match args.as_ref() {
                [TypeArg::Invariant(_)] => TypeArg::Invariant(element),
                [TypeArg::Covariant(_)] => TypeArg::Covariant(element),
                _ => return array,
            };
            TypeKind::Applied {
                base: *base,
                args: Box::new([arg]),
                outer: *outer,
            }
        }
        _ => return array,
    };
    Type::new_with_warning(
        db,
        kind,
        array.nullability(db),
        array.warning_enhancement(db),
    )
}

/// The variable-arity parameter type `array` as inference reads one, the
/// array of its element.
pub fn vararg_array<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, array: Type<'db>) -> Type<'db> {
    match array_element(db, view, array) {
        Some(element) => Type::new(db, TypeKind::Array(element), array.nullability(db)),
        None => array,
    }
}

/// The non-null class of the Kotlin builtin type `name`, which takes no type
/// arguments, as `view` reads it.
pub fn builtin<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, name: &str) -> Type<'db> {
    kotlin_class(db, view, name, Box::default()).unwrap_or_else(|| Type::new_error(db))
}

/// The non-null class of the Kotlin builtin type `name` applied to `args`, as
/// `view` reads it.
pub fn kotlin_class<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    name: &str,
    args: Box<[TypeArg<'db>]>,
) -> Option<Type<'db>> {
    kotlin_class_with_nullability(db, view, name, args, Nullability::NotNull)
}

fn kotlin_class_with_nullability<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    name: &str,
    args: Box<[TypeArg<'db>]>,
    nullability: Nullability,
) -> Option<Type<'db>> {
    let base = vlie_declaration_index::kotlin_builtin_type_id_in_view(db, view, name)?;
    Some(Type::new(
        db,
        TypeKind::Applied {
            base,
            args,
            outer: None,
        },
        nullability,
    ))
}
