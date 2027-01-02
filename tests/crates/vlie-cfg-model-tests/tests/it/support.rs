// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared helpers for constructing synthetic CFGs and lowering small Java or
//! Kotlin bodies directly through `vlie-hir-queries` and `vlie-cfg-model`.

use std::sync::Arc;

use la_arena::{Arena, ArenaMap, Idx, RawIdx};
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;

use vlie_cfg_model::builder::{KotlinInputs, cfg, cfg_with_flow, kotlin_cfg};
use vlie_cfg_model::cfg::{BasicBlock, BasicBlockId, Cfg, NestedGraph, SwitchCoverage};
use vlie_hir_queries::flow::{FlowSkeleton, flow_skeleton};
use vlie_hir_queries::{
    BindingId, BodyWithSourceMap, ExprId, FunctionLoc, InferenceResult, TypedFlow, file_functions,
    function_body,
};
use vlie_item_tree::queries::item_tree;
use vlie_name_resolution::constant::BodyConstants;
use vlie_salsa::{Db, SourceFile, TestDb};

/// Construct a synthetic [`BindingId`] from a raw arena index.
pub fn binding(n: u32) -> BindingId<'static> {
    Idx::from_raw(RawIdx::from_u32(n))
}

/// Construct a synthetic [`ExprId`] from a raw arena index.
pub fn expr(n: u32) -> ExprId<'static> {
    Idx::from_raw(RawIdx::from_u32(n))
}

/// Compute deduplicated predecessor lists for a synthetic block arena.
fn compute_preds<'db>(
    blocks: &Arena<BasicBlock<'db>>,
) -> ArenaMap<BasicBlockId<'db>, SmallVec<[BasicBlockId<'db>; 2]>> {
    let mut preds: ArenaMap<BasicBlockId<'db>, SmallVec<[BasicBlockId<'db>; 2]>> =
        ArenaMap::default();
    for (id, _) in blocks.iter() {
        preds.insert(id, SmallVec::new());
    }
    for (id, block) in blocks.iter() {
        for succ in block.successors() {
            if let Some(list) = preds.get_mut(succ)
                && list.last() != Some(&id)
            {
                list.push(id);
            }
        }
    }
    preds
}

/// Compute dead predecessor lists from `BasicBlock::dead_successor` links.
fn compute_dead_preds<'db>(
    blocks: &Arena<BasicBlock<'db>>,
) -> FxHashMap<BasicBlockId<'db>, SmallVec<[BasicBlockId<'db>; 1]>> {
    let mut preds: FxHashMap<BasicBlockId<'db>, SmallVec<[BasicBlockId<'db>; 1]>> =
        FxHashMap::default();
    for (id, block) in blocks.iter() {
        if let Some(dead) = block.dead_successor {
            preds.entry(dead).or_default().push(id);
        }
    }
    preds
}

/// Assemble a synthetic [`Cfg`] with automatically computed predecessor and
/// dead-predecessor maps.
pub fn make_cfg<'db>(
    blocks: Arena<BasicBlock<'db>>,
    entry: BasicBlockId<'db>,
    exit: BasicBlockId<'db>,
    locals: Arc<[BindingId<'db>]>,
    params: Box<[usize]>,
    nested: Box<[NestedGraph<'db>]>,
    nonlocal_exits: Box<[(ExprId<'db>, BasicBlockId<'db>)]>,
) -> Cfg<'db> {
    let predecessors = compute_preds(&blocks);
    let dead_predecessors = compute_dead_preds(&blocks);
    Cfg {
        blocks,
        entry,
        exit,
        predecessors,
        dead_predecessors,
        expr_block_map: FxHashMap::default(),
        expr_copy_blocks: FxHashMap::default(),
        locals,
        params,
        declared_with_value: Arc::default(),
        switch_arm_blocks: Box::new([]),
        switch_no_result: Box::new([]),
        nested,
        lambda_body: false,
        nonlocal_exits,
    }
}

/// Assemble a synthetic [`Cfg`] with an explicit (possibly malformed)
/// predecessor table.
pub fn make_cfg_with_preds<'db>(
    blocks: Arena<BasicBlock<'db>>,
    entry: BasicBlockId<'db>,
    exit: BasicBlockId<'db>,
    predecessors: ArenaMap<BasicBlockId<'db>, SmallVec<[BasicBlockId<'db>; 2]>>,
) -> Cfg<'db> {
    let dead_predecessors = compute_dead_preds(&blocks);
    Cfg {
        blocks,
        entry,
        exit,
        predecessors,
        dead_predecessors,
        expr_block_map: FxHashMap::default(),
        expr_copy_blocks: FxHashMap::default(),
        locals: Arc::from([]),
        params: Box::new([]),
        declared_with_value: Arc::default(),
        switch_arm_blocks: Box::new([]),
        switch_no_result: Box::new([]),
        nested: Box::new([]),
        lambda_body: false,
        nonlocal_exits: Box::new([]),
    }
}

/// Allocate a [`BasicBlock`] with empty ops and no dead edge.
pub fn alloc_block<'db>(
    blocks: &mut Arena<BasicBlock<'db>>,
    terminator: vlie_cfg_model::Terminator<'db>,
    exception: Option<BasicBlockId<'db>>,
) -> BasicBlockId<'db> {
    blocks.alloc(BasicBlock {
        ops: SmallVec::new(),
        terminator,
        exception,
        dead_successor: None,
    })
}

