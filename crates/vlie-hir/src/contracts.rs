// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source Kotlin `contract { ... }` block reader.
//!
//! Extracts normalized [`vlie_def::ContractEffect`]s from the leading
//! `kotlin.contracts.contract { ... }` statement of a Kotlin function or property getter body.
//! Files that neither import `kotlin.contracts` nor qualify
//! `kotlin.contracts` return empty without triggering a full parse.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_common::Language;
use vlie_def::queries::item_tree;
use vlie_def::{
    ClassWalkEvent, ContractCond, ContractEffect, ContractParam, ContractReturn, ImportItem,
    InvocationKind, Item, ItemTree, Name, walk_class,
};
use vlie_salsa::BodyOwner;

use crate::{BindingId, Body, BodyScopes, Expr, ExprId, FunctionLoc, LiteralKind, Pat, Stmt};

/// Recursion cap when parsing nested `&&`/`||`/`!` contract expressions
/// (`REQ-9889`).
const MAX_CONTRACT_DEPTH: u32 = 64;

/// Set the LRU capacity for `function_contract` and its file pre-check.
pub(crate) fn set_memo_capacity(db: &mut dyn vlie_salsa::Db, cap: usize) {
    function_contract::set_lru_capacity(db, cap);
    file_has_contract_candidate::set_lru_capacity(db, cap);
}

/// Fast per-file pre-check memoized once per revision so [`file_contracts`]
/// and [`function_contract`] never re-scan file text once per function.
///
/// Resilient to whitespace, newlines, or comments between `kotlin`, `.`, and
/// `contracts` in a qualified `kotlin.contracts.contract { ... }` call.
#[salsa::tracked(lru = 128, returns(copy))]
fn file_has_contract_candidate(db: &dyn vlie_salsa::Db, file: vlie_salsa::SourceFile) -> bool {
    if !matches!(file.language(db), Language::Kotlin | Language::KotlinScript) {
        return false;
    }
    let content = file.content(db);
    if !content.contains("contract") {
        return false;
    }
    let tree = item_tree(db, file);
    allows_unqualified_contract(tree, None)
        || (content.contains("contracts") && content.contains("kotlin"))
}

/// Extract normalized Kotlin contract effects for every declared block-body
/// function and property getter in `file`, in item-tree declaration order.
///
/// Uses the same `kotlin.contracts` / unqualified-import guard as
/// [`function_contract`] so Kotlin files that merely mention `"contract"` in
/// comments or unrelated identifiers return empty after reading only the diet
/// [`ItemTree`], without triggering a full parse or body lowering. Walks only
/// declared top-level functions, class methods, and property getters (never
/// local or anonymous classes inside bodies), so body-only edits that add inner
/// classes do not perturb the returned surface.
pub fn file_contracts(
    db: &dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
) -> Box<[Arc<[ContractEffect]>]> {
    if !file_has_contract_candidate(db, file) {
        return Box::default();
    }
    let tree = item_tree(db, file);
    let file_id = file.file_id(db);
    let mut contracts = Vec::new();
    for (index, item) in tree.items.iter().enumerate() {
        let loc = vlie_def::ItemLoc::top_level(index as u32);
        match item {
            Item::Function(f) if f.has_body && !f.has_expression_body => {
                let func = FunctionLoc::of_member(db, file_id, loc, 0);
                contracts.push(function_contract(db, func));
            }
            Item::Property(p) if p.accessors.iter().any(|a| !a.setter && a.has_body) => {
                let getter = FunctionLoc::accessor(db, file_id, loc, 0, false);
                contracts.push(function_contract(db, getter));
            }
            Item::Class(class) => {
                collect_class_contracts(db, file_id, class, loc, &mut contracts);
            }
            _ => {}
        }
    }
    contracts.into_boxed_slice()
}

fn collect_class_contracts(
    db: &dyn vlie_salsa::Db,
    file_id: vlie_salsa::FileId,
    root_class: &vlie_def::ClassItem,
    root_loc: vlie_def::ItemLoc,
    out: &mut Vec<Arc<[ContractEffect]>>,
) {
    for event in walk_class(root_class, root_loc) {
        let ClassWalkEvent::Member {
            loc, index, member, ..
        } = event
        else {
            continue;
        };
        if member.is_generated() {
            continue;
        }
        match member {
            vlie_def::MemberItem::Method(f) if f.has_body && !f.has_expression_body => {
                let func = FunctionLoc::of_member(db, file_id, loc, index);
                out.push(function_contract(db, func));
            }
            vlie_def::MemberItem::Property(p)
                if p.accessors.iter().any(|a| !a.setter && a.has_body) =>
            {
                let getter = FunctionLoc::accessor(db, file_id, loc, index, false);
                out.push(function_contract(db, getter));
            }
            _ => {}
        }
    }
}

