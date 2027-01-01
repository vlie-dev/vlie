// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Owned JVM and Kotlin binary declaration records and type models.

#[cfg(test)]
use vlie_test_support as _;

pub mod class_stub;
pub mod kotlin_model;

pub use class_stub::{
    AnnotationEnumConstant, ArrayParamElement, ClassKind, ClassStub, ConstantValue, Deprecation,
    FqName, InvocationKind, JavaTypeAnnotation, KotlinClassInfo, KotlinClassKind, KotlinValueParam,
    MemberKind, MemberNullability, MemberSignature, MemberStub, Modality, Nullability, PreviewApi,
    ProcessorSupport, ReadNotes, RequiresIdentity, TypeArg, TypeParam, TypeRef, UnreadableClass,
    Visibility, is_signature_polymorphic,
};
pub use kotlin_model::{
    KotlinClassifier, KotlinEffectKind, KotlinInvocationKind, KotlinMemberInfo, KotlinModifiers,
    KotlinPropertyRole, KotlinType, KotlinTypeAlias, KotlinTypeParameter, KotlinTypeProjection,
    KotlinVariance, KotlinVisibility,
};
