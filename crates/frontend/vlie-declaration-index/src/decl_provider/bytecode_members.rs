// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Member-level declaration queries for [`super::bytecode::BytecodeTypeDecl`].

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_salsa::Db;

use vlie_item_tree::item_tree::{Name, Nullability, TypeRef};

use super::bytecode::BytecodeTypeDecl;
use super::kotlin_api::{self, KotlinApiAvailability};
use super::{
    DeclKind, DeclProvider, InlineParamKind, JavaMemberNullabilityInfo,
    SYNTHETIC_ENUM_ENTRIES_INDEX, TypeParamDecl,
};
use vlie_declaration_types::bytecode_mapping::{
    kotlin_metadata_type_is_inlinable, map_stub_constant, stated_nullability,
    stub_type_is_primitive_or_void, stub_type_ref_to_def_type_ref,
    stub_type_ref_to_def_type_ref_with, with_top_level_nullability,
};
use vlie_declaration_types::types::synthetic_enum_entries_type_ref;

impl BytecodeTypeDecl {
    pub(super) fn member_param_count_impl(&self, member_index: u32) -> Option<usize> {
        Some(
            self.stub
                .members
                .get(member_index as usize)?
                .signature
                .param_types
                .len(),
        )
    }

    pub(super) fn member_declares_type_params_impl(&self, member_index: u32) -> bool {
        self.stub
            .members
            .get(member_index as usize)
            .is_some_and(|member| {
                !member.signature.type_params.is_empty()
                    || match member.kotlin_info.as_ref() {
                        Some(vlie_binary_declarations::KotlinMemberInfo::Function(f)) => {
                            !f.type_parameters.is_empty()
                        }
                        Some(vlie_binary_declarations::KotlinMemberInfo::Property(p)) => {
                            !p.type_parameters.is_empty()
                        }
                        _ => false,
                    }
            })
    }

    pub(super) fn member_kotlin_api_availability_impl(
        &self,
        member_index: u32,
    ) -> KotlinApiAvailability {
        use vlie_binary_declarations::kotlin_model::KotlinMemberInfo;
        let Some(info) = self
            .stub
            .members
            .get(member_index as usize)
            .and_then(|m| m.kotlin_info.as_ref())
        else {
            return KotlinApiAvailability::ALWAYS;
        };
        match info {
            KotlinMemberInfo::Function(f) => {
                kotlin_api::binary_api_availability(&f.annotations, f.hidden_api_since)
            }
            KotlinMemberInfo::Constructor(c) => {
                kotlin_api::binary_api_availability(&c.annotations, c.hidden_api_since)
            }
            KotlinMemberInfo::Property(p) => kotlin_api::binary_property_api_availability(p),
            KotlinMemberInfo::PropertyPart { .. } | KotlinMemberInfo::DefaultBridge { .. } => {
                KotlinApiAvailability::ALWAYS
            }
        }
    }

    /// The type's own nullability is the one the member states — from its
    /// Kotlin metadata or a nullability annotation — and the class default
    /// otherwise.
    pub(super) fn member_type_ref_impl(&self, db: &dyn Db, member_index: u32) -> Option<TypeRef> {
        if member_index == SYNTHETIC_ENUM_ENTRIES_INDEX {
            if self.kind(db) == DeclKind::Enum && self.stub.kotlin_info.is_none() {
                return Some(synthetic_enum_entries_type_ref(&self.canonical_fqn(db)));
            }
            return None;
        }
        let member = self.stub.members.get(member_index as usize)?;
        if matches!(
            member.kind,
            vlie_binary_declarations::MemberKind::EnumConstant
        ) {
            // An enum constant is an instance of the declaring enum in
            // both source languages, including constants read from metadata.
            return Some(stub_type_ref_to_def_type_ref_with(
                &vlie_binary_declarations::TypeRef::simple(self.stub.fqn.clone()),
                Nullability::NotNull,
            ));
        }
        let stub_type_ref = member.signature.return_type.as_ref()?;
        let ty = stub_type_ref_to_def_type_ref_with(stub_type_ref, self.default_nullability(db));
        Some(
            match stated_nullability(member.nullability, &member.type_annotations) {
                Some(n) => with_top_level_nullability(ty, n),
                None => ty,
            },
        )
    }

