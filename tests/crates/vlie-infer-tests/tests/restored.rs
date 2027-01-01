// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored unit and behavioral tests from `origin/main:crates/vlie-infer/src/`,
//! exercised against the divided 21-crate `crates/infer/` architecture.

use vlie_test_support as _;

mod prelude {
    pub use rustc_hash::FxHashSet;
    pub use smallvec::SmallVec;
    pub use std::sync::Arc;
    pub use vlie_core::{JavaNullness, JavaQualifier, JavaScopeDefault};
    pub use vlie_def::{ClassViewKey, Variance};
    pub use vlie_diagnostics::DiagnosticKind;
    pub use vlie_hir::{BindingId, Body, Expr, ExprId, InnerClass, Pat, WhenCase};
    pub use vlie_infer_ctx::context::InferenceContext;
    pub use vlie_infer_ctx::refinements::{NarrowTarget, Narrowing};
    pub use vlie_infer_ctx::state::{KotlinArgumentMapping, OwnTypeParams};
    pub use vlie_infer_kt_call::callable_ref_target::{BaseReflectionKind, TargetKind};
    pub use vlie_infer_kt_plugins::callable_ref_candidates::CallableKind;
    pub use vlie_infer_solver::InferenceSession;
    pub use vlie_salsa::{Db, DeclOrigin, TypeId, WellKnownType};
    pub use vlie_ty_hierarchy::kotlin_nullability::{definitely_non_null, non_null};
    pub use vlie_ty_hierarchy::supertypes;
    pub use vlie_ty_members::functional::{
        self, FunctionalShape, SamRule, functional_shape, is_functional_interface,
    };
    pub use vlie_ty_overrides::java_nullability::{Flexibility, VariableBounds};
    pub use vlie_ty_subtype::subtype_checker::{SamDescriptorAdaptation, SubtypeChecker};
    pub use vlie_types::{
        CaptureSite, InferTy, IntegerConstant, Nullability, PrimitiveType, Type, TypeArg, TypeKind,
    };
}

mod infer_compat {
    pub use vlie_infer::*;
    pub mod context {
        pub use vlie_infer_ctx::context::*;
        pub use vlie_ty_hierarchy::type_resolve::enclosing_class_type_param;
    }
    pub use vlie_infer_kt_dispatch::flow_match;
    pub use vlie_infer_lowering::lowering_facts;
    pub use vlie_ty_base::capture_fixtures;
    pub use vlie_ty_base::platform_reading;
    pub use vlie_ty_base::provider::{first_stage_inference, inference_cyclic};
    pub use vlie_ty_hierarchy::declared_bounds;
    pub use vlie_ty_subtype::subtype_checker;

    pub mod kotlin_view {
        pub use vlie_ty_base::kotlin_view::*;
        pub use vlie_ty_hierarchy::kotlin_nullability::{
            definitely_non_null, holds_null, non_null,
        };
    }

    pub mod supertypes {
        pub use vlie_ty_hierarchy::supertypes::raw::type_arg_from_supertype_arg;
        pub use vlie_ty_hierarchy::supertypes::*;
    }

    pub mod java_nullability {
        pub use vlie_ty_overrides::java_nullability::*;
    }

    pub mod refinements {
        pub use vlie_infer_ctx::refinements::facts::*;
        pub use vlie_infer_ctx::refinements::*;
        pub mod join {
            pub use vlie_infer_ctx::refinements::join::*;
        }
    }

    pub mod infer {
        pub use vlie_infer_solver::{
            Bound, BoundSource, CompletionMode, InferenceSession, take_inference_steps,
        };
    }

    pub mod walk {
        pub use vlie_infer::entry;
        pub use vlie_infer_checks::lint;
        pub use vlie_infer_ctx::pcla::{self, complete_body_variables};
        pub use vlie_infer_ctx::state::*;
        pub use vlie_infer_ctx::utils::*;
        pub use vlie_infer_java_call::class_ref;
        pub use vlie_infer_kt_call::captured_type;
        pub use vlie_infer_kt_dispatch::operator_selection;
        pub use vlie_infer_kt_dispatch::when_facts;
        pub use vlie_infer_kt_plugins::branches;
        pub use vlie_infer_kt_plugins::integer_literal;
        pub use vlie_infer_resolve::implicit_it;
        pub use vlie_infer_resolve::nullable_inference;
        pub use vlie_infer_resolve::receiver_bounds;
        pub use vlie_infer_resolve::receivers;

        pub mod assign_plugin {
            pub use vlie_infer_ctx::utils::binary_annotation_matches_in_view;
        }

        pub mod call {
            pub use vlie_infer::call_entry::post_call_args;
            pub use vlie_infer_java_func::call::extract_postponed_bindings;
            pub use vlie_infer_kt_call::call::*;
            pub use vlie_infer_kt_conventions::call::record_lambda_return_postponed_bindings;
            pub use vlie_infer_resolve::call::type_arg_inner;
        }

        pub mod extension {
            pub use vlie_infer_flow::extension::callables_applicable_to_call;
            pub use vlie_infer_resolve::extension::ExtensionKind;
        }

        pub mod func {
            pub use vlie_infer_java_func::func::refine_sam_return_type_arg;
            pub use vlie_infer_resolve::func::{
                bytecode_member_result, collect_normal_exit_exprs, expand_vararg_params,
            };
        }