/// Find the first function in `file` whose item-tree name equals `name`.
fn find_function<'db>(db: &'db dyn Db, file: SourceFile, name: &str) -> FunctionLoc<'db> {
    let tree = item_tree(db, file);
    let funcs = file_functions(db, file);
    funcs
        .iter()
        .copied()
        .find(|&func| {
            func.function_item(db, tree)
                .is_some_and(|item| item.name.as_str() == name)
        })
        .unwrap_or_else(|| {
            let names: Vec<_> = funcs
                .iter()
                .filter_map(|&f| f.function_item(db, tree).map(|i| i.name.as_str()))
                .collect();
            panic!("function `{name}` not found among {names:?}")
        })
}

/// Lower the named Java function in `src` and run `f` on its body.
pub fn with_java<R>(src: &str, name: &str, f: impl FnOnce(&BodyWithSourceMap<'_>) -> R) -> R {
    let (mut db, sf) = TestDb::single_java(src);
    db.seal_workspace();
    let func = find_function(db.db(), sf, name);
    let body = function_body(db.db(), func);
    f(&body)
}

/// Lower the named Java function in `src` along with its structural flow
/// skeleton and run `f`.
pub fn with_java_skeleton<R>(
    src: &str,
    name: &str,
    f: impl for<'db> FnOnce(&BodyWithSourceMap<'db>, &FlowSkeleton<'db>) -> R,
) -> R {
    let (mut db, sf) = TestDb::single_java(src);
    db.seal_workspace();
    let func = find_function(db.db(), sf, name);
    let body = function_body(db.db(), func);
    let skeleton = flow_skeleton(db.db(), func);
    f(&body, &skeleton)
}

/// Lower the named Kotlin function in `src` along with its structural flow
/// skeleton and run `f`.
pub fn with_kotlin_skeleton<R>(
    src: &str,
    name: &str,
    f: impl for<'db> FnOnce(&BodyWithSourceMap<'db>, &FlowSkeleton<'db>) -> R,
) -> R {
    let (mut db, sf) = TestDb::single_kotlin(src);
    db.seal_workspace();
    let func = find_function(db.db(), sf, name);
    let body = function_body(db.db(), func);
    let skeleton = flow_skeleton(db.db(), func);
    f(&body, &skeleton)
}

/// Build a Java [`Cfg`] with empty constants and default switch coverage.
pub fn java_cfg<'db>(bwsm: &BodyWithSourceMap<'db>) -> Cfg<'db> {
    cfg(
        &bwsm.body,
        &bwsm.scopes,
        &BodyConstants::default(),
        &SwitchCoverage::default(),
    )
}

/// Build a Java [`Cfg`] with explicit constants and switch coverage.
pub fn java_cfg_with<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    constants: &BodyConstants<'db>,
    switches: &SwitchCoverage<'db>,
) -> Cfg<'db> {
    cfg(&bwsm.body, &bwsm.scopes, constants, switches)
}

/// Build a Java [`Cfg`] with an explicit [`InferenceResult`] and switch
/// coverage.
pub fn java_cfg_with_infer<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    skeleton: &FlowSkeleton<'db>,
    constants: &BodyConstants<'db>,
    switches: &SwitchCoverage<'db>,
    infer: &InferenceResult<'db>,
) -> Cfg<'db> {
    cfg_with_flow(
        &bwsm.body,
        &bwsm.scopes,
        constants,
        switches,
        TypedFlow::new(skeleton, infer),
    )
}

/// Build a Kotlin [`Cfg`] from a body and skeleton with default inference
/// results and rebinding every compound assignment.
pub fn kotlin_cfg_default<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    skeleton: &FlowSkeleton<'db>,
) -> Cfg<'db> {
    let infer = InferenceResult::empty();
    let flow = TypedFlow::new(skeleton, &infer);
    kotlin_cfg(bwsm, &|_, _| true, flow, &KotlinInputs::default())
}

/// Build a Kotlin [`Cfg`] with explicit inference, inputs, and rebind predicate.
pub fn kotlin_cfg_with<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    skeleton: &FlowSkeleton<'db>,
    infer: &InferenceResult<'db>,
    inputs: &KotlinInputs<'db>,
    assignment_rebinds: &dyn Fn(ExprId<'db>, BindingId<'db>) -> bool,
) -> Cfg<'db> {
    let flow = TypedFlow::new(skeleton, infer);
    kotlin_cfg(bwsm, assignment_rebinds, flow, inputs)
}

/// Find the binding with `name` in `bwsm`.
pub fn binding_named<'db>(bwsm: &BodyWithSourceMap<'db>, name: &str) -> BindingId<'db> {
    bwsm.body
        .bindings
        .iter()
        .find(|(_, b)| b.name.as_str() == name)
        .map(|(id, _)| id)
        .unwrap_or_else(|| panic!("binding `{name}` not found"))
}

/// Collect the names of a set of bindings in sorted order.
pub fn sorted_binding_names<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    bindings: impl IntoIterator<Item = BindingId<'db>>,
) -> Vec<String> {
    let mut names: Vec<_> = bindings
        .into_iter()
        .map(|b| bwsm.body.bindings[b].name.to_string())
        .collect();
    names.sort();
    names
}

/// Collect the names of all bindings in `set`.
pub fn binding_name_set<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    set: &FxHashSet<BindingId<'db>>,
) -> Vec<String> {
    sorted_binding_names(bwsm, set.iter().copied())
}
