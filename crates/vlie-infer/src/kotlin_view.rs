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
use vlie_def::{ClassViewKey, SourceView};
use vlie_salsa::{Db, DeclOrigin, WellKnownType};
use vlie_types::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

/// Whether `view` reads types as Kotlin does.
pub(crate) fn is_kotlin(view: ClassViewKey<'_>) -> bool {
    view.source_view() == SourceView::Declared
}

/// A modeled builtin supplies a classifier, variance and hierarchy even
/// when the reader has no standard library to supply its members.
pub(crate) fn type_is_known_for_comparison<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    !ty.has_error(db)
        || type_graph_all(db, ty, |ty, _| match ty.kind(db) {
            TypeKind::Error => false,
            TypeKind::Applied { base, .. } => {
                !matches!(base.origin_ref(db), DeclOrigin::Error)
                    || vlie_def::is_kotlin_builtin(base.fqn_ref(db))
            }
            _ => true,
        })
}

/// Visit each component of a type once, allowing the predicate to add
/// related types to the worklist.
pub(crate) fn type_graph_all<'db>(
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
pub(crate) fn value_type<'db>(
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
pub(crate) fn unit_type<'db>(db: &'db dyn Db, view: ClassViewKey<'db>) -> Type<'db> {
    if is_kotlin(view)
        && let Some(unit) = kotlin_class(db, view, "Unit", Box::default())
    {
        return unit;
    }
    Type::new_unit(db)
}

/// The non-null class every class type of `view`'s reader is a subtype of:
/// `java.lang.Object` to Java and `kotlin.Any` to Kotlin.
pub(crate) fn top_class<'db>(db: &'db dyn Db, view: ClassViewKey<'db>) -> Type<'db> {
    if is_kotlin(view)
        && let Some(any) = kotlin_class(db, view, "Any", Box::default())
    {
        return any;
    }
    let base =
        vlie_def::resolve_type_id_in_view(db, view, "java.lang", "Object").unwrap_or_else(|| {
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
pub(crate) fn primitive_of_kotlin_class<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
) -> Option<PrimitiveType> {
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => kotlin_primitive_class(db, *base),
        _ => None,
    }
}

/// The primitive the Kotlin class `class` stands for.
pub(crate) fn kotlin_primitive_class<'db>(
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
pub(crate) fn is_unit<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> bool {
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
pub(crate) fn java_type_for_kotlin<'db>(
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
pub(crate) fn java_node_for_kotlin<'db>(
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
        return vlie_def::kotlin_builtin_type_id_in_view(db, view, name);
    }
    let mapped = vlie_def::kotlin_inherited_name(&dotted)?;
    vlie_resolve::mapped_kotlin_class(db, view, mapped, |_, name| {
        vlie_def::kotlin_builtin_type_id_in_view(db, view, name)
    })
}

/// The JVM class from which a mapped Kotlin type exposes additional members.
/// The returned class is read only for members allowed by the caller's ordinary
/// or supertype lookup policy.
pub(crate) fn mapped_java_member_class<'db>(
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
    let mapped = vlie_def::jvm_mapped_name(&kotlin_name, platform);
    if mapped == kotlin_name {
        return None;
    }
    vlie_resolve::mapped_kotlin_class(db, view, mapped, |package, name| {
        vlie_def::resolve_type_id_in_view(db, view, package, name)
    })
}

/// The mapped Kotlin declarations that can already represent a Java method.
/// A read-only collection also accounts for its mutable counterpart's
/// declared functions, including those declared by its mapped supertypes.
fn mapped_declarations<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    kotlin: vlie_salsa::TypeId<'db>,
) -> Vec<vlie_salsa::TypeId<'db>> {
    let own = Type::new(
        db,
        TypeKind::Applied {
            base: kotlin,
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    );
    let supers = crate::supertypes::parameterized_supertypes(db, view, own);
    let mut seen = FxHashSet::default();
    let mut declarations = Vec::new();
    if seen.insert(kotlin) {
        declarations.push(kotlin);
    }
    for ty in supers.iter() {
        if let TypeKind::Applied { base, .. } = ty.kind(db)
            && base.fqn_ref(db).package.starts_with("kotlin")
            && seen.insert(*base)
        {
            declarations.push(*base);
        }
    }
    let counterparts: Vec<_> = declarations
        .iter()
        .filter_map(|class| {
            let fqn = class.fqn_ref(db);
            if fqn.package != "kotlin.collections" {
                return None;
            }
            let name = match &fqn.class_path[..] {
                [name] if !name.starts_with("Mutable") => {
                    format!("kotlin.collections.Mutable{name}")
                }
                [map, entry] if map == "Map" && entry == "Entry" => {
                    "kotlin.collections.MutableMap.MutableEntry".to_owned()
                }
                _ => return None,
            };
            vlie_resolve::mapped_kotlin_class(db, view, &name, |package, name| {
                vlie_def::resolve_type_id_in_view(db, view, package, name)
            })
        })
        .collect();
    for class in counterparts {
        if seen.insert(class) {
            declarations.push(class);
        }
    }
    declarations
}

