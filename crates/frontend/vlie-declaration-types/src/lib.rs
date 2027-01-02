// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Owned declaration type and member records, contracts, and pure type
//! projections.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Each row of the mapped type table holds from Kotlin to the JVM and back, on a JVM platform only. | pure data structure or algorithm | REQ-2156 | `tests/crates/vlie-declaration-tests/tests/it/declaration_types_api/mapped_types.rs::every_row_of_the_mapped_type_table_holds_in_both_directions` |
//! | A Kotlin type and a JVM class are one type for their own pair of names and for no other pair. | pure data structure or algorithm | REQ-2151 | `tests/crates/vlie-declaration-tests/tests/it/declaration_types_api/mapped_types.rs::one_type_has_exactly_its_own_kotlin_and_jvm_names` |
//! | A mapped Kotlin type shows the Java members kotlinc resolves and hides the others. | pure data structure or algorithm | REQ-6910 | `tests/crates/vlie-declaration-tests/tests/it/declaration_types_api/mapped_types.rs::a_mapped_type_shows_the_java_members_kotlinc_resolves` |
//! | A `$` in a binary name separates classes only between two names. | bytecode decoding | REQ-9890 | `tests/crates/vlie-declaration-tests/tests/it/declaration_types_api/bytecode_mapping.rs::a_dollar_nests_only_between_two_names` |
//! | A stated nullability changes the outermost type alone, an array's own included. | bytecode decoding | REQ-3101 | `tests/crates/vlie-declaration-tests/tests/it/declaration_types_api/bytecode_mapping.rs::a_stated_nullability_changes_the_outermost_type_alone` |
//! | A field constant out of the range of its field's type is dropped. | bytecode decoding | — | `tests/crates/vlie-declaration-tests/tests/it/declaration_types_api/bytecode_mapping.rs::a_field_constant_has_to_fit_the_type_of_its_field` |
//! | Kotlin metadata, when a class has it, decides its declaration kind. | bytecode decoding | REQ-9890 | `tests/crates/vlie-declaration-tests/tests/it/declaration_types_api/bytecode_mapping.rs::the_kind_of_a_class_comes_from_its_metadata_first` |
//! | The type arguments of an enclosing class stay on the segment of that class. | bytecode decoding | REQ-3011 | `tests/crates/vlie-declaration-tests/tests/it/declaration_types_api/kotlin_types.rs::the_arguments_of_enclosing_classes_stand_on_their_own_segments` |
//! | A contract effect that can't be read is dropped without its neighbors. | bytecode decoding | REQ-2257 | `tests/crates/vlie-declaration-tests/tests/it/declaration_types_api/contracts.rs::a_malformed_effect_is_dropped_alone` |
//! | A contract condition nests at most 64 levels. | bytecode decoding | REQ-2257 | `tests/crates/vlie-declaration-tests/tests/it/declaration_types_api/contracts.rs::a_formula_nests_at_most_64_levels` |
//! | A walk of nested classes needs no stack per level. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-declaration-tests/tests/it/declaration_types_api/item_nav.rs::a_walk_of_deeply_nested_classes_needs_no_stack_per_level` |
//! | A property of an object belongs to the instance scope, static field or not. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-tests/tests/it/declaration_types_api/types.rs::a_scope_takes_value_members_by_whether_they_are_static` |
//! | Kotlin annotation imports preserve first binding and star-package order, reading each import once. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-tests/tests/it/declaration_types_api/kotlin_annotations.rs::annotation_imports_are_read_once_and_keep_first_bindings` |

pub mod bytecode_mapping;
pub mod contracts;
pub mod item_nav;
pub mod kotlin_annotations;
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
