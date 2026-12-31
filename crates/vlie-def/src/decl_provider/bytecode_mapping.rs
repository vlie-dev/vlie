// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Conversions from `vlie_stubs` class-file records and signatures into the
//! declaration layer's item-tree and member models.

use smol_str::SmolStr;
use vlie_salsa::FqName;

use crate::item_tree::{
    Annotation, Modifiers, Name, Nullability, PrimitiveType, TypeRef, Variance, Visibility,
    WildcardBound,
};

use super::{DeclKind, MemberDecl, MemberDeclKind, ParamDecl};

/// Splits a dotted binary FQN into `(package, simple_binary_name)`.
pub(crate) fn split_stub_fqn(fqn: &str) -> (&str, &str) {
    match fqn.rfind('.') {
        Some(dot) => (&fqn[..dot], &fqn[dot + 1..]),
        None => ("", fqn),
    }
}

/// The member-name segments of a JVM binary class name. A dollar sign is
/// also legal in an identifier (JLS 3.8); leading, trailing and consecutive
/// dollars cannot delimit an empty member name. Keep them in their written
/// identifier so class-file references and explicit imports agree.
pub(crate) fn binary_class_segments(simple: &str) -> smallvec::SmallVec<[&str; 2]> {
    let bytes = simple.as_bytes();
    let mut segments = smallvec::SmallVec::new();
    let mut start = 0;
    for (index, &byte) in bytes.iter().enumerate() {
        if byte == b'$'
            && index > 0
            && index + 1 < bytes.len()
            && bytes[index - 1] != b'$'
            && bytes[index + 1] != b'$'
        {
            segments.push(&simple[start..index]);
            start = index + 1;
        }
    }
    segments.push(&simple[start..]);
    segments
}

pub(super) fn stub_fqn_to_def_fqn(fqn: &str) -> FqName {
    let (pkg, simple) = split_stub_fqn(fqn);
    FqName::new(SmolStr::new(pkg), Box::new([SmolStr::new(simple)]))
}

pub(super) fn map_stub_visibility(v: vlie_stubs::Visibility) -> Visibility {
    match v {
        vlie_stubs::Visibility::Public => Visibility::Public,
        vlie_stubs::Visibility::Internal => Visibility::Internal,
        vlie_stubs::Visibility::Protected => Visibility::Protected,
        vlie_stubs::Visibility::Package => Visibility::PackagePrivate,
        vlie_stubs::Visibility::Private => Visibility::Private,
    }
}

/// The def-level nullability a member stub states for one of its types,
/// or `None` when it states none and the class default applies.
pub(super) fn stated_nullability(
    n: vlie_stubs::MemberNullability,
    annotation: Option<&vlie_stubs::JavaNullabilityAnnotation>,
) -> Option<Nullability> {
    match n {
        vlie_stubs::MemberNullability::NonNull => Some(Nullability::NotNull),
        vlie_stubs::MemberNullability::Nullable => Some(Nullability::Nullable),
        vlie_stubs::MemberNullability::Unknown
            if annotation.is_some_and(|a| a.explicitly_unspecified()) =>
        {
            Some(Nullability::Unknown)
        }
        vlie_stubs::MemberNullability::Unknown | vlie_stubs::MemberNullability::Checked => None,
    }
}

/// `ty` with its own, outermost nullability set to `nullable`; the types
/// inside it keep theirs.
pub(super) fn with_top_level_nullability(mut ty: TypeRef, nullable: Nullability) -> TypeRef {
    match ty.unannotated_mut() {
        TypeRef::Named { nullable: n, .. }
        | TypeRef::TypeVariable { nullable: n, .. }
        | TypeRef::Function { nullable: n, .. } => *n = nullable,
        _ => {}
    }
    ty
}

/// A Kotlin declaration-site variance as the def model's.
pub(super) fn map_kotlin_variance(v: vlie_stubs::KotlinVariance) -> Variance {
    match v {
        vlie_stubs::KotlinVariance::Invariant => Variance::Invariant,
        vlie_stubs::KotlinVariance::In => Variance::Contravariant,
        vlie_stubs::KotlinVariance::Out => Variance::Covariant,
    }
}