/// Whether an own Java instance method contributes to the mapped Kotlin
/// override and super-call scope. The Java declaration keeps its identity.
pub(crate) fn mapped_java_super_member<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    kotlin: vlie_salsa::TypeId<'db>,
    java: vlie_salsa::TypeId<'db>,
    index: u32,
) -> bool {
    use vlie_def::{MemberDeclKind, Modifiers, Name, Visibility};
    let java_decl = vlie_def::type_decl_in(db, view, java);
    let Some(member) = java_decl.member(db, index) else {
        return false;
    };
    let MemberDeclKind::Method { params, .. } = &member.kind else {
        return false;
    };
    if member.modifiers.contains(Modifiers::STATIC)
        || !matches!(
            member.visibility,
            Visibility::Public | Visibility::Protected
        )
    {
        return false;
    }
    let Some(descriptor) = java_decl.jvm_member_descriptor(index) else {
        return false;
    };
    let kotlin_fqn = kotlin.fqn_ref(db);
    if !vlie_def::mapped_java_super_signature(
        &kotlin_fqn.display(),
        &java.fqn_ref(db).display(),
        member.name.as_str(),
        descriptor,
    ) {
        return false;
    }
    // A final Kotlin classifier cannot be a legal supertype. Its visible
    // Java additions belong to ordinary lookup only.
    if vlie_def::type_decl_in(db, view, kotlin)
        .modifiers(db)
        .contains(Modifiers::FINAL)
    {
        return false;
    }
    let mut erased: Option<Option<Box<[String]>>> = None;
    let property = params
        .is_empty()
        .then(|| vlie_def::jvm_names::kotlin_property_of_java_getter(member.name.as_str()))
        .flatten()
        .map(Name::new);
    for owner in mapped_declarations(db, view, kotlin) {
        let decl = vlie_def::type_decl_in(db, view, owner);
        if let Some(property) = &property
            && decl
                .members_named_in(db, vlie_salsa::Language::Kotlin, property)
                .iter()
                .any(|m| matches!(m.kind, MemberDeclKind::Property { .. }))
        {
            return false;
        }
        for other in decl
            .members_named_in(db, vlie_salsa::Language::Kotlin, &member.name)
            .iter()
        {
            if !matches!(other.kind, MemberDeclKind::Method { .. })
                || other.modifiers.contains(Modifiers::STATIC)
            {
                continue;
            }
            if decl.jvm_member_descriptor(other.member_index) == Some(descriptor)
                || erased
                    .get_or_insert_with(|| {
                        crate::member_parameters::erased_parameter_names_given(
                            db, view, java, index, None,
                        )
                    })
                    .as_ref()
                    .is_some_and(|erased| {
                        crate::member_parameters::erased_parameter_names_given(
                            db,
                            view,
                            owner,
                            other.member_index,
                            None,
                        )
                        .as_ref()
                            == Some(erased)
                    })
            {
                return false;
            }
        }
    }
    true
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
pub(crate) fn vararg_parameter<'db>(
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
pub(crate) fn unsigned_name<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<&'static str> {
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

/// `ty` with null left out, as `ty!!` is: Kotlin's `T & Any` for a type
/// variable whose bounds hold null. Preserves an independent
/// [`vlie_types::WarningEnhancement`] (such as read-only collection mutability)
/// with its own top-level nullability narrowed, dropping any pure-nullability
/// enhancement that now matches the narrowed base type.
pub(crate) fn non_null<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> Type<'db> {
    non_null_bounded(db, view, ty, 0)
}