/// Extract normalized Kotlin contract effects from the leading
/// `contract { ... }` block of `func`, if it is a source Kotlin function with
/// a block body, or a source property getter with a body.
///
/// Backdates across body edits that leave the contract unchanged because the
/// returned slice compares structurally.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn function_contract<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
) -> Arc<[ContractEffect]> {
    if func.inner_path(db).is_some() {
        return Arc::from([]);
    }
    let Some(source_file) = db.lookup_file(func.file(db)) else {
        return Arc::from([]);
    };
    if !file_has_contract_candidate(db, source_file) {
        return Arc::from([]);
    }
    let tree = item_tree(db, source_file);
    let (name, has_ext_receiver) = match func.owner(db) {
        BodyOwner::Member(_) => {
            let Some(item) = func.function_item(db, tree) else {
                return Arc::from([]);
            };
            if !item.has_body || item.has_expression_body {
                return Arc::from([]);
            }
            (item.name.as_str(), item.receiver_type.is_some())
        }
        BodyOwner::Accessor { setter: false, .. } => {
            let Some(item) = func.property_item(db, tree) else {
                return Arc::from([]);
            };
            if !item.accessors.iter().any(|a| !a.setter && a.has_body) {
                return Arc::from([]);
            }
            (item.name.as_str(), item.receiver_type.is_some())
        }
        _ => return Arc::from([]),
    };

    let allows_bare = allows_unqualified_contract(tree, func.item_loc(db));

    let bwsm = crate::function_body(db, func);
    let body = &bwsm.body;
    let scopes = &bwsm.scopes;
    let Some(body_expr) = body.body_expr else {
        return Arc::from([]);
    };
    let Some(first_expr) = first_block_expr(body, body_expr).and_then(|e| body.unannotated(e))
    else {
        return Arc::from([]);
    };
    let Expr::Call {
        receiver,
        method_name,
        args,
        ..
    } = &body.exprs[first_expr]
    else {
        return Arc::from([]);
    };

    let is_contract_call = match receiver {
        None => {
            allows_bare
                && method_name.as_str() == "contract"
                && scopes
                    .bindings_named(scopes.scope_of(first_expr), "contract")
                    .next()
                    .is_none()
        }
        Some(recv) => {
            method_name.as_str() == "contract"
                && path_matches(body, *recv, &["kotlin", "contracts"])
        }
    };
    if !is_contract_call || args.len() != 1 {
        return Arc::from([]);
    }

    let Some(lambda_expr) = body.unannotated(args[0]) else {
        return Arc::from([]);
    };
    let Expr::Lambda {
        params: lambda_params,
        body: lambda_body,
        ..
    } = &body.exprs[lambda_expr]
    else {
        return Arc::from([]);
    };
    if !lambda_params.is_empty() {
        return Arc::from([]);
    }

    let mut param_map: FxHashMap<BindingId<'db>, usize> =
        FxHashMap::with_capacity_and_hasher(body.params.len(), Default::default());
    for (idx, &pat_id) in body.params.iter().enumerate() {
        if let Pat::Bind { binding, .. } = body.pats[pat_id] {
            param_map.insert(binding, idx);
        }
    }

    let enclosing_class_name = func
        .item_loc(db)
        .and_then(|loc| vlie_def::navigate_class_item(tree, loc))
        .and_then(|class| class.name.as_ref().map(Name::as_str));

    let reader = ContractReader {
        body,
        scopes,
        param_map,
        has_ext_receiver,
        func_name: name,
        enclosing_class_name,
    };

    let mut effects = Vec::new();
    match &body.exprs[*lambda_body] {
        Expr::Block { stmts, tail, .. } => {
            for &stmt in stmts.iter() {
                if let Stmt::Expr(expr) = body.stmts[stmt]
                    && let Some(effect) = reader.parse_effect(expr)
                {
                    effects.push(effect);
                }
            }
            if let Some(tail_expr) = *tail
                && let Some(effect) = reader.parse_effect(tail_expr)
            {
                effects.push(effect);
            }
        }
        _ => {
            if let Some(effect) = reader.parse_effect(*lambda_body) {
                effects.push(effect);
            }
        }
    }
    Arc::from(effects)
}