pub(super) fn map_stub_kind(
    kind: vlie_stubs::ClassKind,
    kotlin_info: Option<&vlie_stubs::KotlinClassInfo>,
) -> DeclKind {
    if let Some(ki) = kotlin_info {
        if ki.is_value {
            return DeclKind::ValueClass;
        }
        if ki.is_fun {
            return DeclKind::FunInterface;
        }
        return match ki.kind {
            vlie_stubs::KotlinClassKind::Interface => DeclKind::Interface,
            vlie_stubs::KotlinClassKind::AnnotationClass => DeclKind::AnnotationDecl,
            vlie_stubs::KotlinClassKind::EnumClass => DeclKind::Enum,
            vlie_stubs::KotlinClassKind::Object => DeclKind::Object,
            vlie_stubs::KotlinClassKind::CompanionObject => DeclKind::CompanionObject,
            vlie_stubs::KotlinClassKind::EnumEntry => DeclKind::Enum,
            vlie_stubs::KotlinClassKind::Class => DeclKind::Class,
        };
    }
    match kind {
        vlie_stubs::ClassKind::Class => DeclKind::Class,
        vlie_stubs::ClassKind::Interface => DeclKind::Interface,
        vlie_stubs::ClassKind::Enum => DeclKind::Enum,
        vlie_stubs::ClassKind::Annotation => DeclKind::AnnotationDecl,
        vlie_stubs::ClassKind::Object => DeclKind::Object,
    }
}

pub(super) fn map_stub_modality(m: vlie_stubs::Modality) -> Modifiers {
    match m {
        vlie_stubs::Modality::Abstract => Modifiers::ABSTRACT,
        vlie_stubs::Modality::Final => Modifiers::FINAL,
        vlie_stubs::Modality::Sealed => Modifiers::SEALED,
        vlie_stubs::Modality::Open | vlie_stubs::Modality::Concrete => Modifiers::EMPTY,
    }
}

/// Convert the annotation facts a Kotlin binary declares into item-tree facts.
pub(super) fn decoded_annotations(
    annotations: &[vlie_stubs::kotlin_model::KotlinAnnotation],
) -> Box<[Annotation]> {
    use vlie_stubs::kotlin_model::KotlinAnnotationValue as Value;
    annotations
        .iter()
        .map(|annotation| {
            let (package, simple) = annotation
                .class
                .rsplit_once('.')
                .unwrap_or(("", annotation.class.as_str()));
            Annotation {
                name: Name::new(simple),
                qualifier: (!package.is_empty())
                    .then(|| package.split('.').map(Name::new).collect()),
                arguments: annotation
                    .arguments
                    .iter()
                    .map(|(name, value)| crate::AnnotationArgument {
                        name: Some(Name::new(name.as_str())),
                        enum_constant: match value {
                            Value::Enum { entry, .. } => Some(Name::new(entry.as_str())),
                            _ => None,
                        },
                        class_literal: match value {
                            Value::Class {
                                class,
                                array_dimensions: 0,
                            } => Some(class.split('.').map(Name::new).collect()),
                            _ => None,
                        },
                        boolean: match value {
                            Value::Boolean(value) => Some(*value),
                            _ => None,
                        },
                        string_value: match value {
                            Value::String(value) => Some(value.clone()),
                            _ => None,
                        },
                        number: None,
                        elements: None,
                        annotation: None,
                    })
                    .collect(),
                use_site: None,
            }
        })
        .collect()
}

