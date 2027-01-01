// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source Kotlin `contract { ... }` block reader.
//!
//! Extracts normalized [`vlie_declaration_types::ContractEffect`]s from the leading
//! `kotlin.contracts.contract { ... }` statement of a Kotlin function or property getter body.
//! Files that neither import `kotlin.contracts` nor qualify
//! `kotlin.contracts` return empty without triggering a full parse.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_core::Language;
use vlie_item_tree::queries::item_tree;
use vlie_declaration_index::{ClassWalkEvent, walk_class};
use vlie_declaration_types::{ContractCond, ContractEffect, ContractParam, ContractReturn};
use vlie_item_tree::{ImportItem, Item, ItemTree, Name};
use vlie_binary_declarations::InvocationKind;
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
        let loc = vlie_declaration_types::ItemLoc::top_level(index as u32);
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
    root_class: &vlie_item_tree::ClassItem,
    root_loc: vlie_declaration_types::ItemLoc,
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
            vlie_item_tree::MemberItem::Method(f) if f.has_body && !f.has_expression_body => {
                let func = FunctionLoc::of_member(db, file_id, loc, index);
                out.push(function_contract(db, func));
            }
            vlie_item_tree::MemberItem::Property(p)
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
        .and_then(|loc| vlie_declaration_index::navigate_class_item(tree, loc))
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
fn allows_unqualified_contract(tree: &ItemTree, loc: Option<&vlie_declaration_types::ItemLoc>) -> bool {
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
        Item::Function(f) => function_shadows_contract(f),
        Item::Property(p) => property_shadows_contract(p),
        Item::Class(c) => class_shadows_contract(c),
        Item::TypeAlias(ta) => typealias_shadows_contract(ta),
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

/// Whether `params` can accept a single lambda argument (`contract { ... }`)
/// at the pre-resolution `ItemTree` level.
fn params_accept_one_arg(params: &[vlie_item_tree::ParamItem]) -> bool {
    let required = params
        .iter()
        .filter(|p| !p.has_default() && !p.modifiers.contains(vlie_item_tree::Modifiers::VARARG))
        .count();
    let accepts_one = !params.is_empty()
        || params
            .iter()
            .any(|p| p.modifiers.contains(vlie_item_tree::Modifiers::VARARG));
    required <= 1
        && accepts_one
        && params
            .first()
            .is_some_and(|p| !matches!(p.type_ref.unannotated(), vlie_item_tree::TypeRef::Primitive(_)))
}

fn function_shadows_contract(f: &vlie_item_tree::FunctionItem) -> bool {
    f.name.as_str() == "contract" && f.receiver_type.is_none() && params_accept_one_arg(&f.params)
}

fn property_shadows_contract(p: &vlie_item_tree::PropertyItem) -> bool {
    p.name.as_str() == "contract"
        && p.receiver_type.is_none()
        && p.stored_type_ref()
            .or(p.type_ref.as_ref())
            .is_some_and(|ty| {
                matches!(
                    ty.unannotated(),
                    vlie_item_tree::TypeRef::Function {
                        receiver: None,
                        params,
                        ..
                    } if params.len() == 1
                )
            })
}

fn object_has_one_arg_invoke(obj: &vlie_item_tree::ClassItem) -> bool {
    obj.members.iter().any(|m| {
        matches!(
            m,
            vlie_item_tree::MemberItem::Method(f)
                if f.name.as_str() == "invoke"
                    && f.modifiers.contains(vlie_item_tree::Modifiers::OPERATOR)
                    && f.receiver_type.is_none()
                    && params_accept_one_arg(&f.params)
        )
    })
}

fn class_shadows_contract(c: &vlie_item_tree::ClassItem) -> bool {
    if !c.name.as_ref().is_some_and(|n| n.as_str() == "contract") {
        return false;
    }
    match c.kind {
        vlie_item_tree::ClassKind::Class => c.members.iter().any(|m| match m {
            vlie_item_tree::MemberItem::Constructor(ctor) => params_accept_one_arg(&ctor.params),
            vlie_item_tree::MemberItem::Nested(comp)
                if comp.kind == vlie_item_tree::ClassKind::CompanionObject =>
            {
                object_has_one_arg_invoke(comp)
            }
            _ => false,
        }),
        vlie_item_tree::ClassKind::Object => object_has_one_arg_invoke(c),
        _ => false,
    }
}

fn typealias_shadows_contract(ta: &vlie_item_tree::TypeAliasItem) -> bool {
    ta.name.as_str() == "contract"
        && !matches!(
            ta.aliased_type.unannotated(),
            vlie_item_tree::TypeRef::Primitive(_) | vlie_item_tree::TypeRef::Function { .. }
        )
}

/// Whether an enclosing class (or its companion object / outer receiver chain)
/// declares a 1-arg callable member function, function-typed property, nested
/// type, or typealias named `contract` that shadows
/// `kotlin.contracts.contract`.
fn member_shadows_contract(tree: &ItemTree, loc: &vlie_declaration_types::ItemLoc) -> bool {
    let Some(Item::Class(top)) = tree.items.get(loc.top_level as usize) else {
        return false;
    };
    let mut chain: Vec<&vlie_item_tree::ClassItem> = Vec::with_capacity(loc.nesting.len() + 1);
    let mut current: &vlie_item_tree::ClassItem = top;
    chain.push(current);
    for &idx in loc.nesting.iter() {
        let Some(vlie_item_tree::MemberItem::Nested(next)) = current.members.get(idx as usize) else {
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
                vlie_item_tree::ClassKind::Object | vlie_item_tree::ClassKind::CompanionObject
            );
        let shadowed = class.members.iter().any(|member| match member {
            vlie_item_tree::MemberItem::Method(f) => in_receiver_scope && function_shadows_contract(f),
            vlie_item_tree::MemberItem::Property(p) => in_receiver_scope && property_shadows_contract(p),
            vlie_item_tree::MemberItem::TypeAlias(ta) => typealias_shadows_contract(ta),
            vlie_item_tree::MemberItem::Nested(nested) => {
                class_shadows_contract(nested)
                    || (nested.kind == vlie_item_tree::ClassKind::CompanionObject
                        && nested.members.iter().any(|m| match m {
                            vlie_item_tree::MemberItem::Method(f) => function_shadows_contract(f),
                            vlie_item_tree::MemberItem::Property(p) => property_shadows_contract(p),
                            vlie_item_tree::MemberItem::Nested(c) => class_shadows_contract(c),
                            vlie_item_tree::MemberItem::TypeAlias(ta) => typealias_shadows_contract(ta),
                            _ => false,
                        }))
            }
            _ => false,
        });
        if shadowed {
            return true;
        }
        has_instance_receiver &= class.modifiers.contains(vlie_item_tree::Modifiers::INNER);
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
    use vlie_declaration_types::{ContractCond, ContractEffect, ContractParam, ContractReturn};
    use vlie_binary_declarations::InvocationKind;
    use vlie_item_tree::TypeRef;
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
        let tree = vlie_item_tree::queries::item_tree(db, file);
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
        let tree = vlie_item_tree::queries::item_tree(db, file);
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
    fn item_tree_callable_applicability_contract_shadowing() {
        use std::sync::Arc;
        use vlie_item_tree::{ClassItem, ClassKind, ConstructorItem, FileAstId, FunctionItem, ImportItem, Item, ItemTree, MemberItem, Modifiers, Name, ParamItem, PrimitiveType, PropertyItem, TypeAliasItem, TypeRef, Visibility};
        use vlie_declaration_types::ItemLoc;
        use vlie_type_model::Nullability;

        let star_import = || {
            Box::new([ImportItem::Star {
                path: Box::new([Name::new("kotlin"), Name::new("contracts")]),
            }])
        };
        let tree_with = |items: Vec<Item>, imports: Box<[ImportItem]>| ItemTree {
            file: vlie_core::FileId::new(0),
            items: items.into_boxed_slice(),
            imports,
            package: None,
            file_annotations: Box::new([]),
        };
        let param = |name: &str, ty: TypeRef, has_default: bool, modifiers: Modifiers| ParamItem {
            name: Name::new(name),
            type_ref: ty,
            has_default,
            annotations: Box::new([]),
            modifiers,
        };
        let fn_ty = |param_count: usize| TypeRef::Function {
            context: Box::new([]),
            receiver: None,
            params: vec![TypeRef::named([], Name::new("Unit")); param_count].into_boxed_slice(),
            ret: Box::new(TypeRef::named([], Name::new("Unit"))),
            suspend: false,
            nullable: Nullability::NotNull,
        };
        let make_fn = |name: &str,
                       params: Vec<ParamItem>,
                       receiver_type: Option<TypeRef>,
                       modifiers: Modifiers| FunctionItem {
            ast_id: FileAstId(0),
            name: Name::new(name),
            visibility: Visibility::Public,
            modifiers,
            type_params: Box::new([]),
            params: params.into_boxed_slice(),
            return_type: None,
            receiver_type,
            context_params: Box::new([]),
            annotations: Box::new([]),
            has_body: true,
            has_expression_body: false,
            has_default_value: false,
            throws: Box::new([]),
        };
        let make_prop = |type_ref: Option<TypeRef>| PropertyItem {
            ast_id: FileAstId(0),
            name: Name::new("contract"),
            visibility: Visibility::Public,
            modifiers: Modifiers::EMPTY,
            type_ref,
            is_var: false,
            has_getter: false,
            has_setter: false,
            accessors: Box::new([]),
            type_params: Box::new([]),
            setter_visibility: None,
            has_delegate: false,
            has_initializer: true,
            explicit_field: None,
            annotations: Box::new([]),
            receiver_type: None,
            context_params: Box::new([]),
        };
        let make_class =
            |name: &str, kind: ClassKind, modifiers: Modifiers, members: Vec<MemberItem>| {
                Arc::new(ClassItem {
                    ast_id: FileAstId(0),
                    name: Some(Name::new(name)),
                    kind,
                    visibility: Visibility::Public,
                    modifiers,
                    type_params: Box::new([]),
                    superclass: None,
                    interfaces: Box::new([]),
                    permits: Box::new([]),
                    delegates: Box::new([]),
                    record_components: Box::new([]),
                    members: members.into_boxed_slice(),
                    annotations: Box::new([]),
                })
            };
        let make_ctor = |params: Vec<ParamItem>| {
            MemberItem::Constructor(ConstructorItem {
                ast_id: FileAstId(0),
                visibility: Visibility::Public,
                modifiers: Modifiers::PRIMARY,
                type_params: Box::new([]),
                params: params.into_boxed_slice(),
                annotations: Box::new([]),
                throws: Box::new([]),
            })
        };

        let one_lambda = param("block", fn_ty(0), false, Modifiers::EMPTY);
        let one_prim = param(
            "n",
            TypeRef::Primitive(PrimitiveType::Int),
            false,
            Modifiers::EMPTY,
        );
        let opt_arg = param(
            "extra",
            TypeRef::named([], Name::new("Int")),
            true,
            Modifiers::EMPTY,
        );
        let vararg_arg = param("blocks", fn_ty(0), false, Modifiers::VARARG);

        // Functions: 1-arg / 1+default / vararg shadow; 0-arg / 2-required / extension / primitive do not.
        assert!(!super::allows_unqualified_contract(
            &tree_with(
                vec![Item::Function(make_fn(
                    "contract",
                    vec![one_lambda.clone()],
                    None,
                    Modifiers::EMPTY
                ))],
                star_import()
            ),
            None
        ));
        assert!(!super::allows_unqualified_contract(
            &tree_with(
                vec![Item::Function(make_fn(
                    "contract",
                    vec![one_lambda.clone(), opt_arg],
                    None,
                    Modifiers::EMPTY
                ))],
                star_import()
            ),
            None
        ));
        assert!(!super::allows_unqualified_contract(
            &tree_with(
                vec![Item::Function(make_fn(
                    "contract",
                    vec![vararg_arg],
                    None,
                    Modifiers::EMPTY
                ))],
                star_import()
            ),
            None
        ));
        assert!(super::allows_unqualified_contract(
            &tree_with(
                vec![Item::Function(make_fn(
                    "contract",
                    vec![],
                    None,
                    Modifiers::EMPTY
                ))],
                star_import()
            ),
            None
        ));
        assert!(super::allows_unqualified_contract(
            &tree_with(
                vec![Item::Function(make_fn(
                    "contract",
                    vec![one_lambda.clone(), one_lambda.clone()],
                    None,
                    Modifiers::EMPTY
                ))],
                star_import()
            ),
            None
        ));
        assert!(super::allows_unqualified_contract(
            &tree_with(
                vec![Item::Function(make_fn(
                    "contract",
                    vec![one_lambda.clone()],
                    Some(TypeRef::named([], Name::new("Foo"))),
                    Modifiers::EMPTY
                ))],
                star_import()
            ),
            None
        ));
        assert!(super::allows_unqualified_contract(
            &tree_with(
                vec![Item::Function(make_fn(
                    "contract",
                    vec![one_prim],
                    None,
                    Modifiers::EMPTY
                ))],
                star_import()
            ),
            None
        ));

        // Properties: 1-arg Function shadows; String / Contract / 0-arg Function do not.
        assert!(!super::allows_unqualified_contract(
            &tree_with(
                vec![Item::Property(make_prop(Some(fn_ty(1))))],
                star_import()
            ),
            None
        ));
        assert!(super::allows_unqualified_contract(
            &tree_with(
                vec![Item::Property(make_prop(Some(TypeRef::named(
                    [],
                    Name::new("String")
                ))))],
                star_import()
            ),
            None
        ));
        assert!(super::allows_unqualified_contract(
            &tree_with(
                vec![Item::Property(make_prop(Some(fn_ty(0))))],
                star_import()
            ),
            None
        ));

        // Classes/objects: 1-arg ctor class & object with operator invoke shadow; interface/enum/annotation/0-arg class do not.
        assert!(!super::allows_unqualified_contract(
            &tree_with(
                vec![Item::Class(make_class(
                    "contract",
                    ClassKind::Class,
                    Modifiers::EMPTY,
                    vec![make_ctor(vec![one_lambda.clone()])]
                ))],
                star_import()
            ),
            None
        ));
        assert!(!super::allows_unqualified_contract(
            &tree_with(
                vec![Item::Class(make_class(
                    "contract",
                    ClassKind::Object,
                    Modifiers::EMPTY,
                    vec![MemberItem::Method(make_fn(
                        "invoke",
                        vec![one_lambda.clone()],
                        None,
                        Modifiers::OPERATOR
                    ))]
                ))],
                star_import()
            ),
            None
        ));
        for kind in [
            ClassKind::Interface,
            ClassKind::Enum,
            ClassKind::AnnotationDecl,
            ClassKind::Object,
        ] {
            assert!(super::allows_unqualified_contract(
                &tree_with(
                    vec![Item::Class(make_class(
                        "contract",
                        kind,
                        Modifiers::EMPTY,
                        vec![]
                    ))],
                    star_import()
                ),
                None
            ));
        }
        assert!(super::allows_unqualified_contract(
            &tree_with(
                vec![Item::Class(make_class(
                    "contract",
                    ClassKind::Class,
                    Modifiers::EMPTY,
                    vec![make_ctor(vec![])]
                ))],
                star_import()
            ),
            None
        ));

        // Outer receiver chain: non-`inner` nested class skips outer class method, keeps enclosing object method.
        let nested_loc = ItemLoc {
            top_level: 0,
            nesting: Box::new([1]),
        };
        let outer_class = make_class(
            "Outer",
            ClassKind::Class,
            Modifiers::EMPTY,
            vec![
                MemberItem::Method(make_fn(
                    "contract",
                    vec![one_lambda.clone()],
                    None,
                    Modifiers::EMPTY,
                )),
                MemberItem::Nested(make_class(
                    "Nested",
                    ClassKind::Class,
                    Modifiers::EMPTY,
                    vec![],
                )),
            ],
        );
        assert!(super::allows_unqualified_contract(
            &tree_with(vec![Item::Class(outer_class)], star_import()),
            Some(&nested_loc)
        ));
        let outer_object = make_class(
            "Outer",
            ClassKind::Object,
            Modifiers::EMPTY,
            vec![
                MemberItem::Method(make_fn(
                    "contract",
                    vec![one_lambda.clone()],
                    None,
                    Modifiers::EMPTY,
                )),
                MemberItem::Nested(make_class(
                    "Nested",
                    ClassKind::Class,
                    Modifiers::EMPTY,
                    vec![],
                )),
            ],
        );
        assert!(!super::allows_unqualified_contract(
            &tree_with(vec![Item::Class(outer_object)], star_import()),
            Some(&nested_loc)
        ));

        // Member property of 1-arg function type shadows inside its class (and in enclosing object),
        // while a non-`inner` nested class skips an outer regular class's property.
        let prop_class = make_class(
            "Custom",
            ClassKind::Class,
            Modifiers::EMPTY,
            vec![
                MemberItem::Property(make_prop(Some(fn_ty(1)))),
                MemberItem::Nested(make_class(
                    "Nested",
                    ClassKind::Class,
                    Modifiers::EMPTY,
                    vec![],
                )),
            ],
        );
        assert!(!super::allows_unqualified_contract(
            &tree_with(vec![Item::Class(prop_class.clone())], star_import()),
            Some(&ItemLoc::top_level(0))
        ));
        assert!(super::allows_unqualified_contract(
            &tree_with(vec![Item::Class(prop_class)], star_import()),
            Some(&nested_loc)
        ));
        let prop_object = make_class(
            "Outer",
            ClassKind::Object,
            Modifiers::EMPTY,
            vec![
                MemberItem::Property(make_prop(Some(fn_ty(1)))),
                MemberItem::Nested(make_class(
                    "Nested",
                    ClassKind::Class,
                    Modifiers::EMPTY,
                    vec![],
                )),
            ],
        );
        assert!(!super::allows_unqualified_contract(
            &tree_with(vec![Item::Class(prop_object)], star_import()),
            Some(&nested_loc)
        ));

        // Nested 1-arg constructor class shadows `contract`, also from a non-`inner` sibling class.
        let outer_with_nested_ctor = make_class(
            "Outer",
            ClassKind::Class,
            Modifiers::EMPTY,
            vec![
                MemberItem::Nested(make_class(
                    "contract",
                    ClassKind::Class,
                    Modifiers::EMPTY,
                    vec![make_ctor(vec![one_lambda])],
                )),
                MemberItem::Nested(make_class(
                    "Nested",
                    ClassKind::Class,
                    Modifiers::EMPTY,
                    vec![],
                )),
            ],
        );
        assert!(!super::allows_unqualified_contract(
            &tree_with(vec![Item::Class(outer_with_nested_ctor)], star_import()),
            Some(&nested_loc)
        ));

        // TypeAlias & named/aliased import boundary.
        let named_alias = TypeAliasItem {
            modifiers: Modifiers::EMPTY,
            ast_id: FileAstId(0),
            name: Name::new("contract"),
            visibility: Visibility::Public,
            type_params: Box::new([]),
            aliased_type: TypeRef::named([], Name::new("Other")),
            annotations: Box::new([]),
        };
        assert!(!super::allows_unqualified_contract(
            &tree_with(vec![Item::TypeAlias(named_alias)], star_import()),
            None
        ));
        let named_import = Box::new([
            ImportItem::Named {
                path: Box::new([Name::new("other"), Name::new("contract")]),
                alias: None,
            },
            ImportItem::Star {
                path: Box::new([Name::new("kotlin"), Name::new("contracts")]),
            },
        ]);
        assert!(!super::allows_unqualified_contract(
            &tree_with(vec![], named_import),
            None
        ));
        let aliased_import = Box::new([
            ImportItem::Named {
                path: Box::new([Name::new("other"), Name::new("foo")]),
                alias: Some(Name::new("contract")),
            },
            ImportItem::Star {
                path: Box::new([Name::new("kotlin"), Name::new("contracts")]),
            },
        ]);
        assert!(!super::allows_unqualified_contract(
            &tree_with(vec![], aliased_import),
            None
        ));
    }
}
