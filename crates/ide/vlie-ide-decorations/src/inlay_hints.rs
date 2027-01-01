// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inlay hints (SPC-0860, ADR-0466): the inferred types the source doesn't
//! write and the parameter names before literal arguments, in Java and
//! Kotlin, and the receivers and results of Kotlin lambdas.
//!
//! The hints read only what inference recorded for the bodies the requested
//! range touches. A binding's type comes from `binding_types`, a property's
//! from its value or getter, an expression-bodied function's from its body,
//! and an implicit `it`'s from its lambda's function type or the interface the
//! lambda converts to. Parameter hints read the call's resolution. Each label
//! part that shows a class names it, so the editor can lead from `Helper` in
//! `: Map<String, Helper>` to its declaration.

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_hir_queries::{
    BindingId, BodyWithSourceMap, DefKind, Expr, ExprId, FunctionLoc, LiteralKind, Pat, PatId,
    Stmt, UnaryOp,
};
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, SourceFile, VlieDatabase};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Type, TypeArg, TypeKind};

use crate::symbol::SymbolId;

mod lambda;

/// What a hint shows.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum HintKind {
    /// An inferred type, after the name it annotates.
    Type,
    /// A parameter's name, before the argument it binds.
    Parameter,
    /// The receiver `this` names, after the `{` of a lambda that has one.
    Receiver,
    /// The label of a lambda, before the expression that is its value.
    Return,
}

/// One part of a hint's label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HintPart {
    /// The text.
    pub text: String,
    /// The declaration the part names: the class a type part shows, or the
    /// callee of a parameter hint.
    pub names: Option<SymbolId>,
}

/// One inlay hint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlayHint {
    /// Where it shows.
    pub offset: TextSize,
    /// What it shows.
    pub kind: HintKind,
    /// Its label, in parts.
    pub parts: Vec<HintPart>,
}

impl InlayHint {
    /// The label as one string.
    pub fn label(&self) -> String {
        self.parts.iter().map(|part| part.text.as_str()).collect()
    }
}

/// Which kinds of hint the settings turn on (REQ-9937).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct HintKinds {
    /// Type hints, `vlie.inlayHints.types`.
    pub types: bool,
    /// Parameter name hints, `vlie.inlayHints.parameterNames`.
    pub parameter_names: bool,
    /// Lambda receiver hints, `vlie.inlayHints.lambdaReceivers`.
    pub lambda_receivers: bool,
    /// Lambda result hints, `vlie.inlayHints.lambdaReturns`.
    pub lambda_returns: bool,
}

impl HintKinds {
    fn shows(self, kind: HintKind) -> bool {
        match kind {
            HintKind::Type => self.types,
            HintKind::Parameter => self.parameter_names,
            HintKind::Receiver => self.lambda_receivers,
            HintKind::Return => self.lambda_returns,
        }
    }

    fn is_empty(self) -> bool {
        !(self.types || self.parameter_names || self.lambda_receivers || self.lambda_returns)
    }
}

impl Default for HintKinds {
    fn default() -> Self {
        HintKinds {
            types: true,
            parameter_names: true,
            lambda_receivers: true,
            lambda_returns: true,
        }
    }
}

/// What resolving a hint adds: where each part's declaration is, and the
/// documentation of its first named declaration (REQ-9938).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedHint {
    /// One entry per label part.
    pub destinations: Vec<Option<crate::Destination>>,
    /// The documentation, as CommonMark.
    pub tooltip: Option<String>,
}

/// Resolve a hint whose parts name `parts`, for a document in `language`.
pub fn resolve_hint(db: &dyn Db, parts: &[Option<SymbolId>], language: Language) -> ResolvedHint {
    let symbols: Vec<_> = parts
        .iter()
        .map(|part| {
            let id = part.as_ref()?;
            Some((id.view(db)?, id.resolve(db)?))
        })
        .collect();
    let destinations = symbols
        .iter()
        .map(|symbol| {
            let (view, symbol) = symbol.as_ref()?;
            crate::navigation::destination_in(db, *view, symbol)
        })
        .collect();
    let tooltip =
        symbols.iter().flatten().next().and_then(|(view, symbol)| {
            crate::hover::symbol_documentation(db, *view, symbol, language)
        });
    ResolvedHint {
        destinations,
        tooltip,
    }
}