/// Maximum intersection/flexible nesting depth unwrapped by [`non_null`].
const MAX_NON_NULL_DEPTH: usize = 32;

fn non_null_bounded<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
    depth: usize,
) -> Type<'db> {
    if depth >= MAX_NON_NULL_DEPTH {
        return ty;
    }
    let kind = ty.kind(db);
    let warning = ty.warning_enhancement(db);
    if ty.nullability(db) == Nullability::NotNull
        && warning.is_none()
        && !matches!(kind, TypeKind::Intersection(_) | TypeKind::Flexible { .. })
        && !holds_null(db, view, ty)
    {
        return ty;
    }
    let base = match kind {
        TypeKind::Intersection(parts) if is_kotlin(view) => {
            // FIR makes each component definitely non-null. Changing only the
            // outer marker can leave every component nullable, particularly a
            // previous null-only smart cast with a Nothing? component.
            let mut changed = ty.nullability(db) != Nullability::NotNull;
            let mut updated = Vec::with_capacity(parts.len());
            for &part in parts.iter() {
                let next = non_null_bounded(db, view, part, depth + 1);
                if next != part {
                    changed = true;
                }
                updated.push(next);
            }
            if !changed {
                ty.without_warning_enhancement(db)
            } else {
                Type::new(
                    db,
                    TypeKind::Intersection(updated.into_boxed_slice()),
                    Nullability::NotNull,
                )
            }
        }
        TypeKind::Flexible { lower, upper } => {
            let lower = non_null_bounded(db, view, *lower, depth + 1);
            let upper = non_null_bounded(db, view, *upper, depth + 1);
            if lower == upper {
                lower
            } else {
                Type::new(
                    db,
                    TypeKind::Flexible { lower, upper },
                    Nullability::NotNull,
                )
            }
        }
        _ => {
            let base = if ty.nullability(db) == Nullability::NotNull && warning.is_none() {
                ty
            } else {
                Type::new(db, kind.clone(), Nullability::NotNull)
            };
            if holds_null(db, view, base) {
                definitely_non_null(db, view, base)
            } else {
                base
            }
        }
    };
    match warning {
        Some(ew) => {
            let enhanced = non_null_bounded(db, view, ew.ty, depth + 1);
            if enhanced == base {
                base
            } else {
                base.with_warning_enhancement(db, enhanced, ew.origin)
            }
        }
        None => base,
    }
}

/// Kotlin's `ty & Any`.
pub(crate) fn definitely_non_null<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    let non_null = Type::new(db, ty.kind(db).clone(), Nullability::NotNull);
    let parts = Box::new([non_null, top_class(db, view)]);
    Type::new(db, TypeKind::Intersection(parts), Nullability::NotNull)
}

/// Whether `ty`, written without a `?`, is a Kotlin type variable that can
/// still hold null, because each of its bounds can: an unbounded `T` is
/// bounded by `Any?`. A variable whose bounds aren't known isn't.
pub(crate) fn holds_null<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> bool {
    /// How many variables, each the bound of the one before, are followed.
    const LONGEST_CHAIN: usize = 16;

    if !is_kotlin(view) {
        return false;
    }
    let mut work = vec![(ty, 0)];
    let mut visited = FxHashSet::default();
    while let Some((ty, depth)) = work.pop() {
        if ty.nullability(db) == Nullability::Nullable {
            continue;
        }
        if !visited.insert(ty) {
            continue;
        }
        if depth > LONGEST_CHAIN {
            return false;
        }
        match ty.kind(db) {
            TypeKind::TypeParam { owner, index } => {
                let Some(bounds) =
                    crate::declared_bounds::declared_bounds_as_written(db, view, *owner, *index)
                else {
                    return false;
                };
                work.extend(bounds.into_iter().map(|bound| (bound, depth + 1)));
            }
            TypeKind::Captured { .. } => {
                let Some(upper) = ty.captured_upper(db) else {
                    return false;
                };
                work.push((upper, depth + 1));
            }
            TypeKind::Flexible { lower, .. } => {
                work.push((*lower, depth + 1));
            }
            TypeKind::Intersection(parts) if !parts.is_empty() => {
                work.extend(parts.iter().map(|part| (*part, depth + 1)));
            }
            _ => return false,
        }
    }
    true
}