    /// The value has to match the field's type as javac's class reader
    /// checks it: an `Int` for `boolean`, `byte`, `short`, `char` and `int`,
    /// in that type's range, a `Long`, `Float` or `Double` for its own type,
    /// and a string for `String`. A mismatch, which javac rejects as a bad
    /// class file, gives no constant.
    pub(super) fn member_constant_impl(
        &self,
        member_index: u32,
    ) -> Option<vlie_type_model::constant::Constant> {
        let member = self.stub.members.get(member_index as usize)?;
        if !matches!(
            member.kind,
            vlie_binary_declarations::MemberKind::Field { .. }
        ) {
            return None;
        }
        let (_, value) = self
            .stub
            .field_constants
            .iter()
            .find(|(name, _)| *name == member.name)?;
        let vlie_binary_declarations::TypeRef::Single(ty) =
            member.signature.return_type.as_ref()?
        else {
            return None;
        };
        map_stub_constant(ty.as_str(), value)
    }

    pub(super) fn member_throws_impl(&self, member_index: u32) -> Option<Box<[TypeRef]>> {
        let member = self.stub.members.get(member_index as usize)?;
        Some(
            member
                .signature
                .throws
                .iter()
                .map(stub_type_ref_to_def_type_ref)
                .collect(),
        )
    }

    pub(super) fn java_member_nullability_info_impl(
        &self,
        db: &dyn Db,
        member_index: u32,
    ) -> Option<JavaMemberNullabilityInfo> {
        if self.stub.kotlin_info.is_some() {
            return None;
        }
        let member = self.stub.members.get(member_index as usize)?;
        if matches!(
            member.kind,
            vlie_binary_declarations::MemberKind::EnumConstant
        ) {
            return None;
        }
        Some(JavaMemberNullabilityInfo {
            scopes: self.nullability_scopes(db),
            member: member.type_annotations.clone(),
            params: member.param_type_annotations.clone(),
            return_is_primitive: member
                .signature
                .return_type
                .as_ref()
                .is_some_and(stub_type_is_primitive_or_void),
            params_are_primitive: member
                .signature
                .param_types
                .iter()
                .map(stub_type_is_primitive_or_void)
                .collect(),
        })
    }

    pub(super) fn member_param_names_impl(&self, member_index: u32) -> &[Option<SmolStr>] {
        self.stub
            .members
            .get(member_index as usize)
            .map_or(&[], |member| &member.signature.param_names)
    }