pub(super) fn map_stub_member(ms: &vlie_stubs::MemberStub, member_index: u32) -> MemberDecl {
    use vlie_stubs::MemberKind;
    use vlie_stubs::kotlin_model::{KotlinModifiers as K, KotlinVisibility as V};

    let name = Name::new(ms.name.as_str());
    let visibility = map_stub_visibility(ms.visibility);
    let mut modifiers = map_stub_modality(ms.modality);
    let function = ms.kotlin_info.as_ref().and_then(|info| info.function());
    let property = ms.kotlin_info.as_ref().and_then(|info| info.property());
    let constructor = ms.kotlin_info.as_ref().and_then(|info| info.constructor());
    // The class file of an `open val` doesn't keep a subclass from
    // overriding it, which a smart cast reads.
    if property.is_some_and(|p| p.modality == vlie_stubs::kotlin_model::KotlinModality::Open) {
        modifiers |= Modifiers::OPEN;
    }
    if let Some(flags) = function
        .map(|f| f.modifiers)
        .or_else(|| property.map(|p| p.modifiers))
    {
        for (flag, modifier) in [
            (K::SUSPEND, Modifiers::SUSPEND),
            (K::OPERATOR, Modifiers::OPERATOR),
            (K::INFIX, Modifiers::INFIX),
            (K::INLINE, Modifiers::INLINE),
            (K::TAILREC, Modifiers::TAILREC),
            (K::EXTERNAL, Modifiers::EXTERNAL),
            (K::EXPECT, Modifiers::EXPECT),
        ] {
            if flags.contains(flag) {
                modifiers |= modifier;
            }
        }
    }
    let params = || {
        function
            .map(|f| f.value_parameters.as_slice())
            .or_else(|| constructor.map(|c| c.value_parameters.as_slice()))
            .unwrap_or_default()
            .iter()
            .map(|p| ParamDecl {
                name: Name::new(p.name.as_str()),
                has_default: p.declares_default,
                is_vararg: p.vararg_element_type.is_some(),
            })
            .collect()
    };
    let setter_visibility = property
        .and_then(|p| p.setter.as_ref())
        .map(|a| match a.visibility {
            V::Public => Visibility::Public,
            V::Internal => Visibility::Internal,
            V::Protected => Visibility::Protected,
            V::Private | V::PrivateToThis | V::Local => Visibility::Private,
        });
    let kind = match &ms.kind {
        MemberKind::Method {
            is_static,
            is_default,
            is_vararg,
        } => {
            if *is_static {
                modifiers |= Modifiers::STATIC;
            }
            // `ACC_VARARGS` is a *method* flag on the JVM, where a source
            // declaration marks the trailing parameter instead. Both reach
            // consumers through `Modifiers`, so a caller asking "is this
            // candidate variable-arity" gets one answer for either origin.
            if *is_vararg {
                modifiers |= Modifiers::VARARG;
            }
            MemberDeclKind::Method {
                params: params(),
                receiver_type_index: function.and_then(|f| f.receiver.as_ref()).map(|_| 0),
                is_default: *is_default,
            }
        }
        MemberKind::Constructor { is_vararg } => {
            if *is_vararg {
                modifiers |= Modifiers::VARARG;
            }
            MemberDeclKind::Constructor { params: params() }
        }
        MemberKind::Field {
            is_static,
            is_volatile,
        } => {
            if *is_static {
                modifiers |= Modifiers::STATIC;
            }
            if *is_volatile {
                modifiers |= Modifiers::VOLATILE;
            }
            MemberDeclKind::Field { is_const: false }
        }
        MemberKind::EnumConstant => MemberDeclKind::EnumConstant,
        // A Kotlin property from `@Metadata` reaches the declaration model as
        // a property, as a source property does (REQ-9890). Every property
        // reads, and a `var` writes, whatever the class file names its JVM
        // accessors; those stay members of their own for Java callers.
        MemberKind::Property {
            is_static,
            is_var,
            is_const,
            is_lateinit,
            ..
        } => {
            if *is_static {
                modifiers |= Modifiers::STATIC;
            }
            if *is_const {
                modifiers |= Modifiers::CONST;
            }
            if *is_lateinit {
                modifiers |= Modifiers::LATEINIT;
            }
            MemberDeclKind::Property {
                is_var: *is_var,
                has_custom_getter: property
                    .and_then(|p| p.getter.as_ref())
                    .is_some_and(|a| a.is_not_default),
                has_custom_setter: property
                    .and_then(|p| p.setter.as_ref())
                    .is_some_and(|a| a.is_not_default),
                has_delegate: property.is_some_and(|p| p.modifiers.contains(K::DELEGATED)),
                receiver_type_index: property.and_then(|p| p.receiver.as_ref()).map(|_| 0),
            }
        }
    };
    let member_annotations: Box<[Annotation]> = if let Some(property) = property {
        let mut combined = property.annotations.clone();
        if let Some(getter) = &property.getter {
            for ann in &getter.annotations {
                if !combined.iter().any(|existing| existing.class == ann.class) {
                    combined.push(ann.clone());
                }
            }
        }
        decoded_annotations(&combined)
    } else {
        decoded_annotations(
            function
                .map(|f| f.annotations.as_slice())
                .or_else(|| constructor.map(|c| c.annotations.as_slice()))
                .unwrap_or_default(),
        )
    };
    MemberDecl {
        name,
        kind,
        visibility,
        modifiers,
        annotations: member_annotations,
        member_index,
        source_location: None,
        setter_visibility,
    }
}

