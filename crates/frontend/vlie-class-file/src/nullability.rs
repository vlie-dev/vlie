// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The annotations of a class file that state a nullability or mutability.
//!
//! A stub keeps every annotation of a type that some Kotlin compilation may
//! read, on the declaration and as a type-use annotation of the type itself,
//! and the names of those that give a class, package or module a default.
//! Which of them count, and what they come to together, depends on the
//! compiler and the options of the compilation that reads the class, so
//! [`vlie_core::JavaNullabilitySettings`] decides it there.

use cafebabe::attributes::{
    Annotation, AnnotationElementValue, AttributeData, AttributeInfo, TypeAnnotation,
    TypeAnnotationTarget, TypeAnnotationTargetPathKind,
};
use smol_str::SmolStr;
use vlie_core::{JavaNullabilitySettings, JavaNullness, JavaQualifier, JavaTypePosition};

use vlie_binary_declarations::class_stub::{JavaTypeAnnotation, MemberNullability};

/// The dotted name of the class that `descriptor` names.
fn descriptor_to_fqn(descriptor: &str) -> SmolStr {
    let name = descriptor
        .strip_prefix('L')
        .and_then(|name| name.strip_suffix(';'))
        .unwrap_or(descriptor);
    SmolStr::new(name.replace('/', "."))
}

/// Add `annotation` to those of one type when it states something about it.
/// A type-use annotation that is a declaration annotation too is in the
/// class file twice, and counts once.
fn push_annotation(annotations: &mut Vec<JavaTypeAnnotation>, annotation: &Annotation<'_>) {
    let fqn = descriptor_to_fqn(&annotation.type_descriptor.to_string());
    let when = annotation
        .elements
        .iter()
        .find_map(|element| match &element.value {
            AnnotationElementValue::EnumConstant { const_name, .. }
                if element.name == "when" && fqn == "javax.annotation.Nonnull" =>
            {
                Some(SmolStr::new(const_name.as_ref()))
            }
            _ => None,
        });
    if vlie_core::java_nullness_annotation(&fqn, when.as_deref()).is_none()
        && !vlie_core::is_mutability_annotation_fqn(&fqn)
    {
        return;
    }
    let annotation = JavaTypeAnnotation { fqn, when };
    if !annotations.contains(&annotation) {
        annotations.push(annotation);
    }
}

/// The nullability `annotations` give a type for a reader without options of
/// its own, as the newest Kotlin compiler reads them by default.
pub fn default_nullability(annotations: &[JavaTypeAnnotation]) -> MemberNullability {
    member_nullability(agreed_nullness(
        &JavaNullabilitySettings::default(),
        annotations,
    ))
}

/// What `annotations` come to under `settings`, or `None` when they leave the
/// type to its scope: none of them states a nullability, or two contradict
/// each other.
fn agreed_nullness(
    settings: &JavaNullabilitySettings,
    annotations: &[JavaTypeAnnotation],
) -> Option<JavaNullness> {
    JavaQualifier::agreed(
        annotations
            .iter()
            .filter_map(|a| settings.nullness_of(&a.fqn, a.when.as_deref())),
    )
    .map(|qualifier| qualifier.value)
}

/// Whether `annotations` say that a type stays a platform type whatever its
/// scope's default is, for a reader without options of its own.
/// [`MemberNullability::Unknown`] alone doesn't tell this from annotations
/// that state nothing.
pub fn is_explicitly_unspecified(annotations: &[JavaTypeAnnotation]) -> bool {
    agreed_nullness(&JavaNullabilitySettings::default(), annotations)
        == Some(JavaNullness::Unspecified)
}

fn member_nullability(nullness: Option<JavaNullness>) -> MemberNullability {
    match nullness {
        Some(JavaNullness::NonNull) => MemberNullability::NonNull,
        Some(JavaNullness::Nullable) => MemberNullability::Nullable,
        Some(JavaNullness::Unspecified) | None => MemberNullability::Unknown,
    }
}

/// The type-use annotations in `attributes`, whichever attribute has them.
fn type_annotations<'a, 'b>(
    attributes: &'b [AttributeInfo<'a>],
) -> impl Iterator<Item = &'b TypeAnnotation<'a>> {
    attributes.iter().flat_map(|attr| match &attr.data {
        AttributeData::RuntimeVisibleTypeAnnotations(annotations)
        | AttributeData::RuntimeInvisibleTypeAnnotations(annotations) => annotations.as_slice(),
        _ => &[],
    })
}