    pub(super) fn member_param_type_refs_impl(
        &self,
        db: &dyn Db,
        member_index: u32,
    ) -> Box<[TypeRef]> {
        let Some(member) = self.stub.members.get(member_index as usize) else {
            return Box::new([]);
        };
        let nullable = self.default_nullability(db);
        member
            .signature
            .param_types
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let ty = stub_type_ref_to_def_type_ref_with(t, nullable);
                match stated_nullability(
                    member.param_nullability.get(i).copied().unwrap_or_default(),
                    member
                        .param_type_annotations
                        .get(i)
                        .map_or(&[][..], Vec::as_slice),
                ) {
                    Some(n) => with_top_level_nullability(ty, n),
                    None => ty,
                }
            })
            .collect()
    }

    pub(super) fn member_generic_signature_impl(
        &self,
        member_index: u32,
    ) -> Option<Box<[TypeParamDecl]>> {
        let member = self.stub.members.get(member_index as usize)?;
        if member.signature.type_params.is_empty() {
            return None;
        }
        let type_params: Box<[TypeParamDecl]> = member
            .signature
            .type_params
            .iter()
            .map(|tp| TypeParamDecl {
                name: Name::new(tp.name.as_str()),
                bounds: tp
                    .bounds
                    .iter()
                    .map(stub_type_ref_to_def_type_ref)
                    .collect(),
                variance: vlie_item_tree::item_tree::Variance::Invariant,
                is_reified: false,
                is_only_input_types: false,
            })
            .collect();
        Some(type_params)
    }

    pub(super) fn member_is_kotlin_property_impl(&self, member_index: u32) -> bool {
        use vlie_binary_declarations::MemberKind;
        if self.stub.kotlin_info.is_none() {
            return false;
        }
        let Some(m) = self.stub.members.get(member_index as usize) else {
            return false;
        };
        match &m.kind {
            // A property decoded from `@Metadata` (REQ-9890).
            MemberKind::Property { .. } => true,
            // A field is a Kotlin property's when a decoded property names it
            // as its backing field, which is how by-name resolution reaching
            // the class file's own field learns it belongs to a property.
            MemberKind::Field { .. } => self.stub.members.iter().any(|other| {
                matches!(
                    &other.kind,
                    MemberKind::Property { backing_field: Some(field), .. } if *field == m.name
                )
            }),
            _ => false,
        }
    }

    pub(super) fn member_is_kotlin_synthetic_or_property_part_impl(
        &self,
        member_index: u32,
    ) -> bool {
        let Some(m) = self.stub.members.get(member_index as usize) else {
            return false;
        };
        match m.kotlin_info.as_ref() {
            Some(vlie_binary_declarations::KotlinMemberInfo::PropertyPart { .. }) => true,
            Some(vlie_binary_declarations::KotlinMemberInfo::Function(f)) => {
                f.member_kind
                    == vlie_binary_declarations::kotlin_model::KotlinMemberKind::Synthesized
            }
            _ => false,
        }
    }

    pub(super) fn member_kotlin_param_shape_impl(
        &self,
        member_index: u32,
    ) -> Option<(bool, usize)> {
        let func = self
            .stub
            .members
            .get(member_index as usize)?
            .kotlin_info
            .as_ref()?
            .function()?;
        Some((func.receiver.is_some(), func.value_parameters.len()))
    }

    pub(super) fn member_kotlin_value_params_impl(
        &self,
        member_index: u32,
    ) -> Option<Vec<vlie_binary_declarations::KotlinValueParam>> {
        let info = self
            .stub
            .members
            .get(member_index as usize)?
            .kotlin_info
            .as_ref()?;
        let parameters = match info {
            vlie_binary_declarations::kotlin_model::KotlinMemberInfo::Function(function) => {
                &function.value_parameters
            }
            vlie_binary_declarations::kotlin_model::KotlinMemberInfo::Constructor(constructor) => {
                &constructor.value_parameters
            }
            _ => return None,
        };
        Some(
            parameters
                .iter()
                .map(|param| vlie_binary_declarations::KotlinValueParam {
                    name: param.name.clone(),
                    has_default: param.declares_default,
                    is_vararg: param.vararg_element_type.is_some(),
                })
                .collect(),
        )
    }

    pub(super) fn member_contract_impl(
        &self,
        member_index: u32,
    ) -> Arc<[vlie_declaration_types::ContractEffect]> {
        let Some(contract) = self
            .stub
            .members
            .get(member_index as usize)
            .and_then(|m| m.kotlin_info.as_ref())
            .and_then(|info| match info {
                vlie_binary_declarations::kotlin_model::KotlinMemberInfo::Function(function) => {
                    function.contract.as_ref()
                }
                vlie_binary_declarations::kotlin_model::KotlinMemberInfo::Property(property) => {
                    property.getter_contract.as_ref()
                }
                _ => None,
            })
        else {
            return Arc::from([]);
        };
        vlie_declaration_types::contracts::from_kotlin_contract(contract)
    }

    pub(super) fn member_inline_param_kind_impl(
        &self,
        member_index: u32,
        param_index: usize,
    ) -> Option<InlineParamKind> {
        let func = self
            .stub
            .members
            .get(member_index as usize)?
            .kotlin_info
            .as_ref()?
            .function()?;
        if !func
            .modifiers
            .contains(vlie_binary_declarations::KotlinModifiers::INLINE)
        {
            return Some(InlineParamKind::NonInline);
        }
        let param = func.value_parameters.get(param_index)?;
        Some(if param.noinline {
            InlineParamKind::Noinline
        } else if !kotlin_metadata_type_is_inlinable(&param.ty) {
            InlineParamKind::NonInline
        } else if param.crossinline {
            InlineParamKind::Crossinline
        } else {
            InlineParamKind::Inline
        })
    }
}