/// The hints of `file` whose offset lies in `range`, in offset order.
pub fn inlay_hints(
    db: &VlieDatabase,
    file: SourceFile,
    range: TextRange,
    kinds: HintKinds,
) -> Vec<InlayHint> {
    if !crate::semantic(db) || kinds.is_empty() {
        return Vec::new();
    }
    let mut hints = Vec::new();
    for func in crate::navigation::file_bodies(db, file) {
        let body = vlie_hir_queries::function_body(db, func);
        let base = vlie_hir_queries::body_base_offset(db, func);
        if !touches(&body, range, base) {
            continue;
        }
        hints.extend(
            body_hints(db, func)
                .iter()
                .filter(|hint| kinds.shows(hint.kind))
                .cloned()
                .map(|mut hint| {
                    hint.offset += base;
                    hint
                }),
        );
    }
    hints.retain(|hint| range.contains_inclusive(hint.offset));
    hints.sort_by_key(|hint| hint.offset);
    hints.dedup();
    hints
}

/// Keep at most `cap` bodies' hints.
pub fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    body_hints::set_lru_capacity(db, cap);
}

/// Every hint of every kind in the body `func`, computed once per
/// revision, so a request filters the hints by kind and range and a
/// repeated request, as an editor sends on every scroll, costs no walk.
#[salsa::tracked(lru = 128, returns(clone))]
fn body_hints<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<[InlayHint]> {
    let Some(file) = db.lookup_file(func.file(db)) else {
        return Arc::from([]);
    };
    let kotlin = file.language(db) != Language::Java;
    let Some(green) = vlie_hir_queries::body_syntax(db, func) else {
        return Arc::from([]);
    };
    let root = SyntaxNode::new_root(green);
    let body = vlie_hir_queries::function_body(db, func);
    // The walk owns what it changes, so a caught panic leaves nothing
    // half-written behind.
    let walk = std::panic::AssertUnwindSafe(|| {
        let mut found = Vec::new();
        let hinter = Hinter {
            db,
            func,
            body: &body,
            kotlin,
            body_base: TextSize::default(),
            root: &root,
        };
        // Before the type hints, so a receiver precedes the `it` that
        // shares its place.
        if kotlin {
            hinter.lambda_hints(&mut found);
        }
        hinter.type_hints(&mut found);
        hinter.parameter_hints(&mut found);
        found
    });
    match std::panic::catch_unwind(walk) {
        Ok(found) => found.into(),
        Err(payload) if payload.is::<salsa::Cancelled>() => std::panic::resume_unwind(payload),
        Err(_) => {
            tracing::warn!(
                "inlay hints of a body in {} panicked and were skipped",
                file.path(db)
            );
            Arc::from([])
        }
    }
}

/// Whether any expression or binding of `body` lies in `range`, so a body
/// the request doesn't reach isn't inferred for it.
fn touches(body: &BodyWithSourceMap<'_>, range: TextRange, body_base: TextSize) -> bool {
    let near = |r: TextRange| r.intersect(range).is_some();
    body.source_map
        .expr_sources()
        .map(|(ptr, _)| ptr)
        .any(|ptr| near(ptr.file_range(body_base)))
        || body
            .source_map
            .binding_name_ranges_at(body_base)
            .any(|(_, range)| near(range))
        || body
            .source_map
            .implicit_property_name_at(body_base)
            .is_some_and(near)
        || body
            .source_map
            .implicit_return_anchor_at(body_base)
            .is_some_and(|at| near(TextRange::empty(at)))
}

struct Hinter<'a, 'db> {
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    body: &'a BodyWithSourceMap<'db>,
    kotlin: bool,
    body_base: TextSize,
    root: &'a SyntaxNode,
}

