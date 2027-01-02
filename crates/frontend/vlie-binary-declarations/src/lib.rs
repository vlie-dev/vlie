// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Owned JVM and Kotlin binary declaration records and type models.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Visibility ordering stays widest-to-narrowest and preserves Kotlin `internal` apart from package-private. | pure data structure or algorithm | REQ-3102 | `tests/crates/vlie-binary-library-tests/tests/it/binary_class_model.rs::visibility_from_kotlin_and_ordering_preserve_internal` |
//! | `TypeRef::inner` preserves enclosing generic types separately and collapses bare inner types without arguments. | pure data structure or algorithm | REQ-8663 | `tests/crates/vlie-binary-library-tests/tests/it/binary_class_model.rs::type_ref_constructors_preserve_inner_and_generic_shapes` |
//! | `ClassStub::rejected_at` judges class versions by the compiling JDK, enforces unreadable stubs, and rejects invalid UTF-8 at Java 22+. | bytecode decoding | REQ-6040 | `tests/crates/vlie-binary-library-tests/tests/it/binary_class_model.rs::rejected_at_combines_version_unreadable_and_utf8_rules` |
//! | `ClassStub::null_marking` gives `@NullUnmarked` precedence over `@NullMarked` and recognizes legacy JSpecify spellings. | pure data structure or algorithm | REQ-3101 | `tests/crates/vlie-binary-library-tests/tests/it/binary_class_model.rs::null_marking_honors_jspecify_scope_precedence` |
//! | `ClassStub::parse_failed` distinguishes parse failures from rejected declarations, and ambiguous Kotlin member lookup uses sorted indices. | pure data structure or algorithm | REQ-6040 | `tests/crates/vlie-binary-library-tests/tests/it/binary_class_model.rs::unreadable_class_and_ambiguous_member_predicates` |
//! | `is_signature_polymorphic` matches javac 25's exact owner, `native`, and `Object[]` rule. | pure data structure or algorithm | — | `tests/crates/vlie-binary-library-tests/tests/it/binary_class_model.rs::signature_polymorphic_predicate_matches_javac_rule` |
//! | `ClassStub` with member ownership, nested generics, annotations, and read notes round-trips through `rkyv` and `serde`. | pure data structure or algorithm | REQ-3526 | `tests/crates/vlie-binary-library-tests/tests/it/binary_class_model.rs::class_stub_round_trips_through_rkyv_and_serde` |
//! | `KotlinType::is_function_type` requires canonical decimal arity matching `arity + 1` arguments. | pure data structure or algorithm | REQ-3102 | `tests/crates/vlie-binary-library-tests/tests/it/binary_kotlin_model.rs::is_function_type_validates_canonical_arity_and_argument_count` |
//! | `KotlinType::function_arguments` unwraps trailing `Continuation<T>` only on lowered `suspend` `kotlin.FunctionN` types with a single continuation argument. | pure data structure or algorithm | REQ-3102 | `tests/crates/vlie-binary-library-tests/tests/it/binary_kotlin_model.rs::function_arguments_unwraps_suspend_continuation_only_when_well_formed` |
//! | `KotlinType` classifier, annotation, extension-function, and raw-class-id accessors reflect all classifier variants. | pure data structure or algorithm | REQ-3102 | `tests/crates/vlie-binary-library-tests/tests/it/binary_kotlin_model.rs::kotlin_type_accessors_cover_all_classifiers_and_annotations` |
//! | `KotlinModifiers` bit flags compose independently and `KotlinProperty::is_var` tracks the `VAR` bit. | pure data structure or algorithm | REQ-9890 | `tests/crates/vlie-binary-library-tests/tests/it/binary_kotlin_model.rs::kotlin_modifiers_flags_are_independent_and_is_var_tracks_var_bit` |
//! | `KotlinMemberInfo` accessors extract only their matching variant and the full Kotlin model round-trips through `rkyv` and `serde`. | pure data structure or algorithm | REQ-3526 | `tests/crates/vlie-binary-library-tests/tests/it/binary_kotlin_model.rs::kotlin_model_round_trips_through_rkyv_and_serde` |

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