/// Whether a Kotlin metadata parameter type can be inlined: non-nullable and
/// a Kotlin function class (`FunctionN` / `SuspendFunctionN`), never a type
/// parameter or non-functional class.
pub(super) fn kotlin_metadata_type_is_inlinable(ty: &vlie_stubs::kotlin_model::KotlinType) -> bool {
    if ty.nullable {
        return false;
    }
    match &ty.classifier {
        vlie_stubs::kotlin_model::KotlinClassifier::Class(name) => {
            let suffix = name
                .strip_prefix("kotlin.Function")
                .or_else(|| name.strip_prefix("kotlin.jvm.functions.Function"))
                .or_else(|| name.strip_prefix("kotlin.coroutines.SuspendFunction"))
                .or_else(|| name.strip_prefix("kotlin/Function"))
                .or_else(|| name.strip_prefix("kotlin/jvm/functions/Function"))
                .or_else(|| name.strip_prefix("kotlin/coroutines/SuspendFunction"));
            suffix.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        }
        vlie_stubs::kotlin_model::KotlinClassifier::TypeParameter { .. } => false,
        vlie_stubs::kotlin_model::KotlinClassifier::TypeAlias(_)
        | vlie_stubs::kotlin_model::KotlinClassifier::Unresolved => true,
    }
}