impl<'db> Hinter<'_, 'db> {
    /// A hint after each binding or parameter list whose declaration writes
    /// no type, and an `it` hint in each Kotlin lambda that names no parameter.
    fn type_hints(&self, out: &mut Vec<InlayHint>) {
        let inference = vlie_inference_bodies::inference(self.db, self.func);
        let source = &self.body.source_map;
        self.property_hint(
            self.func,
            source.implicit_property_name_at(self.body_base),
            out,
        );
        for value in vlie_hir_queries::class_init_property_values(self.db, self.func) {
            let body = vlie_hir_queries::function_body(self.db, value);
            self.property_hint(
                value,
                body.source_map.implicit_property_name_at(self.body_base),
                out,
            );
        }
        if let Some(at) = source.implicit_return_anchor_at(self.body_base)
            && let Some(ty) = vlie_inference_bodies::fn_inferred_return_type(self.db, self.func)
        {
            self.push_type_hint(out, at, ty);
        }
        for (lambda, at) in source.implicit_return_functions_at(self.body_base) {
            if let Some(at) = at
                && let Expr::Lambda { body, .. } = &self.body.body.exprs[lambda]
                && let Some(ty) = inference.expr_types.get(*body)
            {
                self.push_type_hint(out, at, ty);
            }
        }
        let mut untyped: Vec<BindingId<'db>> = Vec::new();
        for (_, stmt) in self.body.body.stmts.iter() {
            if let Stmt::Let { pat, type_ref, .. } = stmt
                && written_type(type_ref.as_ref()).is_none()
            {
                self.bindings_of(*pat, &mut untyped);
            }
        }
        for (expr, data) in self.body.body.exprs.iter() {
            let Expr::Lambda {
                params,
                param_types,
                ..
            } = data
            else {
                continue;
            };
            for (n, pat) in params.iter().enumerate() {
                let written = param_types.get(n).and_then(Option::as_ref);
                if written_type(written).is_none() {
                    self.bindings_of(*pat, &mut untyped);
                }
            }
            if self.kotlin && params.is_empty() {
                self.it_hint(&inference, expr, out);
            }
        }
        for binding in untyped {
            let Some(name) = source.binding_name_range_at(binding, self.body_base) else {
                continue;
            };
            let Some(ty) = inference.binding_types.get(binding) else {
                continue;
            };
            self.push_type_hint(out, name.end(), *ty);
        }
    }

    fn property_hint(
        &self,
        value: FunctionLoc<'db>,
        name: Option<TextRange>,
        out: &mut Vec<InlayHint>,
    ) {
        if let Some(name) = name
            && let Some(ty) = vlie_inference_bodies::property_type_from_body(self.db, value)
        {
            self.push_type_hint(out, name.end(), ty);
        }
    }

    fn push_type_hint(&self, out: &mut Vec<InlayHint>, offset: TextSize, ty: Type<'db>) {
        if let Some(parts) = self.type_parts(ty, ": ") {
            out.push(InlayHint {
                offset,
                kind: HintKind::Type,
                parts,
            });
        }
    }

    /// `it: T` after the `{` of a Kotlin lambda whose function type, or the
    /// functional interface it converts to, takes one parameter, which the
    /// lambda names implicitly.
    fn it_hint(
        &self,
        inference: &vlie_hir_queries::InferenceResult<'db>,
        lambda: ExprId<'db>,
        out: &mut Vec<InlayHint>,
    ) {
        let Some(it) = inference.implicit_lambda_param(lambda, self.db) else {
            return;
        };
        let Some(Some(ptr)) = self.body.source_map.expr_source(lambda) else {
            return;
        };
        let Some(offset) = lambda_brace_end(self.root, ptr.file_range(self.body_base)) else {
            return;
        };
        let Some(parts) = self.type_parts(it, "it: ") else {
            return;
        };
        out.push(InlayHint {
            offset,
            kind: HintKind::Type,
            parts,
        });
    }

    /// The bindings `pat` declares, a destructuring's entries included.
    fn bindings_of(&self, pat: PatId<'db>, out: &mut Vec<BindingId<'db>>) {
        match &self.body.body.pats[pat] {
            Pat::Bind { binding, subpat } => {
                out.push(*binding);
                if let Some(sub) = subpat {
                    self.bindings_of(*sub, out);
                }
            }
            // A destructuring entry with a written type keeps it.
            Pat::Destructure { fields, .. } => {
                for field in fields.iter() {
                    self.bindings_of(*field, out);
                }
            }
            Pat::Missing | Pat::Wild | Pat::Literal(_) | Pat::TypeTest { .. } | Pat::Or(_) => {}
        }
    }

    /// `prefix` and `ty` as label parts, or `None` for a type the hint
    /// can't show truthfully.
    fn type_parts(&self, ty: Type<'db>, prefix: &str) -> Option<Vec<HintPart>> {
        if !shown(self.db, ty) {
            return None;
        }
        let printer = vlie_inference_bodies::TypePrinter::new(self.db)
            .with_kotlin_style(self.kotlin)
            .with_max_depth(6);
        let mut parts = vec![HintPart {
            text: prefix.to_owned(),
            names: None,
        }];
        for part in printer.display_parts(ty) {
            let names = part.names.and_then(|tid| {
                SymbolId::of_in(
                    self.db,
                    vlie_declaration_index::ClassViewKey::of_file(self.db, self.func.file(self.db))
                        .declared(),
                    &DefKind::Type(tid),
                )
            });
            match (parts.last_mut(), names) {
                (Some(last), None) if last.names.is_none() => last.text.push_str(&part.text),
                (_, names) => parts.push(HintPart {
                    text: part.text,
                    names,
                }),
            }
        }
        Some(parts)
    }

    /// A parameter's name before each literal or `null` argument of a call
    /// inference resolved (REQ-9935).
    fn parameter_hints(&self, out: &mut Vec<InlayHint>) {
        let inference = vlie_inference_bodies::inference(self.db, self.func);
        let Some(file) = self.db.lookup_file(self.func.file(self.db)) else {
            return;
        };
        let view = crate::navigation::view_of(self.db, file);
        for (expr, data) in self.body.body.exprs.iter() {
            let (args, names): (&[ExprId<'db>], &[Option<SmolStr>]) = match data {
                Expr::Call {
                    args, arg_names, ..
                } => (args, arg_names),
                Expr::New { args, .. } => (args, &[]),
                _ => continue,
            };
            // Few calls have a literal argument, and only one that does needs
            // its callee's parameters.
            let literals: Vec<(usize, TextSize)> = args
                .iter()
                .enumerate()
                // A named argument shows its name already.
                .filter(|(n, _)| names.get(*n).is_none_or(Option::is_none))
                .filter_map(|(n, arg)| Some((n, self.argument_start(*arg)?)))
                .collect();
            if literals.is_empty() {
                continue;
            }
            let Some(member) = vlie_ide_symbol_queries::callables::call_member(&inference, expr)
            else {
                continue;
            };
            let decl = crate::navigation::type_decl(self.db, view, member.owner);
            let Some(found) = decl.member(self.db, member.index) else {
                continue;
            };
            let params = crate::render::parameters(self.db, view, member);
            let kind = crate::symbol::member_symbol(member.owner, &found);
            let callee = SymbolId::of_in(
                self.db,
                view.declared(),
                &crate::symbol::declared_symbol(self.db, view, &kind),
            );
            // Count from the end because a Kotlin facade can prepend an extension receiver.
            let trailing = match &found.kind {
                vlie_declaration_types::MemberDeclKind::Method { params, .. }
                | vlie_declaration_types::MemberDeclKind::Constructor { params, .. } => {
                    params.iter().rev().position(|p| p.is_vararg).unwrap_or(0)
                }
                _ => continue,
            };
            // A vararg parameter's hint goes on its first argument only.
            let named = params.len().saturating_sub(trailing);
            for (n, start) in literals.into_iter().take_while(|(n, _)| *n < named) {
                let Some((Some(name), _)) = params.get(n) else {
                    continue;
                };
                out.push(InlayHint {
                    offset: start,
                    kind: HintKind::Parameter,
                    parts: vec![HintPart {
                        text: format!("{name}:"),
                        names: callee.clone(),
                    }],
                });
            }
        }
    }

    /// Where the literal argument `arg` starts, the parentheses around it
    /// included, when it is a literal or `null` written in a call's argument
    /// list: an operator, an index or an infix call has no argument list, so
    /// it gets no hint.
    fn argument_start(&self, arg: ExprId<'db>) -> Option<TextSize> {
        let literal = match &self.body.body.exprs[arg] {
            Expr::Literal(literal) => !matches!(literal.kind, LiteralKind::Unit),
            // A Kotlin string lowers to a concatenation of its parts, and
            // one with no template is a literal as the source writes it.
            Expr::StringConcat(parts) => parts
                .iter()
                .all(|part| matches!(self.body.body.exprs[*part], Expr::Literal(_))),
            Expr::UnaryOp {
                expr,
                op: UnaryOp::Neg,
            } => matches!(self.body.body.exprs[*expr], Expr::Literal(_)),
            _ => false,
        };
        if !literal {
            return None;
        }
        let ptr = self.body.source_map.expr_source(arg)?.as_ref()?;
        // A node's range starts at the trivia before it.
        let mut first = vlie_parse_queries::positioning::token_at_offset(
            self.root,
            ptr.file_range(self.body_base).start(),
        )
        .right_biased()?;
        while first.kind().is_trivia() {
            first = first.next_token()?;
        }
        loop {
            let mut before = first.prev_token()?;
            while before.kind().is_trivia() {
                before = before.prev_token()?;
            }
            match (before.kind(), before.parent()?.kind()) {
                (
                    SyntaxKind::L_PAREN | SyntaxKind::COMMA,
                    SyntaxKind::ARG_LIST | SyntaxKind::KT_VALUE_ARG_LIST,
                ) => return Some(first.text_range().start()),
                (SyntaxKind::L_PAREN, SyntaxKind::PAREN_EXPR | SyntaxKind::KT_PAREN_EXPR) => {
                    first = before;
                }
                _ => return None,
            }
        }
    }
}