        pub mod functional {
            pub use vlie_infer_ctx::context::InferenceContext;
            pub use vlie_infer_kt_lookup::functional::{Descriptor, target_descriptor};
        }

        pub mod java_property {
            pub use vlie_infer_java_func::java_property::same_type;
        }

        pub mod overload {
            pub use vlie_infer_resolve::overload::result_leaves;
        }

        pub mod resolve {
            pub use vlie_infer_ctx::utils::{
                capture_java_type, capture_kotlin_type, declaring_method_type_param_owner,
                enclosing_owner_type_id, rigid_type_param_owners,
            };
            pub use vlie_infer_java_call::resolve::implicit_self_type_args_for_owner;
            pub use vlie_infer_java_func::resolve::{
                own_type_param_owner, project_invocation_captures, upward_projection,
            };
        }

        pub mod solve {
            pub use vlie_infer_kt_lookup::solve::*;
            pub use vlie_infer_solver::java::JavaPolicy;
        }

        pub mod callable_ref {
            pub use vlie_infer_kt_call::callable_ref_target as target;
            pub use vlie_infer_kt_plugins::callable_ref_matching as matching;
        }

        pub mod kotlin_call {
            pub use vlie_infer_kt_conventions::kotlin_call_postponed as postponed;
            pub use vlie_infer_kt_dispatch::kotlin_call_candidate as candidate;
        }
    }
}

#[path = "restored/context.rs"]
mod context;
#[path = "restored/flow_match.rs"]
mod flow_match;
#[path = "restored/java_nullability.rs"]
mod java_nullability;
#[path = "restored/java_nullability_checks.rs"]
mod java_nullability_checks;
#[path = "restored/kotlin_view.rs"]
mod kotlin_view;
#[path = "restored/lowering_facts.rs"]
mod lowering_facts;
#[path = "restored/refinements.rs"]
mod refinements;
#[path = "restored/refinements_join.rs"]
mod refinements_join;
#[path = "restored/subtype_checker.rs"]
mod subtype_checker;
#[path = "restored/supertypes.rs"]
mod supertypes;
#[path = "restored/walk.rs"]
mod walk;
#[path = "restored/walk_assign_operator.rs"]
mod walk_assign_operator;
#[path = "restored/walk_assign_plugin.rs"]
mod walk_assign_plugin;
#[path = "restored/walk_branches.rs"]
mod walk_branches;
#[path = "restored/walk_call.rs"]
mod walk_call;
#[path = "restored/walk_callable_ref_matching.rs"]
mod walk_callable_ref_matching;
#[path = "restored/walk_callable_ref_target.rs"]
mod walk_callable_ref_target;
#[path = "restored/walk_candidate.rs"]
mod walk_candidate;
#[path = "restored/walk_captured_type.rs"]
mod walk_captured_type;
#[path = "restored/walk_checked.rs"]
mod walk_checked;
#[path = "restored/walk_class_facts.rs"]
mod walk_class_facts;
#[path = "restored/walk_class_ref.rs"]
mod walk_class_ref;
#[path = "restored/walk_contracts.rs"]
mod walk_contracts;
#[path = "restored/walk_deprecation.rs"]
mod walk_deprecation;
#[path = "restored/walk_dsl_scope.rs"]
mod walk_dsl_scope;
#[path = "restored/walk_entry.rs"]
mod walk_entry;
#[path = "restored/walk_equality.rs"]
mod walk_equality;
#[path = "restored/walk_extension.rs"]
mod walk_extension;
#[path = "restored/walk_flow.rs"]
mod walk_flow;
#[path = "restored/walk_func.rs"]
mod walk_func;
#[path = "restored/walk_functional.rs"]
mod walk_functional;
#[path = "restored/walk_identity.rs"]
mod walk_identity;
#[path = "restored/walk_implicit_it.rs"]
mod walk_implicit_it;
#[path = "restored/walk_integer_literal.rs"]
mod walk_integer_literal;
#[path = "restored/walk_invoke.rs"]
mod walk_invoke;
#[path = "restored/walk_java_call.rs"]
mod walk_java_call;
#[path = "restored/walk_java_property.rs"]
mod walk_java_property;
#[path = "restored/walk_kotlin_call_candidate.rs"]
mod walk_kotlin_call_candidate;
#[path = "restored/walk_kotlin_call_postponed.rs"]
mod walk_kotlin_call_postponed;
#[path = "restored/walk_kotlin_call_selection.rs"]
mod walk_kotlin_call_selection;
#[path = "restored/walk_lint.rs"]
mod walk_lint;
#[path = "restored/walk_named_arguments.rs"]
mod walk_named_arguments;
#[path = "restored/walk_nullable_inference.rs"]
mod walk_nullable_inference;
#[path = "restored/walk_operator_selection.rs"]
mod walk_operator_selection;
#[path = "restored/walk_overload.rs"]
mod walk_overload;
#[path = "restored/walk_receiver_bounds.rs"]
mod walk_receiver_bounds;
#[path = "restored/walk_receivers.rs"]
mod walk_receivers;
#[path = "restored/walk_resolve.rs"]
mod walk_resolve;
#[path = "restored/walk_serial_access.rs"]
mod walk_serial_access;
#[path = "restored/walk_solve.rs"]
mod walk_solve;
#[path = "restored/walk_switch_labels.rs"]
mod walk_switch_labels;
#[path = "restored/walk_when_facts.rs"]
mod walk_when_facts;
