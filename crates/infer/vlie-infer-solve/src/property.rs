// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `property` in `vlie-infer-solve`.

use vlie_def::PropertyItem;
use vlie_hir::{FunctionLoc, ItemLoc};
use vlie_salsa::SourceFile;

use vlie_infer_ctx::context::InferenceContext;


/// The property whose value or accessor the body under inference is.
use vlie_infer_resolve::property::accessor_setter;
use vlie_infer_resolve::property::typing_body;

/// The property body as addressed in its declaring file.
pub fn declared_typing_body<'db>(
    ctx: &InferenceContext<'db>,
    file: SourceFile,
    loc: &ItemLoc,
    index: u32,
    property: &PropertyItem,
) -> Option<FunctionLoc<'db>> {
    let (loc, index) = if loc.nesting.is_empty()
        && matches!(
            ctx.declarations(file).items.get(loc.top_level as usize),
            Some(vlie_def::Item::Property(_))
        ) {
        (loc.clone(), index)
    } else {
        vlie_def::declared_member_loc(ctx.db, ctx.view, file, loc, index)
    };
    typing_body(ctx.db, file, &loc, index, property)
}


/// Whether the body under inference is a property's getter.
pub fn is_getter(ctx: &InferenceContext<'_>) -> bool {
    accessor_setter(ctx) == Some(false)
}