/// The end of the `{` that opens the lambda at `range` in `root`. A node's
/// range starts at the trivia before it, so the brace is the first token
/// after that trivia.
fn lambda_brace_end(root: &SyntaxNode, range: TextRange) -> Option<TextSize> {
    let start = crate::inline_values::identifier_start(root, range)?;
    let brace = vlie_parse_queries::positioning::token_at_offset(root, start).right_biased()?;
    (brace.kind() == SyntaxKind::L_BRACE).then(|| brace.text_range().end())
}

/// The type a declaration writes, or `None` when it asks for inference: no
/// type, or Java's `var`.
fn written_type(type_ref: Option<&TypeRef>) -> Option<&TypeRef> {
    type_ref.filter(|ty| !ty.is_var())
}

/// Whether `ty` holds no error and no unsolved inference variable, so a
/// hint shows it truthfully.
fn shown(db: &dyn Db, ty: Type<'_>) -> bool {
    let arg = |arg: &TypeArg<'_>| match arg {
        TypeArg::Invariant(ty) | TypeArg::Covariant(ty) | TypeArg::Contravariant(ty) => {
            shown(db, *ty)
        }
        TypeArg::Star => true,
    };
    match ty.kind(db) {
        TypeKind::Error | TypeKind::InferVar { .. } => false,
        TypeKind::Never
        | TypeKind::Unit
        | TypeKind::Primitive(_)
        | TypeKind::IntegerLiteral(_)
        | TypeKind::TypeParam { .. } => true,
        TypeKind::Applied { args, outer, .. } => {
            args.iter().all(arg) && outer.is_none_or(|outer| shown(db, outer))
        }
        TypeKind::Array(element) => shown(db, *element),
        TypeKind::Function {
            receiver,
            params,
            ret,
            ..
        } => {
            receiver.is_none_or(|r| shown(db, r))
                && params.iter().all(|p| shown(db, *p))
                && shown(db, *ret)
        }
        TypeKind::Intersection(parts) => parts.iter().all(|p| shown(db, *p)),
        TypeKind::Flexible { lower, .. } => shown(db, *lower),
        captured @ TypeKind::Captured { .. } => {
            captured.capture_bounds().all(|bound| shown(db, bound))
        }
    }
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    /// An `it` hint goes right after its lambda's `{`, past the trivia the
    /// lambda node's range starts with.
    #[test]
    fn an_it_hint_goes_after_the_lambdas_brace() {
        let text = "fun f() {\n    val h: (Int) -> Int = /* one */ { 2 }\n    listOf(1).map  {\n it }\n}\n";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let root = SyntaxNode::new_root(
            vlie_parse_queries::queries::full_cst(db.db(), file)
                .green()
                .clone(),
        );
        let braces: Vec<usize> = text
            .match_indices('{')
            .skip(1)
            .map(|(at, _)| at + 1)
            .collect();
        let mut found = Vec::new();
        for func in crate::navigation::file_bodies(db.db(), file) {
            let body = vlie_hir_queries::function_body(db.db(), func);
            for (expr, data) in body.body.exprs.iter() {
                if !matches!(data, Expr::Lambda { .. }) {
                    continue;
                }
                let ptr = body.source_map.expr_source(expr).unwrap().as_ref().unwrap();
                found.push(
                    lambda_brace_end(
                        &root,
                        ptr.file_range(vlie_hir_queries::body_base_offset(db.db(), func)),
                    )
                    .map(usize::from),
                );
            }
        }
        found.sort();
        assert_eq!(found, braces.iter().map(|&b| Some(b)).collect::<Vec<_>>());
    }
}