/// Whether unqualified `contract { ... }` resolves to
/// `kotlin.contracts.contract` in `tree` at `loc`. Aliased imports (`import
/// kotlin.contracts.contract as c`) are ignored to match kotlinc, which
/// recognizes only a call named `contract`.
fn allows_unqualified_contract(tree: &ItemTree, loc: Option<&vlie_def::ItemLoc>) -> bool {
    if loc.is_some_and(|loc| member_shadows_contract(tree, loc)) {
        return false;
    }
    let in_contracts_pkg = tree
        .package
        .as_ref()
        .is_some_and(|p| segments_eq(p.segments(), &["kotlin", "contracts"]));
    if in_contracts_pkg {
        return true;
    }

    let shadowed_top_level = tree.items.iter().any(|item| match item {
        Item::Function(f) => f.name.as_str() == "contract",
        Item::Property(p) => p.name.as_str() == "contract",
        Item::Class(c) => c.name.as_ref().is_some_and(|n| n.as_str() == "contract"),
        Item::TypeAlias(ta) => ta.name.as_str() == "contract",
        _ => false,
    });

    let shadowed_by_named_import = tree.imports.iter().any(|import| match import {
        ImportItem::Named { path, alias } => {
            let imported_name = alias
                .as_ref()
                .map(Name::as_str)
                .or_else(|| path.last().map(Name::as_str));
            imported_name == Some("contract")
                && !segments_eq(path, &["kotlin", "contracts", "contract"])
        }
        _ => false,
    });

    tree.imports.iter().any(|import| match import {
        ImportItem::Named { path, alias } => {
            alias.is_none() && segments_eq(path, &["kotlin", "contracts", "contract"])
        }
        ImportItem::Star { path } => {
            !shadowed_top_level
                && !shadowed_by_named_import
                && segments_eq(path, &["kotlin", "contracts"])
        }
        _ => false,
    })
}

/// Whether an enclosing class (or its companion object / outer receiver chain)
/// declares a member function, property, or nested type named `contract` that
/// shadows `kotlin.contracts.contract`.
fn member_shadows_contract(tree: &ItemTree, loc: &vlie_def::ItemLoc) -> bool {
    let Some(Item::Class(top)) = tree.items.get(loc.top_level as usize) else {
        return false;
    };
    let mut chain: Vec<&vlie_def::ClassItem> = Vec::with_capacity(loc.nesting.len() + 1);
    let mut current: &vlie_def::ClassItem = top;
    chain.push(current);
    for &idx in loc.nesting.iter() {
        let Some(vlie_def::MemberItem::Nested(next)) = current.members.get(idx as usize) else {
            return false;
        };
        current = next;
        chain.push(current);
    }
    let mut has_instance_receiver = true;
    for &class in chain.iter().rev() {
        let in_receiver_scope = has_instance_receiver
            || matches!(
                class.kind,
                vlie_def::ClassKind::Object | vlie_def::ClassKind::CompanionObject
            );
        let shadowed = class.members.iter().any(|member| match member {
            vlie_def::MemberItem::Method(f) => in_receiver_scope && f.name.as_str() == "contract",
            vlie_def::MemberItem::Property(p) => in_receiver_scope && p.name.as_str() == "contract",
            vlie_def::MemberItem::Nested(nested) => {
                nested.name.as_ref().is_some_and(|n| n.as_str() == "contract")
                    || (nested.kind == vlie_def::ClassKind::CompanionObject
                        && nested.members.iter().any(|m| match m {
                            vlie_def::MemberItem::Method(f) => f.name.as_str() == "contract",
                            vlie_def::MemberItem::Property(p) => p.name.as_str() == "contract",
                            vlie_def::MemberItem::Nested(c) => {
                                c.name.as_ref().is_some_and(|n| n.as_str() == "contract")
                            }
                            _ => false,
                        }))
            }
            _ => false,
        });
        if shadowed {
            return true;
        }
        has_instance_receiver &= class.modifiers.contains(vlie_def::Modifiers::INNER);
    }
    false
}

fn segments_eq(segments: &[Name], expected: &[&str]) -> bool {
    segments.len() == expected.len()
        && segments
            .iter()
            .zip(expected)
            .all(|(seg, exp)| seg.as_str() == *exp)
}

fn first_block_expr<'db>(body: &Body<'db>, expr: ExprId<'db>) -> Option<ExprId<'db>> {
    let Expr::Block { stmts, tail, .. } = &body.exprs[expr] else {
        return None;
    };
    if let Some(&first_stmt) = stmts.first() {
        match body.stmts[first_stmt] {
            Stmt::Expr(e) => Some(e),
            Stmt::Let { .. } => None,
        }
    } else {
        *tail
    }
}

