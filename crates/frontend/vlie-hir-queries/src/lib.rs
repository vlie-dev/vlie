// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tracked HIR lowering and body queries, flow analysis, contracts, and
//! inference fact tables.
//!
//! Re-exports the core HIR types from `vlie-hir-model` and the language-specific
//! lowering helpers from `vlie-hir-lower-java` and `vlie-hir-lower-kotlin`,
//! while providing the tracked Salsa queries (`function_body`, `body_sites`,
//! `decl_name_ranges`, `bodies`, `flow`, `contracts`) that tie them together.

use std::sync::Arc;

pub mod bodies;
mod contracts;
pub mod flow;
mod inference;
mod java_body_class_signature;
mod local_anon_lookup;
mod lower;

pub use vlie_hir_model::{
    Annotated, AnnotationRef, AnonMethodInfo, AnonymousClassInfo, BinaryOp, Binding, BindingId,
    Body, BodyOwner, BodyScopes, BodySites, BodySourceMap, BodyWithSourceMap, CaseLabelRange,
    CaseLabelSite, CatchClause, CatchSite, ClassRefTarget, ConventionSite, ConventionSiteKind,
    CreationSite, CstPtr, DefId, DefKind, DetachedBody, ExplicitTypeArgument, Expr, ExprId,
    ExprSet, Facts, FileId, ForEachOp, FunctionLoc, FunctionSignature, HirNode, IMPLICIT_PARAMETER,
    ImplicitReceiver, ImplicitReceiverKind, ImplicitVariable, InnerBodies, InnerClass,
    InnerFieldInfo, InnerMember, InnerPropertyInfo, InnerStep, IntersectionCastSite,
    IntroductionRule, ItemLoc, JavaSites, JavacSite, KotlinSites, Label, LabelId, Literal,
    LiteralKind, LocalClassInfo, LocalClassScope, LocalClassSite, MISSING_NAME, MatchArm, MemberId,
    MethodRefSite, NarrowRoot, NarrowTarget, Narrowing, PackageName, ParameterlessLambda, Pat,
    PatId, Path, PatternIntroduction, PropertyReceiver, ResourceClose, ReturnScope, SafeSelector,
    SafeVarargsParameter, ScopeData, ScopeIdx, ScopeKind, SparseKey, SparseMap, SparseSet, Stmt,
    StmtId, SwitchCaseSite, TypeRef, UnaryOp, ValueAliases, WalkStep, WhenCase, counters,
    diagnostic_at, each_child, each_pat_expr, range_in_body, scopes, source_map, validate_body,
    walk_body,
};

pub use bodies::{
    annotation_sites, body_base_offset, body_offset_in_ancestor, body_syntax,
    class_init_property_values, declared_bodies, file_annotation_bodies, file_field_initializers,
    file_functions, inner_class_bodies,
};
pub use contracts::{allows_unqualified_contract, file_contracts, function_contract};
pub use inference::{
    CapturedIt, ClassImplicitParams, CompoundAssignOperator, ExprTypeMap, ImplicitParam,
    ImplicitReturnRead, InferenceExtras, InferenceResult, InitializerFlow, LambdaReceiverEntry,
    LoopJump, NonLocalLoopJump, SchemaColumnSource, SchemaSources, SolvedTypeArgs, TypeName,
    TypeRefSource, TypedFlow,
};
pub use java_body_class_signature::{
    BodyClassSignaturePlace, BodyClassSignatureType, java_body_class_signatures,
};
pub use local_anon_lookup::{
    anonymous_class_type_id, class_type_params, declaring_body, inner_class_type_id,
    inner_member_function, inner_method_member, inner_method_owner_class, inner_method_type_params,
    is_inner_body_class, is_local_or_anonymous, local_class_item, local_class_type_id,
    local_function, local_function_type_param_frames, local_function_type_param_owner,
    local_function_type_params, local_or_anon_declared_methods, local_or_anon_member_field,
    local_or_anon_member_method, local_or_anon_member_type, local_or_anon_members,
    local_or_anon_methods, method_type_param_owner, method_type_param_owner_in_view,
};
pub use lower::{
    FieldInit, FieldInitBody, JavaFieldInitLowering, anonymous_method_item, declaring_function,
    function_declaration_node, inner_field_item, inner_member_item, inner_method_info,
    inner_property_item, is_default_constructor, is_enum_constant, is_initializer,
    is_static_inner_member, lower_annotation_values, lower_detached_java_expression,
    lower_detached_kotlin_function, lower_kotlin_default,
};

inventory::submit! {
    vlie_hir_model::InnerMethodResolver {
        anonymous_method_item: lower::anonymous_method_item,
    }
}

