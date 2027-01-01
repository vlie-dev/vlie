// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Owned declaration type and member records, contracts, and pure type
//! projections.

#[cfg(test)]
use vlie_test_support as _;

pub mod bytecode_mapping;
pub mod contracts;
pub mod item_nav;
pub mod kotlin_types;
pub mod mapped_types;
pub mod types;

pub use bytecode_mapping::stub_type_ref_to_def_type_ref;
pub use contracts::{ContractCond, ContractEffect, ContractParam, ContractReturn};
pub use kotlin_types::{
    KotlinDeclaration, KotlinMemberDeclaration, declared as kotlin_metadata_type_ref,
    decode_function_type_parts, decode_raw_class_id,
};
pub use mapped_types::{
    is_kotlin_mapped_type, is_serializable_builtin, jvm_mapped_name, mapped_java_super_signature,
    same_mapped_type, shown_java_members,
};
pub use types::{
    CompanionFact, DeclKind, FieldScope, InlineParamKind, ItemLoc, JavaMemberNullabilityInfo,
    JavaNullabilityScopes, MemberDecl, MemberDeclKind, ParamDecl, SYNTHETIC_ENUM_ENTRIES_INDEX,
    SourceLocation, SupertypeTypeArg, TypeAliasLoc, TypeParamDecl, inline_param, inline_param_kind,
};