/// Convert a stub type reference, stamping `nullable` on every named type it
/// contains.
///
/// A `vlie_stubs::TypeRef` carries no nullability of its own: a JVM signature
/// has none, so every reference read from bytecode is a *platform* type. A
/// `.kotlin_builtins` declaration is not bytecode, though — it is a Kotlin
/// declaration, where a type is non-null unless written `T?` — so serving its
/// members as platform types made `"abc".length` a platform `Int!` and fired
/// K46001 on every use. The class's own `nullability_default` decides.
pub(super) fn stub_type_ref_to_def_type_ref_with(
    type_ref: &vlie_stubs::TypeRef,
    nullable: Nullability,
) -> TypeRef {
    match type_ref {
        vlie_stubs::TypeRef::Array { inner, dims } => {
            // `dims` counts the descriptor's leading `[` runs up front (e.g.
            // `[[I` -> dims == 2, inner == `Single("int")`); wrap `inner`'s
            // conversion in that many `TypeRef::Array` layers rather than
            // always one, mirroring `collector/types.rs::java_array_type`'s
            // dims loop for source-declared array types.
            let mut t = stub_type_ref_to_def_type_ref_with(inner, nullable);
            for _ in 0..*dims {
                t = TypeRef::Array {
                    nullable,
                    element: Box::new(t),
                };
            }
            t
        }
        vlie_stubs::TypeRef::Single(name) => named_type_ref(name.as_str(), Box::new([]), nullable),
        vlie_stubs::TypeRef::TypeVariable(name) => TypeRef::TypeVariable {
            name: Name::new(name.as_str()),
            nullable,
        },
        // A generic class-type signature (`List<E>`, `Class<T>`) — unlike a
        // bare `Single`, this carries its own type arguments, which must
        // survive the conversion so a bare type-variable argument (`E`/`T`)
        // downstream can be recognized and substituted from the receiver's
        // or call's actual type argument (see `resolve_type_ref_with_type_params`).
        vlie_stubs::TypeRef::Generic { base, args, outer } => {
            let type_args: Box<[TypeRef]> = args
                .iter()
                .map(|a| match a {
                    vlie_stubs::TypeArg::Type(t) => stub_type_ref_to_def_type_ref_with(t, nullable),
                    vlie_stubs::TypeArg::Wildcard { bound: Some(t) } => TypeRef::Wildcard {
                        bound: Some((
                            WildcardBound::Extends,
                            Box::new(stub_type_ref_to_def_type_ref_with(t, nullable)),
                        )),
                    },
                    vlie_stubs::TypeArg::Wildcard { bound: None } => {
                        TypeRef::Wildcard { bound: None }
                    }
                    vlie_stubs::TypeArg::SuperWildcard { bound } => TypeRef::Wildcard {
                        bound: Some((
                            WildcardBound::Super,
                            Box::new(stub_type_ref_to_def_type_ref_with(bound, nullable)),
                        )),
                    },
                })
                .collect();
            let inner = named_type_ref(base.as_str(), type_args, nullable);
            match outer {
                Some(outer) => {
                    with_enclosing(inner, stub_type_ref_to_def_type_ref_with(outer, nullable))
                }
                None => inner,
            }
        }
    }
}

/// `inner`, an inner class named by its binary name, with the arguments of
/// its enclosing type `outer` on its qualifier, as source writes
/// `Outer<String>.Inner`: `inner`'s qualifier is `outer`'s segments followed
/// by `outer`'s own name, so `outer`'s arguments go on that last segment.
fn with_enclosing(mut inner: TypeRef, outer: TypeRef) -> TypeRef {
    let (
        TypeRef::Named {
            qualifier,
            qualifier_args,
            ..
        },
        TypeRef::Named {
            qualifier: outer_qualifier,
            type_args: outer_args,
            qualifier_args: outer_qualifier_args,
            ..
        },
    ) = (&mut inner, outer)
    else {
        return inner;
    };
    if qualifier.len() != outer_qualifier.len() + 1 {
        return inner;
    }
    let mut per_segment: Vec<Box<[TypeRef]>> = (0..qualifier.len())
        .map(|i| outer_qualifier_args.get(i).cloned().unwrap_or_default())
        .collect();
    per_segment[outer_qualifier.len()] = outer_args;
    if per_segment.iter().any(|a| !a.is_empty()) {
        *qualifier_args = per_segment.into_boxed_slice();
    }
    inner
}

/// Splits a stub-convention type path (`pkg.Outer$Inner`) into `(qualifier, simple_name)`,
/// preserving legal identifier `$` segments via [`binary_class_segments`].
pub(super) fn split_stub_type_path(path: &str) -> (Box<[Name]>, &str) {
    let (pkg, simple) = split_stub_fqn(path);
    // A nested class's binary name keeps its enclosing classes joined by `$`
    // (`Collector$MetricFamilySamples`), unlike a dotted source-level
    // reference (`Collector.MetricFamilySamples`) — pushing the outer
    // segments as additional qualifier segments here lets nested-type lookup
    // resolve to the same canonical `TypeId` as a source-side dotted name.
    let mut segments = binary_class_segments(simple);
    let simple_name = segments.pop().unwrap_or(simple);
    let qualifier: Box<[Name]> = pkg
        .split('.')
        .filter(|s| !s.is_empty())
        .chain(segments)
        .map(Name::new)
        .collect();
    (qualifier, simple_name)
}