fn path_matches<'db>(body: &Body<'db>, expr: ExprId<'db>, expected: &[&str]) -> bool {
    let mut parts = Vec::new();
    let Some(mut cur) = body.unannotated(expr) else {
        return false;
    };
    loop {
        match &body.exprs[cur] {
            Expr::FieldAccess { receiver, name } => {
                parts.push(name.as_str());
                let Some(next) = body.unannotated(*receiver) else {
                    return false;
                };
                cur = next;
            }
            Expr::Path(path) => {
                for seg in path.segments.iter().rev() {
                    parts.push(seg.as_str());
                }
                break;
            }
            _ => return false,
        }
        if parts.len() > expected.len() {
            return false;
        }
    }
    parts.len() == expected.len()
        && parts
            .iter()
            .rev()
            .zip(expected)
            .all(|(actual, exp)| actual == exp)
}

fn is_none_or_this<'db>(body: &Body<'db>, receiver: Option<ExprId<'db>>) -> bool {
    match receiver {
        None => true,
        Some(recv) => body
            .unannotated(recv)
            .is_some_and(|inner| matches!(body.exprs[inner], Expr::This { .. })),
    }
}

struct ContractReader<'a, 'db> {
    body: &'a Body<'db>,
    scopes: &'a BodyScopes<'db>,
    param_map: FxHashMap<BindingId<'db>, usize>,
    has_ext_receiver: bool,
    func_name: &'a str,
    enclosing_class_name: Option<&'a str>,
}

impl<'a, 'db> ContractReader<'a, 'db> {
    fn parse_effect(&self, expr: ExprId<'db>) -> Option<ContractEffect> {
        let expr = self.body.unannotated(expr)?;
        let Expr::Call {
            receiver,
            method_name,
            args,
            arg_names,
            ..
        } = &self.body.exprs[expr]
        else {
            return None;
        };

        match method_name.as_str() {
            "callsInPlace" if is_none_or_this(self.body, *receiver) => {
                self.parse_calls_in_place(args, arg_names)
            }
            "implies" if args.len() == 1 => {
                let outcome = self.parse_returns((*receiver)?)?;
                let conclusion = self.parse_cond(args[0], 0)?;
                Some(ContractEffect::ReturnsImplies {
                    outcome,
                    conclusion,
                })
            }
            _ => None,
        }
    }

