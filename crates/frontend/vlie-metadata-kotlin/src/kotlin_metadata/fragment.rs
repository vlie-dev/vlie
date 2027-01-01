// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Metadata-only stub member construction for `.kotlin_builtins`, klib
//! fragments, and `@InlineOnly` functions without a class-file method.

use smol_str::SmolStr;

use vlie_binary_declarations::class_stub::{MemberKind, MemberSignature, MemberStub, Modality};
use vlie_binary_declarations::kotlin_model::{
    KotlinConstructor, KotlinFunction, KotlinMemberInfo, KotlinModifiers, KotlinProperty,
    KotlinType,
};

use super::reconcile::{is_hidden_deprecated, stub_modality, type_nullability};

/// A member typed from a Kotlin function's metadata alone: its parameters
/// are its extension receiver, then its value parameters, each with the
/// nullability its Kotlin type states.
pub(super) fn metadata_function_member(func: KotlinFunction, is_static: bool) -> MemberStub {
    let params: Vec<&KotlinType> = func
        .receiver
        .iter()
        .chain(func.value_parameters.iter().map(|p| &p.ty))
        .collect();
    MemberStub {
        name: func.name.clone(),
        kind: MemberKind::Method {
            is_static,
            is_default: false,
            is_vararg: func
                .value_parameters
                .last()
                .is_some_and(|p| p.vararg_element_type.is_some()),
        },
        visibility: vlie_binary_declarations::class_stub::Visibility::from_kotlin(func.visibility),
        modality: stub_modality(func.modality),
        signature: MemberSignature {
            type_params: crate::kotlin_builtins::erased_type_params(&func.type_parameters),
            param_types: params
                .iter()
                .map(|t| crate::kotlin_builtins::erased_type_ref(t))
                .collect(),
            param_names: func
                .receiver
                .iter()
                .map(|_| None)
                .chain(func.value_parameters.iter().map(|p| Some(p.name.clone())))
                .collect(),
            return_type: Some(crate::kotlin_builtins::erased_type_ref(&func.return_type)),
            throws: Vec::new(),
        },
        nullability: type_nullability(&func.return_type),
        param_nullability: params.iter().map(|t| type_nullability(t)).collect(),
        kotlin_info: Some(KotlinMemberInfo::Function(Box::new(func))),
        ..MemberStub::default()
    }
}

/// The members a fragment declaration with no class file — a
/// `.kotlin_builtins` or klib class or package — has: one per function,
/// constructor and property visible to source callers, typed from Kotlin
/// metadata alone. Hidden-deprecated declarations provide no candidates.
pub(crate) fn fragment_members(
    functions: Vec<KotlinFunction>,
    properties: Vec<KotlinProperty>,
    constructors: Vec<KotlinConstructor>,
    is_static: bool,
) -> Vec<MemberStub> {
    let mut members = Vec::new();
    for ctor in constructors
        .into_iter()
        .filter(|ctor| !is_hidden_deprecated(&ctor.annotations))
    {
        members.push(MemberStub {
            name: SmolStr::new("<init>"),
            kind: MemberKind::Constructor {
                is_vararg: ctor
                    .value_parameters
                    .last()
                    .is_some_and(|p| p.vararg_element_type.is_some()),
            },
            visibility: vlie_binary_declarations::class_stub::Visibility::from_kotlin(
                ctor.visibility,
            ),
            modality: Modality::Final,
            signature: MemberSignature {
                param_types: ctor
                    .value_parameters
                    .iter()
                    .map(|p| crate::kotlin_builtins::erased_type_ref(&p.ty))
                    .collect(),
                ..MemberSignature::default()
            },
            kotlin_info: Some(KotlinMemberInfo::Constructor(Box::new(ctor))),
            ..MemberStub::default()
        });
    }
    for func in functions
        .into_iter()
        .filter(|func| !is_hidden_deprecated(&func.annotations))
    {
        members.push(metadata_function_member(func, is_static));
    }
    for prop in properties
        .into_iter()
        .filter(|prop| !is_hidden_deprecated(&prop.annotations))
    {
        members.push(MemberStub {
            name: prop.name.clone(),
            kind: MemberKind::Property {
                is_static,
                is_var: prop.is_var(),
                is_const: prop.modifiers.contains(KotlinModifiers::CONST),
                is_lateinit: prop.modifiers.contains(KotlinModifiers::LATEINIT),
                getter: None,
                setter: None,
                backing_field: None,
            },
            visibility: vlie_binary_declarations::class_stub::Visibility::from_kotlin(
                prop.visibility,
            ),
            modality: stub_modality(prop.modality),
            signature: MemberSignature {
                return_type: Some(crate::kotlin_builtins::erased_type_ref(&prop.return_type)),
                ..MemberSignature::default()
            },
            nullability: type_nullability(&prop.return_type),
            kotlin_info: Some(KotlinMemberInfo::Property(Box::new(prop))),
            ..MemberStub::default()
        });
    }
    members
}
