// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Work counters for lowering bodies to HIR, part of the item-tree phase
//! (ADR-0406).

vlie_runtime::work_counters! {
    SCOPE_PROBES (Resolution) => "scope_probes", "Index positions inspected, and enclosing entries stepped through, to locate enclosing declarations, lambdas and blocks.";
    SCOPE_STEPS (Resolution) => "scope_steps", "Steps from a scope to its parent, or from a Kotlin lambda without a parameter list to the next one around it, taken by a walk the scope index doesn't answer.";
    BODIES_LOWERED (ItemTree) => "bodies_lowered", "Executions of the function-body lowering query.";
    CLASS_INIT_BODIES_LOWERED (ItemTree) => "class_init_bodies_lowered", "Executions of the class-initializer lowering query.";
    EXPRS_LOWERED (ItemTree) => "exprs_lowered", "Expressions those lowerings produced.";
}
