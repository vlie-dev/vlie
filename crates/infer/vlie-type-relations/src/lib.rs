// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Subtype, cast, member, and SAM relations.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | The written-type relation port honors nullability and generic arguments. | port contract or isolated crate boundary | — | `tests/crates/vlie-name-resolution-tests/tests/it/constant_kotlin_bodies.rs::context_arguments_keep_nullability_and_generic_types` |

/// Castability and pattern-matching type conversions.
pub mod castability;
/// Functional interface (SAM) classification.
pub mod functional;
/// Kotlin inline call-argument classification.
pub mod inline_argument;
/// Member parameter types, erasures, throws clauses, and override return checks.
pub mod member_parameters;
/// Override return-type substitutability and raw unchecked conversions.
pub mod override_return;
/// Subtype checker, LUB, GLB, function subtyping, integer literals, and primitives.
pub mod subtype_checker;
/// Type-test applicability checks (`instanceof` / `is` / patterns).
pub mod type_tests;

pub use castability::{
    boxed_primitive_of, is_unconditional_pattern_match, is_unconditionally_exact_primitive,
    pattern_subtype_applicable,
};
pub use override_return::ReturnSubstitution;
pub use subtype_checker::SubtypeChecker;
pub use type_tests::{tests_castable_type, tests_non_reifiable_type, tests_unconditional_pattern};

// Constant applicability needs the same declared-type relationship as
// ordinary call resolution, but does not read body inference.
inventory::submit! {
    vlie_name_resolution::constant::WrittenTypeRelations {
        is_subtype: written_context_subtype,
    }
}

fn written_context_subtype<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    source: vlie_name_resolution::constant::WrittenContextType<'_, 'db>,
    target: vlie_name_resolution::constant::WrittenContextType<'_, 'db>,
) -> Option<bool> {
    use vlie_name_resolution::constant::WrittenContextType;
    use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

    let resolve = |ty| match ty {
        WrittenContextType::Written {
            type_ref,
            imports,
            owner,
        } => vlie_type_hierarchy::resolve_type_ref_with_owner(db, imports, type_ref, owner),
        WrittenContextType::Dispatch(owner) => {
            let parameters = vlie_declaration_index::type_decl_in(db, view, owner).type_params(db);
            let args = (0..parameters.len())
                .map(|index| {
                    TypeArg::Invariant(Type::new(
                        db,
                        TypeKind::TypeParam {
                            owner,
                            index: index as u16,
                        },
                        Nullability::NotNull,
                    ))
                })
                .collect();
            vlie_type_hierarchy::type_resolve::class_type(
                db,
                owner,
                args,
                None,
                Nullability::NotNull,
            )
        }
    };
    let (source, target) = (resolve(source), resolve(target));
    if source.has_error(db) || target.has_error(db) {
        return None;
    }
    Some(SubtypeChecker::new(db, view).is_subtype(source, target))
}
