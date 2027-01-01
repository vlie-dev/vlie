// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Join flow facts using the current body view.

use vlie_inference_refinements::join::common_facts_with;
use vlie_inference_refinements::{NarrowTarget, Narrowing, NarrowingVec};

use crate::context::InferenceContext;

/// Join the facts about every place mentioned on both alternative paths.
pub fn common_facts<'db>(
    ctx: &InferenceContext<'db>,
    left: &[(NarrowTarget<'db>, Narrowing<'db>)],
    right: &[(NarrowTarget<'db>, Narrowing<'db>)],
) -> NarrowingVec<'db> {
    common_facts_with(ctx.db, ctx.view, left, right)
}