/// The range of each declaration's name in `file`, indexed by the
/// [`vlie_item_tree::FileAstId`] the item tree gives the declaration.
///
/// A diagnostic in another file points here for a related location, such as
/// the method an override conflicts with (REQ-3420). The item tree holds no
/// ranges, so an edit that only moves a declaration leaves it unchanged; this
/// query alone reruns. A declaration with no name node maps to its own range.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn decl_name_ranges(
    db: &dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
) -> Arc<[rowan::TextRange]> {
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    vlie_item_tree::declaration_nodes(&root, file.language(db))
        .iter()
        .map(|node| {
            let range = node
                .children()
                .find(|c| {
                    matches!(
                        c.kind(),
                        vlie_syntax_kind::SyntaxKind::NAME | vlie_syntax_kind::SyntaxKind::KT_NAME
                    )
                })
                .map_or_else(|| node.text_range(), |name| name.text_range());
            vlie_parse_queries::positioning::significant_range(&root, range)
        })
        .collect()
}

// SAFETY: `unsafe(non_salsa_values)` suppresses the generated `SalsaValue`
// retention check for this query's output. The blocker is `la_arena`: the
// body's arenas (`la_arena::Arena<T>`), its source map's back maps
// (`la_arena::ArenaMap<Idx<T>, V>`) and its ids (`ExprId`, `PatId`, `StmtId`,
// `BindingId`, `ScopeIdx`, each a `la_arena::Idx<T>`) are foreign types Salsa
// does not implement the trait for, which the orphan rule keeps this crate
// from doing. The requirement itself holds: an `Idx<T>` is a `u32` plus a
// `PhantomData<fn() -> T>` and holds no `T`, an `Arena<T>` or `ArenaMap` owns
// its elements, and every element is owned data, a `CstPtr` or an interned
// handle, so nothing borrows storage a later revision could replace.
/// The body `func` addresses, lowered from its file's tree: a member's or
/// top-level function's body, a default constructor's, an annotation body,
/// a member of a class declared inside a body, or, for a
/// [`BodyOwner::ClassInit`] address, a Kotlin class's initialization body.
/// Each address lowers to exactly one body, so the scope indices the body's
/// [`BodyScopes`] mint are valid against `function_body(db, func)` and no
/// other body. An address that names nothing lowers to the empty body.
#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
pub fn function_body<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
) -> Arc<BodyWithSourceMap<'db>> {
    let _stage = func.stage_span(db, "lowering", "function_body");
    use vlie_runtime::counters::AnalysisPhase;
    vlie_runtime::alloc_stats::measure_allocs(vlie_runtime::alloc_stats::Phase::Lower, || {
        vlie_runtime::phase_spans::phase_span(AnalysisPhase::ItemTree, || {
            let body = lower::lower_function_body(db, func);
            if func.owner(db) == BodyOwner::ClassInit && func.inner_path(db).is_none() {
                counters::CLASS_INIT_BODIES_LOWERED.incr();
            } else {
                counters::BODIES_LOWERED.incr();
            }
            counters::EXPRS_LOWERED.add(body.body.exprs.len() as u64);
            body
        })
    })
}

/// The syntax sites inference reads of [`function_body`]`(func)`, recorded
/// from the file's tree apart from the body (ADR-0862).
///
/// A reader of the body alone, such as scopes, navigation or flow, doesn't
/// pay for them: only a check that reads a site runs this, and the sites key
/// the body's own expression ids, since this reads that body.
// SAFETY: `unsafe(non_salsa_values)` suppresses the generated `SalsaValue`
// retention check for this query's output. The blockers are foreign types
// Salsa does not implement the trait for, which the orphan rule keeps this
// crate from doing: the HIR ids that key the maps and sets of `BodySites`
// (`ExprId`, `PatId`, `BindingId`, each a `la_arena::Idx<T>`), and the
// `text_size::TextRange`, `TextSize` and `SmolStr` values beside them. An
// `Idx<T>` is a `u32` plus a `PhantomData<fn() -> T>` with no borrow, a
// `TextRange` or `TextSize` is plain offsets, a `SmolStr` is `'static` and
// owns its bytes, and every other value is an owned site record.
#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
pub fn body_sites<'db>(db: &'db dyn vlie_salsa::Db, func: FunctionLoc<'db>) -> Arc<BodySites<'db>> {
    let body = function_body(db, func);
    Arc::new(lower::record_sites(db, func, &body))
}

/// Size this crate's memo capacities for `budget`.
pub fn set_memo_capacity(db: &mut dyn vlie_salsa::Db, budget: vlie_core::MemoBudget) {
    let Some(cap) = budget.capacity(128, 8) else {
        return;
    };
    function_body::set_lru_capacity(db, cap);
    contracts::set_memo_capacity(db, cap);
    body_sites::set_lru_capacity(db, cap);
    flow::set_memo_capacity(db, cap);
    decl_name_ranges::set_lru_capacity(db, cap);
    bodies::set_memo_capacity(db, cap);
}
