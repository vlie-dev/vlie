// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Link-time cold-path callbacks from lower type-system and context crates into
//! top-level body inference (`vlie-inference-bodies`).
//!
//! Lower crates query body-inference results only across body boundaries
//! (anonymous-class supertypes, omitted Kotlin member return types, and lexical
//! ancestor environments), never on the expression-walk hot path. `vlie-inference-bodies`
//! registers a single [`crate::body_inference_hooks::BodyInferenceProvider`] via
//! `inventory::submit!`, mirroring `vlie_declaration_index::DeclarationResolver`.

use std::sync::Arc;

use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{FunctionLoc, InferenceResult};
use vlie_item_tree::TypeRef;
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_type_model::Type;

/// A hook that finds an omitted property type and its typing body.
pub type OmittedMemberType = for<'db> fn(
    &'db dyn Db,
    ClassViewKey<'db>,
    TypeId<'db>,
    u32,
    &TypeRef,
) -> Option<(FunctionLoc<'db>, Type<'db>)>;

/// Cold-path body-inference hooks submitted by `vlie-inference-bodies` at link time.
pub struct BodyInferenceProvider {
    /// Recorded supertype of anonymous class `anon_index` in `func`.
    pub anonymous_supertype: for<'db> fn(&'db dyn Db, FunctionLoc<'db>, u32) -> Option<Type<'db>>,
    /// Omitted Kotlin property type and its typing body for `member_index` of `owner`.
    pub omitted_member_type: OmittedMemberType,
    /// Inferred return type of an expression-bodied member as `view` reads it.
    pub inferred_member_return_type:
        for<'db> fn(&'db dyn Db, ClassViewKey<'db>, SourceFile, &ItemLoc, u32) -> Option<Type<'db>>,
    /// Inferred return type of an expression-bodied Kotlin function.
    pub fn_inferred_return_type: for<'db> fn(&'db dyn Db, FunctionLoc<'db>) -> Option<Type<'db>>,
    /// Inferred type of a Kotlin property from its typing body.
    pub property_type_from_body: for<'db> fn(&'db dyn Db, FunctionLoc<'db>) -> Option<Type<'db>>,
    /// The function body declared for `member_index` of `loc` in `file`.
    pub declared_member_function:
        for<'db> fn(&'db dyn Db, ClassViewKey<'db>, SourceFile, &ItemLoc, u32) -> FunctionLoc<'db>,
    /// View-adapted type of a declaration in `file` as read through `view`.
    pub as_viewed: for<'db> fn(&'db dyn Db, ClassViewKey<'db>, SourceFile, Type<'db>) -> Type<'db>,
    /// Cycle-safe first-stage inference of a body.
    pub inference_cyclic: for<'db> fn(&'db dyn Db, FunctionLoc<'db>) -> Arc<InferenceResult<'db>>,
    /// First-stage inference of a body (acyclic LRU or cyclic).
    pub first_stage_inference:
        for<'db> fn(&'db dyn Db, FunctionLoc<'db>) -> Arc<InferenceResult<'db>>,
    /// Completed lexical ancestor inference of a body.
    pub completed_lexical_ancestor:
        for<'db> fn(&'db dyn Db, FunctionLoc<'db>) -> Arc<InferenceResult<'db>>,
    /// Whether `implicit_return(db, body).acyclic` holds.
    pub implicit_return_is_acyclic: for<'db> fn(&'db dyn Db, FunctionLoc<'db>) -> bool,
}

inventory::collect!(BodyInferenceProvider);

fn provider() -> Option<&'static BodyInferenceProvider> {
    static PROVIDER: std::sync::OnceLock<Option<&'static BodyInferenceProvider>> =
        std::sync::OnceLock::new();
    *PROVIDER.get_or_init(|| inventory::iter::<BodyInferenceProvider>.into_iter().next())
}

/// Recorded supertype of anonymous class `anon_index` in `func`.
pub fn anonymous_supertype<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    anon_index: u32,
) -> Option<Type<'db>> {
    (provider()?.anonymous_supertype)(db, func, anon_index)
}

/// Omitted Kotlin property type and its typing body for `member_index` of `owner`.
pub fn omitted_member_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    written: &TypeRef,
) -> Option<(FunctionLoc<'db>, Type<'db>)> {
    (provider()?.omitted_member_type)(db, view, owner, member_index, written)
}

/// Inferred return type of an expression-bodied member as `view` reads it.
pub fn inferred_member_return_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    file: SourceFile,
    loc: &ItemLoc,
    member_index: u32,
) -> Option<Type<'db>> {
    (provider()?.inferred_member_return_type)(db, view, file, loc, member_index)
}

/// Inferred return type of an expression-bodied Kotlin function.
pub fn fn_inferred_return_type<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Option<Type<'db>> {
    (provider()?.fn_inferred_return_type)(db, func)
}

/// Inferred type of a Kotlin property from its typing body.
pub fn property_type_from_body<'db>(db: &'db dyn Db, body: FunctionLoc<'db>) -> Option<Type<'db>> {
    (provider()?.property_type_from_body)(db, body)
}

/// The function body declared for `member_index` of `loc` in `file`.
pub fn declared_member_function<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    file: SourceFile,
    loc: &ItemLoc,
    member_index: u32,
) -> FunctionLoc<'db> {
    provider().map_or_else(
        || {
            let (loc, index) =
                vlie_declaration_index::declared_member_loc(db, view, file, loc, member_index);
            FunctionLoc::of_member(db, file.file_id(db), loc, index)
        },
        |p| (p.declared_member_function)(db, view, file, loc, member_index),
    )
}

/// View-adapted type of a declaration in `file` as read through `view`.
pub fn as_viewed<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    file: SourceFile,
    ty: Type<'db>,
) -> Type<'db> {
    provider().map_or(ty, |p| (p.as_viewed)(db, view, file, ty))
}

/// Cycle-safe first-stage inference of a body.
pub fn inference_cyclic<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<InferenceResult<'db>> {
    provider().map_or_else(
        || Arc::new(InferenceResult::empty()),
        |p| (p.inference_cyclic)(db, func),
    )
}

/// First-stage inference of a body.
pub fn first_stage_inference<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Arc<InferenceResult<'db>> {
    provider().map_or_else(
        || Arc::new(InferenceResult::empty()),
        |p| (p.first_stage_inference)(db, func),
    )
}

/// Completed lexical ancestor inference of a body.
pub fn completed_lexical_ancestor<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Arc<InferenceResult<'db>> {
    provider().map_or_else(
        || Arc::new(InferenceResult::empty()),
        |p| (p.completed_lexical_ancestor)(db, func),
    )
}

/// Whether the implicit return type of `func` is proven acyclic.
pub fn implicit_return_is_acyclic<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> bool {
    provider().is_some_and(|p| (p.implicit_return_is_acyclic)(db, func))
}