/// Whether the declaration annotation `annotation` is about the element of
/// the declaration's array: javac then writes it among the annotations of the
/// type too, `on_type`, at the element (JLS 9.7.4).
fn is_of_the_element<'a: 'b, 'b>(
    annotation: &Annotation<'a>,
    mut on_type: impl Iterator<Item = &'b TypeAnnotation<'a>>,
) -> bool {
    use TypeAnnotationTargetPathKind::{DeeperArray, DeeperNested};
    on_type.any(|a| {
        let mut path = a.target_path.iter().map(|entry| &entry.path_kind);
        matches!(path.next(), Some(DeeperArray))
            && path.all(|kind| matches!(kind, DeeperArray | DeeperNested))
            && a.annotation.type_descriptor == annotation.type_descriptor
    })
}

/// The annotations of a field's or method's type: those of the declaration,
/// then the type-use annotations of the field type or return type itself.
/// `kotlinc` weighs them in this order, whatever order the attributes have.
pub(crate) fn declared_annotations(attributes: &[AttributeInfo<'_>]) -> Vec<JavaTypeAnnotation> {
    let on_type = || {
        type_annotations(attributes)
            .filter(|a| matches!(a.target_type, TypeAnnotationTarget::Empty))
    };
    let mut found = Vec::new();
    for attr in attributes {
        if let AttributeData::RuntimeVisibleAnnotations(annotations)
        | AttributeData::RuntimeInvisibleAnnotations(annotations) = &attr.data
        {
            for a in annotations {
                if !is_of_the_element(a, on_type()) {
                    push_annotation(&mut found, a);
                }
            }
        }
    }
    for a in on_type().filter(|a| a.target_path.is_empty()) {
        push_annotation(&mut found, &a.annotation);
    }
    found
}

/// Per parameter of a method with `arity` parameters, the annotations of its
/// type in the order of [`declared_annotations`]; empty when no parameter has
/// one.
pub fn parameter_annotations(
    attributes: &[AttributeInfo<'_>],
    arity: usize,
    slots: impl Fn(usize) -> Vec<Option<usize>>,
) -> Vec<Vec<JavaTypeAnnotation>> {
    let on_type = |slot: usize| {
        type_annotations(attributes).filter(move |a| {
            matches!(a.target_type, TypeAnnotationTarget::FormalParameter { index }
                if usize::from(index) == slot)
        })
    };
    let mut found: Vec<Vec<JavaTypeAnnotation>> = vec![Vec::new(); arity];
    for attr in attributes {
        if let AttributeData::RuntimeVisibleParameterAnnotations(params)
        | AttributeData::RuntimeInvisibleParameterAnnotations(params) = &attr.data
        {
            for (entry, target) in params.iter().zip(slots(params.len())) {
                let Some((index, slot)) =
                    target.and_then(|index| Some((index, found.get_mut(index)?)))
                else {
                    continue;
                };
                for a in &entry.annotations {
                    if !is_of_the_element(a, on_type(index)) {
                        push_annotation(slot, a);
                    }
                }
            }
        }
    }
    for (index, slot) in found.iter_mut().enumerate() {
        for a in on_type(index).filter(|a| a.target_path.is_empty()) {
            push_annotation(slot, &a.annotation);
        }
    }
    if found.iter().all(Vec::is_empty) {
        found.clear();
    }
    found
}

/// [`default_nullability`] of each parameter in `annotations`, where one that
/// they leave to its scope takes the class's own parameter default. Empty
/// when no parameter of the `arity` has any.
pub fn default_parameter_nullability(
    annotations: &[Vec<JavaTypeAnnotation>],
    arity: usize,
    scope: &[SmolStr],
) -> Vec<MemberNullability> {
    let settings = JavaNullabilitySettings::default();
    let mut defaults = vlie_core::JavaScopeDefaults::default();
    defaults.enter(
        &settings,
        scope
            .iter()
            .filter_map(|fqn| settings.scope_default_of(fqn)),
    );
    let default = defaults
        .get(JavaTypePosition::Parameter)
        // `ClassStub::nullability_default` holds JSpecify's.
        .filter(|default| !default.keeps_type_variables)
        .map(|default| default.nullness.value);
    let found: Vec<_> = (0..arity)
        .map(|i| {
            let stated = annotations
                .get(i)
                .and_then(|annotations| agreed_nullness(&settings, annotations));
            member_nullability(stated.or(default))
        })
        .collect();
    if found.iter().all(|n| *n == MemberNullability::Unknown) {
        return Vec::new();
    }
    found
}

/// The names of a class's own annotations that give the types in it a default
/// nullability, in the order the class file has them.
pub(crate) fn scope_annotations(attributes: &[AttributeInfo<'_>]) -> Vec<SmolStr> {
    let mut found = Vec::new();
    for attr in attributes {
        if let AttributeData::RuntimeVisibleAnnotations(annotations)
        | AttributeData::RuntimeInvisibleAnnotations(annotations) = &attr.data
        {
            for a in annotations {
                let fqn = descriptor_to_fqn(&a.type_descriptor.to_string());
                if vlie_core::is_java_scope_default_fqn(&fqn) && !found.contains(&fqn) {
                    found.push(fqn);
                }
            }
        }
    }
    found
}