pub(super) fn named_type_ref(
    name: &str,
    type_args: Box<[TypeRef]>,
    nullable: Nullability,
) -> TypeRef {
    if let Some(prim) = stub_primitive_name(name) {
        return TypeRef::Primitive(prim);
    }
    let (qualifier, simple_name) = split_stub_type_path(name);
    TypeRef::Named {
        qualifier,
        name: Name::new(simple_name),
        type_args,
        qualifier_args: Box::default(),
        nullable,
    }
}

/// Converts a JVM signature type into the declaration model with platform nullability.
pub fn stub_type_ref_to_def_type_ref(type_ref: &vlie_stubs::TypeRef) -> TypeRef {
    stub_type_ref_to_def_type_ref_with(type_ref, Nullability::Unknown)
}

pub(super) fn stub_type_ref_shadowed(
    ty: &vlie_stubs::TypeRef,
    index: &crate::TypeIndex<'_>,
) -> bool {
    match ty {
        vlie_stubs::TypeRef::Single(fqn) => {
            let (pkg, simple) = split_stub_fqn(fqn);
            let segments = binary_class_segments(simple);
            let outer = segments.first().copied().unwrap_or(simple);
            !index.lookup(pkg, outer).is_empty()
        }
        vlie_stubs::TypeRef::Generic { base, args, outer } => {
            let (pkg, simple) = split_stub_fqn(base);
            let segments = binary_class_segments(simple);
            let outer_name = segments.first().copied().unwrap_or(simple);
            !index.lookup(pkg, outer_name).is_empty()
                || outer
                    .as_deref()
                    .is_some_and(|o| stub_type_ref_shadowed(o, index))
                || args.iter().any(|arg| match arg {
                    vlie_stubs::TypeArg::Type(t)
                    | vlie_stubs::TypeArg::SuperWildcard { bound: t } => {
                        stub_type_ref_shadowed(t, index)
                    }
                    vlie_stubs::TypeArg::Wildcard { bound: Some(t) } => {
                        stub_type_ref_shadowed(t, index)
                    }
                    vlie_stubs::TypeArg::Wildcard { bound: None } => false,
                })
        }
        vlie_stubs::TypeRef::Array { inner, .. } => stub_type_ref_shadowed(inner, index),
        vlie_stubs::TypeRef::TypeVariable(_) => false,
    }
}

pub(super) fn stub_type_is_primitive_or_void(ty: &vlie_stubs::TypeRef) -> bool {
    matches!(
        ty,
        vlie_stubs::TypeRef::Single(s)
            if matches!(
                s.as_str(),
                "boolean"
                    | "byte"
                    | "short"
                    | "int"
                    | "long"
                    | "char"
                    | "float"
                    | "double"
                    | "void"
            )
    )
}

pub(super) fn map_stub_constant(
    ty: &str,
    value: &vlie_stubs::ConstantValue,
) -> Option<vlie_types::constant::Constant> {
    use vlie_stubs::ConstantValue as V;
    use vlie_types::constant::Constant as C;
    Some(match (ty, value) {
        ("boolean", V::Int(0)) => C::Boolean(false),
        ("boolean", V::Int(1)) => C::Boolean(true),
        ("byte", V::Int(v)) => C::Byte(i8::try_from(*v).ok()?),
        ("short", V::Int(v)) => C::Short(i16::try_from(*v).ok()?),
        ("char", V::Int(v)) => C::Char(u16::try_from(*v).ok()?),
        ("int", V::Int(v)) => C::Int(*v),
        ("long", V::Long(v)) => C::Long(*v),
        ("float", V::Float(bits)) => C::Float(f32::from_bits(*bits)),
        ("double", V::Double(bits)) => C::Double(f64::from_bits(*bits)),
        ("java.lang.String", V::String(s)) => C::String(s.clone().into()),
        _ => return None,
    })
}

fn stub_primitive_name(name: &str) -> Option<PrimitiveType> {
    crate::collector::primitive_from_name(name)
}