    fn parse_calls_in_place(
        &self,
        args: &[ExprId<'db>],
        arg_names: &[Option<smol_str::SmolStr>],
    ) -> Option<ContractEffect> {
        if args.is_empty() || args.len() > 2 {
            return None;
        }
        let mut lambda_expr = None;
        let mut kind_expr = None;
        for (idx, &arg) in args.iter().enumerate() {
            match arg_names.get(idx).and_then(|n| n.as_deref()) {
                Some("lambda") => {
                    if lambda_expr.replace(arg).is_some() {
                        return None;
                    }
                }
                Some("kind") => {
                    if kind_expr.replace(arg).is_some() {
                        return None;
                    }
                }
                Some(_) => return None,
                None if idx == 0 => {
                    if lambda_expr.replace(arg).is_some() {
                        return None;
                    }
                }
                None if idx == 1 => {
                    if kind_expr.replace(arg).is_some() {
                        return None;
                    }
                }
                None => return None,
            }
        }
        let param = self.parse_param(lambda_expr?)?;
        let kind = match kind_expr {
            None => None,
            Some(expr) => self.parse_invocation_kind(expr)?,
        };
        Some(ContractEffect::CallsInPlace { param, kind })
    }

    /// Returns `Some(Some(kind))` for `EXACTLY_ONCE`/`AT_LEAST_ONCE`/`AT_MOST_ONCE`,
    /// `Some(None)` for `UNKNOWN`, and `None` for any unrecognized expression.
    fn parse_invocation_kind(&self, expr: ExprId<'db>) -> Option<Option<InvocationKind>> {
        let expr = self.body.unannotated(expr)?;
        let name = match &self.body.exprs[expr] {
            Expr::FieldAccess { name, .. } => name.as_str(),
            Expr::Path(path) => path.segments.last()?.as_str(),
            _ => return None,
        };
        match name {
            "EXACTLY_ONCE" => Some(Some(InvocationKind::ExactlyOnce)),
            "AT_LEAST_ONCE" => Some(Some(InvocationKind::AtLeastOnce)),
            "AT_MOST_ONCE" => Some(Some(InvocationKind::Optional)),
            "UNKNOWN" => Some(None),
            _ => None,
        }
    }

    fn parse_returns(&self, expr: ExprId<'db>) -> Option<ContractReturn> {
        let expr = self.body.unannotated(expr)?;
        let Expr::Call {
            receiver,
            method_name,
            args,
            ..
        } = &self.body.exprs[expr]
        else {
            return None;
        };
        if !is_none_or_this(self.body, *receiver) {
            return None;
        }
        match method_name.as_str() {
            "returns" => match &args[..] {
                [] => Some(ContractReturn::Normal),
                [arg] => {
                    let arg = self.body.unannotated(*arg)?;
                    match &self.body.exprs[arg] {
                        Expr::Literal(lit) => match lit.kind {
                            LiteralKind::Bool(true) => Some(ContractReturn::True),
                            LiteralKind::Bool(false) => Some(ContractReturn::False),
                            LiteralKind::Null => Some(ContractReturn::Null),
                            _ => None,
                        },
                        _ => None,
                    }
                }
                _ => None,
            },
            "returnsNotNull" if args.is_empty() => Some(ContractReturn::NotNull),
            _ => None,
        }
    }

    fn parse_cond(&self, expr: ExprId<'db>, depth: u32) -> Option<ContractCond> {
        if depth >= MAX_CONTRACT_DEPTH {
            return None;
        }
        let expr = self.body.unannotated(expr)?;
        match &self.body.exprs[expr] {
            Expr::BinaryOp {
                lhs,
                rhs,
                op: crate::BinaryOp::And,
            } => Some(ContractCond::And(Box::new([
                self.parse_cond(*lhs, depth + 1)?,
                self.parse_cond(*rhs, depth + 1)?,
            ]))),
            Expr::BinaryOp {
                lhs,
                rhs,
                op: crate::BinaryOp::Or,
            } => Some(ContractCond::Or(Box::new([
                self.parse_cond(*lhs, depth + 1)?,
                self.parse_cond(*rhs, depth + 1)?,
            ]))),
            Expr::UnaryOp {
                expr: inner,
                op: crate::UnaryOp::Not,
            } => Some(ContractCond::Not(Box::new(
                self.parse_cond(*inner, depth + 1)?,
            ))),
            Expr::Call {
                receiver: Some(lhs),
                method_name,
                args,
                ..
            } => match (method_name.as_str(), &args[..]) {
                ("and", [rhs]) => Some(ContractCond::And(Box::new([
                    self.parse_cond(*lhs, depth + 1)?,
                    self.parse_cond(*rhs, depth + 1)?,
                ]))),
                ("or", [rhs]) => Some(ContractCond::Or(Box::new([
                    self.parse_cond(*lhs, depth + 1)?,
                    self.parse_cond(*rhs, depth + 1)?,
                ]))),
                ("not", []) => Some(ContractCond::Not(Box::new(
                    self.parse_cond(*lhs, depth + 1)?,
                ))),
                _ => None,
            },
            Expr::BinaryOp {
                lhs,
                rhs,
                op:
                    op @ (crate::BinaryOp::Eq
                    | crate::BinaryOp::Ne
                    | crate::BinaryOp::RefEq
                    | crate::BinaryOp::RefNe),
            } => {
                let param = if self.is_null(*rhs) {
                    self.parse_param(*lhs)?
                } else if self.is_null(*lhs) {
                    self.parse_param(*rhs)?
                } else {
                    return None;
                };
                let negated = matches!(op, crate::BinaryOp::Ne | crate::BinaryOp::RefNe);
                Some(ContractCond::IsNull { param, negated })
            }
            Expr::TypeCheck {
                expr: operand,
                target_type,
                negated,
                ..
            } => {
                let param = self.parse_param(*operand)?;
                Some(ContractCond::IsType {
                    param,
                    target_type: Box::new(target_type.clone()),
                    negated: *negated,
                })
            }
            _ => self.parse_param(expr).map(ContractCond::BoolParam),
        }
    }

    fn is_null(&self, expr: ExprId<'db>) -> bool {
        self.body.unannotated(expr).is_some_and(|expr| {
            matches!(
                &self.body.exprs[expr],
                Expr::Literal(lit) if matches!(lit.kind, LiteralKind::Null)
            )
        })
    }

    fn parse_param(&self, expr: ExprId<'db>) -> Option<ContractParam> {
        let expr = self.body.unannotated(expr)?;
        match &self.body.exprs[expr] {
            Expr::LocalRef(binding) => self
                .param_map
                .get(binding)
                .copied()
                .map(ContractParam::Value),
            Expr::Path(path) if path.segments.len() == 1 => self
                .scopes
                .local_named(expr, path.segments[0].as_str())
                .and_then(|binding| self.param_map.get(&binding).copied())
                .map(ContractParam::Value),
            Expr::This {
                qualifier: Some(qualifier),
            } => {
                // Inside `contract { ... }`, unqualified `this` is `ContractBuilder`;
                // the function's extension or dispatch receiver must be qualified.
                let matches_receiver = if self.has_ext_receiver {
                    qualifier.as_str() == self.func_name
                } else {
                    self.enclosing_class_name == Some(qualifier.as_str())
                };
                matches_receiver.then_some(ContractParam::Receiver)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use vlie_def::{
        ContractCond, ContractEffect, ContractParam, ContractReturn, InvocationKind, TypeRef,
    };
    use vlie_salsa::{BodyOwner, TestDb};

    use super::function_contract;

    fn effects_of(source: &str) -> Vec<ContractEffect> {
        let (mut db, file) = TestDb::single_kotlin(source);
        db.seal_workspace();
        let db = db.db();
        let func = crate::file_functions(db, file)[0];
        function_contract(db, func).to_vec()
    }

    #[test]
    fn reads_returns_implies_and_calls_in_place_from_source() {
        let source = "\
import kotlin.contracts.*

class Foo

@OptIn(ExperimentalContracts::class)
fun checkAll(x: Any?, cond: Boolean, block: () -> Unit): Boolean {
    contract {
        returns() implies (x is Foo && cond)
        returns(true) implies (x != null)
        returnsNotNull() implies (x !is String)
        callsInPlace(block, InvocationKind.EXACTLY_ONCE)
    }
    block()
    return x != null
}";
        let (mut db, file) = TestDb::single_kotlin(source);
        db.seal_workspace();
        let db = db.db();
        let tree = vlie_def::queries::item_tree(db, file);
        let func = crate::file_functions(db, file)
            .into_iter()
            .find(|f| {
                f.function_item(db, tree)
                    .is_some_and(|item| item.name.as_str() == "checkAll")
            })
            .expect("checkAll function");
        let effects = function_contract(db, func);
        assert_eq!(effects.len(), 4);
        assert!(matches!(
            &effects[0],
            ContractEffect::ReturnsImplies {
                outcome: ContractReturn::Normal,
                conclusion: ContractCond::And(ops),
            } if matches!(
                &ops[..],
                [
                    ContractCond::IsType {
                        param: ContractParam::Value(0),
                        target_type,
                        negated: false,
                    },
                    ContractCond::BoolParam(ContractParam::Value(1)),
                ] if matches!(target_type.as_ref(), TypeRef::Named { name, .. } if name.as_str() == "Foo")
            )
        ));
        assert_eq!(
            effects[1],
            ContractEffect::ReturnsImplies {
                outcome: ContractReturn::True,
                conclusion: ContractCond::IsNull {
                    param: ContractParam::Value(0),
                    negated: true,
                },
            }
        );
        assert!(matches!(
            &effects[2],
            ContractEffect::ReturnsImplies {
                outcome: ContractReturn::NotNull,
                conclusion: ContractCond::IsType {
                    param: ContractParam::Value(0),
                    negated: true,
                    ..
                },
            }
        ));
        assert_eq!(
            effects[3],
            ContractEffect::CallsInPlace {
                param: ContractParam::Value(2),
                kind: Some(InvocationKind::ExactlyOnce),
            }
        );
    }

    #[test]
    fn reads_receiver_contract_and_qualified_contract_call() {
        let source = "\
fun CharSequence?.isNotNull(): Boolean {
    kotlin.contracts.contract {
        returns(true) implies (this@isNotNull != null)
    }
    return this != null
}";
        let effects = effects_of(source);
        assert_eq!(
            effects,
            vec![ContractEffect::ReturnsImplies {
                outcome: ContractReturn::True,
                conclusion: ContractCond::IsNull {
                    param: ContractParam::Receiver,
                    negated: true,
                },
            }]
        );
    }

    #[test]
    fn ignores_non_first_statement_and_unimported_contract() {
        let non_first = "\
import kotlin.contracts.*
fun f(x: Any?) {
    val a = 1
    contract { returns() implies (x != null) }
}";
        assert!(effects_of(non_first).is_empty());

        let unimported = "\
fun contract(block: () -> Unit) {}
fun f(x: Any?) {
    contract { returns() implies (x != null) }
}";
        assert!(effects_of(unimported).is_empty());

        let aliased = "\
import kotlin.contracts.contract as c
fun f(x: Any?) {
    c { returns() implies (x != null) }
}";
        assert!(effects_of(aliased).is_empty());
    }

    #[test]
    fn reads_returns_null_and_class_member_this_contract() {
        let source = "\
import kotlin.contracts.*
open class Base {
    fun isSub(): Boolean {
        contract { returns(true) implies (this@Base is Sub) }
        return this is Sub
    }
    fun nullWhenSub(x: Any?): Int? {
        contract { returns(null) implies (x is Sub) }
        return if (x is Sub) null else 1
    }
}
class Sub : Base()";
        let (mut db, file) = TestDb::single_kotlin(source);
        db.seal_workspace();
        let db = db.db();
        let tree = vlie_def::queries::item_tree(db, file);
        let find = |name: &str| {
            crate::file_functions(db, file)
                .into_iter()
                .find(|f| {
                    f.function_item(db, tree)
                        .is_some_and(|item| item.name.as_str() == name)
                })
                .expect(name)
        };
        assert!(matches!(
            &*function_contract(db, find("isSub")),
            [ContractEffect::ReturnsImplies {
                outcome: ContractReturn::True,
                conclusion: ContractCond::IsType {
                    param: ContractParam::Receiver,
                    negated: false,
                    ..
                },
            }]
        ));
        assert!(matches!(
            &*function_contract(db, find("nullWhenSub")),
            [ContractEffect::ReturnsImplies {
                outcome: ContractReturn::Null,
                conclusion: ContractCond::IsType {
                    param: ContractParam::Value(0),
                    negated: false,
                    ..
                },
            }]
        ));
    }

    #[test]
    fn body_edit_outside_contract_preserves_effects_and_contract_edit_updates_them() {
        let before = "\
import kotlin.contracts.*
fun f(x: Any?) {
    contract { returns() implies (x != null) }
    if (x == null) throw IllegalArgumentException()
}";
        let (mut db, file) = TestDb::single_kotlin(before);
        db.seal_workspace();
        let first = {
            let func = crate::file_functions(db.db(), file)[0];
            function_contract(db.db(), func)
        };
        assert_eq!(
            &*first,
            &[ContractEffect::ReturnsImplies {
                outcome: ContractReturn::Normal,
                conclusion: ContractCond::IsNull {
                    param: ContractParam::Value(0),
                    negated: true,
                },
            }]
        );

        let body_edited = "\
import kotlin.contracts.*
fun f(x: Any?) {
    contract { returns() implies (x != null) }
    if (x == null) error(\"null\")
}";
        db.set_file_text(file, body_edited);
        let after_body_edit = {
            let func = crate::file_functions(db.db(), file)[0];
            function_contract(db.db(), func)
        };
        assert_eq!(first, after_body_edit);

        let contract_edited = "\
import kotlin.contracts.*
fun f(x: Any?) {
    contract { returns() implies (x is String) }
    if (x !is String) error(\"not string\")
}";
        db.set_file_text(file, contract_edited);
        let after_contract_edit = {
            let func = crate::file_functions(db.db(), file)[0];
            function_contract(db.db(), func)
        };
        assert_ne!(first, after_contract_edit);
        assert!(matches!(
            &after_contract_edit[..],
            [ContractEffect::ReturnsImplies {
                outcome: ContractReturn::Normal,
                conclusion: ContractCond::IsType {
                    param: ContractParam::Value(0),
                    negated: false,
                    ..
                },
            }]
        ));
    }
    #[test]
    fn getter_body_edit_preserves_effects_and_contract_edit_updates_them() {
        let before = "import kotlin.contracts.*
val Any.isText: Boolean
    get() {
        contract { returns(true) implies (this@isText is String) }
        return this is String
    }";
        let (mut db, file) = TestDb::single_kotlin(before);
        db.seal_workspace();
        let effects = |db: &dyn vlie_salsa::Db| {
            let getter = crate::file_functions(db, file)
                .into_iter()
                .find(|f| matches!(f.owner(db), BodyOwner::Accessor { setter: false, .. }))
                .expect("getter");
            function_contract(db, getter)
        };
        let first = effects(db.db());
        assert!(matches!(
            &*first,
            [ContractEffect::ReturnsImplies {
                outcome: ContractReturn::True,
                ..
            }]
        ));
        let body_edited = before.replace("return this is String", "return (this is String)");
        db.set_file_text(file, &body_edited);
        assert_eq!(first, effects(db.db()));
        let contract_edited = body_edited.replace("returns(true)", "returns(false)");
        db.set_file_text(file, &contract_edited);
        assert!(matches!(
            &*effects(db.db()),
            [ContractEffect::ReturnsImplies {
                outcome: ContractReturn::False,
                ..
            }]
        ));
    }

    #[test]
    fn contract_with_newline_in_kotlin_contracts_qualifier_decodes() {
        let source = "\
fun check(x: Any?) {
    kotlin
        .contracts
        .contract {
            returns() implies (x != null)
        }
    if (x == null) throw IllegalArgumentException()
}";
        let expected = vec![ContractEffect::ReturnsImplies {
            outcome: ContractReturn::Normal,
            conclusion: ContractCond::IsNull {
                param: ContractParam::Value(0),
                negated: true,
            },
        }];
        let (mut db, file) = TestDb::single_kotlin(source);
        db.seal_workspace();
        let db = db.db();
        let func = crate::file_functions(db, file)[0];
        assert_eq!(function_contract(db, func).to_vec(), expected);
        let all = super::file_contracts(db, file);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].to_vec(), expected);
    }

    #[test]
    fn member_contract_function_shadows_unqualified_kotlin_contract() {
        let source = "\
import kotlin.contracts.*
class Custom {
    fun contract(block: () -> Unit) {}
    fun check(x: Any?) {
        contract {
            returns() implies (x != null)
        }
    }
}";
        let (mut db, file) = TestDb::single_kotlin(source);
        db.seal_workspace();
        let db = db.db();
        let tree = vlie_def::queries::item_tree(db, file);
        let check = crate::file_functions(db, file)
            .into_iter()
            .find(|f| {
                f.function_item(db, tree)
                    .is_some_and(|item| item.name.as_str() == "check")
            })
            .expect("check method");
        assert!(function_contract(db, check).is_empty());
    }

    #[test]
    fn enclosing_object_property_nested_class_and_named_import_shadow_contract() {
        let check_effects = |source: &str| {
            let (mut db, file) = TestDb::single_kotlin(source);
            db.seal_workspace();
            let db = db.db();
            let tree = vlie_def::queries::item_tree(db, file);
            let check = crate::file_functions(db, file)
                .into_iter()
                .find(|f| {
                    f.function_item(db, tree)
                        .is_some_and(|item| item.name.as_str() == "check")
                })
                .expect("check method");
            function_contract(db, check).to_vec()
        };

        // Enclosing `object` stays in scope across multiple non-`inner` classes.
        let object_across_nested = "\
import kotlin.contracts.*
object Outer {
    fun contract(block: () -> Unit) {}
    class Mid {
        class Leaf {
            fun check(x: Any?) {
                contract { returns() implies (x != null) }
            }
        }
    }
}";
        assert!(check_effects(object_across_nested).is_empty());

        // Ordinary enclosing class's instance method does NOT shadow inside non-`inner` nested class.
        let non_inner_no_shadow = "\
import kotlin.contracts.*
class Outer {
    fun contract(block: () -> Unit) {}
    class Nested {
        fun check(x: Any?) {
            contract { returns() implies (x != null) }
        }
    }
}";
        assert_eq!(check_effects(non_inner_no_shadow).len(), 1);

        // Member property named `contract` shadows unqualified `contract`.
        let member_prop = "\
import kotlin.contracts.*
class Custom {
    val contract: (() -> Unit) -> Unit = {}
    fun check(x: Any?) {
        contract { returns() implies (x != null) }
    }
}";
        assert!(check_effects(member_prop).is_empty());

        // Nested class named `contract` shadows even inside a non-`inner` sibling class.
        let nested_class = "\
import kotlin.contracts.*
class Outer {
    class contract(block: () -> Unit)
    class Nested {
        fun check(x: Any?) {
            contract { returns() implies (x != null) }
        }
    }
}";
        assert!(check_effects(nested_class).is_empty());

        // Top-level property and class named `contract` shadow star import.
        let top_prop = "\
import kotlin.contracts.*
val contract: (() -> Unit) -> Unit = {}
fun check(x: Any?) {
    contract { returns() implies (x != null) }
}";
        assert!(check_effects(top_prop).is_empty());

        let top_class = "\
import kotlin.contracts.*
class contract(block: () -> Unit)
fun check(x: Any?) {
    contract { returns() implies (x != null) }
}";
        assert!(check_effects(top_class).is_empty());

        // Explicit named or aliased import of `contract` disqualifies `import kotlin.contracts.*`.
        let named_import = "\
import other.contract
import kotlin.contracts.*
fun check(x: Any?) {
    contract { returns() implies (x != null) }
}";
        assert!(check_effects(named_import).is_empty());

        let aliased_import = "\
import other.foo as contract
import kotlin.contracts.*
fun check(x: Any?) {
    contract { returns() implies (x != null) }
}";
        assert!(check_effects(aliased_import).is_empty());
    }
}