/// What an arithmetic operator function gives for two unsigned integers:
/// `ULong` where one is a `ULong`, and `UInt` otherwise. `None` where one
/// isn't unsigned.
pub(crate) fn unsigned_arithmetic_result<'db>(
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
pub(crate) fn is_preferred_number<'db>(db: &'db dyn Db, a: Type<'db>, b: Type<'db>) -> bool {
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
pub(crate) fn array_element<'db>(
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
                            base: vlie_def::kotlin_builtin_type_id_in_view(db, view, "Any")?,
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
pub(crate) fn with_array_element<'db>(
    db: &'db dyn Db,
    array: Type<'db>,
    element: Type<'db>,
) -> Type<'db> {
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
pub(crate) fn vararg_array<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    array: Type<'db>,
) -> Type<'db> {
    match array_element(db, view, array) {
        Some(element) => Type::new(db, TypeKind::Array(element), array.nullability(db)),
        None => array,
    }
}

/// The non-null class of the Kotlin builtin type `name`, which takes no type
/// arguments, as `view` reads it.
pub(crate) fn builtin<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, name: &str) -> Type<'db> {
    kotlin_class(db, view, name, Box::default()).unwrap_or_else(|| Type::new_error(db))
}

/// The non-null class of the Kotlin builtin type `name` applied to `args`, as
/// `view` reads it.
pub(crate) fn kotlin_class<'db>(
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
    let base = vlie_def::kotlin_builtin_type_id_in_view(db, view, name)?;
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

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    /// The views a Java file's and a Kotlin file's reader takes.
    fn views(db: &TestDb, java: vlie_salsa::SourceFile) -> [ClassViewKey<'_>; 2] {
        let java = ClassViewKey::of_file(db.db(), java.file_id(db.db()));
        [java, ClassViewKey::POOL]
    }

    #[test]
    fn a_value_type_is_a_primitive_to_java_and_a_class_to_kotlin() {
        let (db, java) = TestDb::single_java("class A { }");
        let [java, kotlin] = views(&db, java);
        let db = db.db();
        assert_eq!(
            value_type(db, java, PrimitiveType::Int),
            Type::new_primitive(db, PrimitiveType::Int)
        );
        assert_eq!(unit_type(db, java), Type::new_unit(db));
        let int = value_type(db, kotlin, PrimitiveType::Int);
        assert!(int.is_bare(db, WellKnownType::KotlinInt));
        let kotlin_unit = unit_type(db, kotlin);
        assert!(kotlin_unit.is_bare(db, WellKnownType::KotlinUnit));
        assert!(is_unit(db, java, Type::new_unit(db)));
        assert!(!is_unit(db, java, kotlin_unit));
        assert!(is_unit(db, kotlin, Type::new_unit(db)));
        assert!(is_unit(db, kotlin, kotlin_unit));
        assert_eq!(primitive_of(db, int), Some(PrimitiveType::Int));
        assert_eq!(primitive_of(db, int.or_null(db)), None);
    }

    #[test]
    fn kotlin_reads_java_primitives_with_modeled_builtins_without_stdlib() {
        let (db, _) = TestDb::single_kotlin("fun f() = 1");
        let db = db.db();
        let view = ClassViewKey::POOL;
        for primitive in PrimitiveType::ALL {
            let name = primitive.kotlin_name();
            assert!(vlie_def::resolve_type_id_in_view(db, view, "kotlin", name).is_none());
            let expected = vlie_def::kotlin_builtin_type_id(db, name).unwrap();
            assert_eq!(expected.origin(db), vlie_salsa::DeclOrigin::Error);
            let jvm = Type::new_primitive(db, primitive);
            let read = crate::platform_reading::canonicalize_type_in_view(db, view, jvm);
            assert!(matches!(read.kind(db), TypeKind::Applied { base, args, .. }
                if *base == expected && args.is_empty()));
            assert_eq!(primitive_of_kotlin_class(db, read), Some(primitive));
            if primitive == PrimitiveType::Int {
                let number = builtin(db, view, "Number");
                let any = builtin(db, view, "Any");
                let mut checker = crate::subtype_checker::SubtypeChecker::new(db, view);
                assert!(checker.is_subtype(read, number));
                assert!(checker.is_subtype(number, any));
            }
        }
    }

    #[test]
    fn non_null_intersection_refines_components_idempotently() {
        let (mut db, file) = TestDb::single_kotlin("class Box<T>");
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, file.file_id(db));
        let int = value_type(db, view, PrimitiveType::Int);
        let nullable_int = int.with_top_nullability(db, Nullability::Nullable);
        let null_only = Type::new(
            db,
            TypeKind::Intersection(Box::new([nullable_int, Type::null_type(db)])),
            Nullability::Nullable,
        );
        let bottom = Type::new_never(db, Nullability::NotNull);
        let narrowed = non_null(db, view, null_only);
        assert!(matches!(narrowed.kind(db), TypeKind::Intersection(parts)
            if parts.as_ref() == [int, bottom]));
        assert_eq!(non_null(db, view, narrowed), narrowed);

        let owner = vlie_def::resolve_type_id_in_view(db, view, "", "Box").unwrap();
        let variable = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::Nullable,
        );
        let definitely = non_null(db, view, variable);
        assert!(matches!(definitely.kind(db), TypeKind::Intersection(_)));
        assert_eq!(non_null(db, view, definitely), definitely);
        let nested = Type::new(
            db,
            TypeKind::Intersection(Box::new([definitely, int])),
            Nullability::NotNull,
        );
        assert_eq!(non_null(db, view, nested), nested);
    }

    #[test]
    fn kotlin_reads_java_int_as_the_builtin_visible_in_its_compilation() {
        use std::collections::BTreeMap;

        use vlie_salsa::{Compilation, CompilationId, FileCompilations};

        let mut db = TestDb::new();
        let (_, hidden) = db.add_kotlin("package kotlin; class Int");
        let (_, visible) = db.add_kotlin("package kotlin; class Int");
        let (_, reader) = db.add_kotlin("fun f() = 1");
        db.seal_workspace();
        let id = |name: &str| CompilationId {
            module: "stdlib".into(),
            name: name.into(),
        };
        let compilations = FileCompilations::new(
            db.db(),
            BTreeMap::from([
                (hidden, id("hidden")),
                (visible, id("visible")),
                (reader, id("visible")),
            ]),
            BTreeMap::from([
                (id("hidden"), Compilation::default()),
                (id("visible"), Compilation::default()),
            ]),
        );
        db.db_mut().set_file_compilations(compilations);
        let db = db.db();
        let jvm = Type::new_primitive(db, PrimitiveType::Int);
        let mut read_classes = Vec::new();
        for (file, declaration) in [(hidden, hidden), (reader, visible)] {
            let view = ClassViewKey::of_file(db, file);
            assert_ne!(view, ClassViewKey::POOL);
            let expected = vlie_def::resolve_type_id_in_view(db, view, "kotlin", "Int").unwrap();
            assert_eq!(
                expected.origin(db),
                vlie_salsa::DeclOrigin::Source(declaration)
            );
            let read = crate::platform_reading::canonicalize_type_in_view(db, view, jvm);
            assert!(matches!(read.kind(db), TypeKind::Applied { base, args, .. }
                if *base == expected && args.is_empty()));
            assert_eq!(
                primitive_of_kotlin_class(db, read),
                Some(PrimitiveType::Int)
            );
            read_classes.push(read);
        }
        assert_ne!(read_classes[0], read_classes[1]);
    }

    #[test]
    fn kotlin_reads_a_java_array_as_an_array_class() {
        let (db, _) = TestDb::single_java("class A { }");
        let db = db.db();
        let view = ClassViewKey::POOL;
        let int = Type::new_primitive(db, PrimitiveType::Int);
        let row = Type::new(db, TypeKind::Array(int), Nullability::Unknown);
        let grid = Type::new(db, TypeKind::Array(row), Nullability::Unknown);
        let read = |ty| crate::platform_reading::canonicalize_type_in_view(db, view, ty);

        let row = read(row);
        assert!(matches!(row.kind(db), TypeKind::Applied { base, args, .. }
            if base.fqn(db).class_path[..] == ["IntArray"] && args.is_empty()));
        assert_eq!(row.nullability(db), Nullability::Unknown);
        assert_eq!(
            array_element(db, view, row),
            Some(value_type(db, view, PrimitiveType::Int))
        );
        assert_eq!(array_element(db, view, read(grid)), Some(row));
        assert!(!read(grid).has_java_type(db));
    }
}
