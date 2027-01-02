// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The declaration a Kotlin named argument's label names (SPC-0290):
//! the parameter `count` of `f(count = 1)`, or the property a `val`
//! parameter or a data class's `copy` declares by that name.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{DefKind, Expr, ExprId, InferenceResult, MemberId};
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;

use crate::navigation::{
    annotation_name, declaration_symbol, def_target, enclosing_class_path, header_name, names,
    resolve_segments, symbol_view, type_decl,
};

/// The declaration whose parameters a label is one of: a member of `owner`,
/// or the primary constructor of `owner` itself.
#[salsa::interned(debug)]
pub struct Callee<'db> {
    #[returns(copy)]
    owner: TypeId<'db>,
    #[returns(copy)]
    member: Option<u32>,
    #[returns(copy)]
    constructor: bool,
}

/// The parameters resolved by argument name.
pub type Parameters<'db> = FxHashMap<SmolStr, DefKind<'db>>;

/// Keep at most `cap` callees' parameter indexes.
pub(crate) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    parameters::set_lru_capacity(db, cap);
}

/// The parameters of a Kotlin source `callee`, each name with the symbol a
/// rename at its declaration starts from. Empty for any other declaration.
/// A query of its own, so an edit of the callee's file that keeps its
/// parameters recomputes no caller's references. Bounded, because it is
/// part of no cycle: it reads syntax and declarations, and no inference query
/// calls into this crate. One indexed file calls many callees, so the cap is
/// above the per-file indexes'. A smaller cap recomputes an index for the
/// next caller, and a larger one holds more indexes in memory.
// SAFETY: `unsafe(non_salsa_values)` suppresses the generated `SalsaValue`
// retention check for this query's output. The blocker is the `BindingId` of
// a `DefKind::Local`, a `la_arena::Idx<T>` that Salsa does not implement the
// trait for, so `DefKind` cannot derive it. An `Idx<T>` is a `u32` plus a
// `PhantomData<fn() -> T>` with no borrow, every other part of a `DefKind` is
// an interned handle or an index, and a `SmolStr` owns its bytes.
#[salsa::tracked(lru = 512, returns(clone), unsafe(non_salsa_values))]
pub fn parameters<'db>(db: &'db dyn Db, callee: Callee<'db>) -> Arc<Parameters<'db>> {
    let owner = callee.owner(db);
    let symbol = match callee.member(db) {
        None => DefKind::Type(owner),
        Some(index) if callee.constructor(db) => DefKind::Constructor(MemberId::new(owner, index)),
        Some(index) => DefKind::Function(MemberId::new(owner, index)),
    };
    Arc::new(declared_parameters(db, &symbol))
}

/// The value parameters of the Kotlin source declaration of `symbol`.
fn declared_parameters<'db>(db: &'db dyn Db, symbol: &DefKind<'db>) -> Parameters<'db> {
    let Some(target) = def_target(db, symbol) else {
        return Parameters::default();
    };
    let Some(source) = db
        .lookup_file(target.file)
        .filter(|source| source.language(db).is_kotlin())
    else {
        return Parameters::default();
    };
    let root = vlie_parse_queries::queries::full_cst(db, source).cst();
    let Some(declaration) =
        vlie_parse_queries::positioning::token_at_offset(&root, target.focus_range.start())
            .right_biased()
            .and_then(|token| token.parent_ancestors().find(declares_parameters))
            // A local value is no function: only its `fun` declares names.
            .filter(|n| {
                !matches!(symbol, DefKind::Local { .. })
                    || header_name(n).is_some_and(|t| t.text_range() == target.focus_range)
            })
    else {
        return Parameters::default();
    };
    let mut parameters = Parameters::default();
    for name in parameter_names(&declaration) {
        if let Some(symbol) = declaration_symbol(db, source, &name) {
            // Preserve the first declaration during duplicate-name recovery.
            parameters
                .entry(vlie_parse_queries::identifier_name(name.text()).into())
                .or_insert(symbol);
        }
    }
    tracing::trace!(
        target: "vlie_analysis_symbols::argument_labels",
        parameters_indexed = parameters.len(),
        "indexed Kotlin callee parameters"
    );
    parameters
}

fn declares_parameters(node: &SyntaxNode) -> bool {
    matches!(
        node.kind(),
        SyntaxKind::KT_FUN_DECL
            | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
            | SyntaxKind::KT_PRIMARY_CONSTRUCTOR
            | SyntaxKind::KT_CLASS_DECL
    )
}

/// The names of the value parameters of `declaration`, a class's being those
/// of its primary constructor.
fn parameter_names(declaration: &SyntaxNode) -> impl Iterator<Item = SyntaxToken> {
    let primary = declaration
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR);
    declaration
        .children()
        .chain(primary.flat_map(|c| c.children()))
        .filter(|c| {
            matches!(
                c.kind(),
                SyntaxKind::KT_PARAM_LIST | SyntaxKind::KT_CLASS_PARAM_LIST
            )
        })
        .flat_map(|list| list.children())
        .filter_map(|parameter| header_name(&parameter))
}

/// The parameter of `declared` that `label` names.
pub fn named<'db>(declared: &Parameters<'db>, label: &str) -> Option<DefKind<'db>> {
    declared
        .get(vlie_parse_queries::identifier_name(label))
        .copied()
}

/// The label of the value argument `argument`: the name before its `=`.
fn label_of(argument: &SyntaxNode) -> Option<SyntaxToken> {
    argument
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME_REF)
        .and_then(|name| crate::navigation::name_of(&name))
}

/// The labels of the call `expr` of `body`, a safe call's being those of the
/// call inside it, each with the parameter it names in the callee inference
/// selected.
pub fn call_labels<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    body: &vlie_hir_queries::BodyWithSourceMap<'db>,
    inference: &InferenceResult<'db>,
    expr: ExprId<'db>,
    root: &SyntaxNode,
    body_base: rowan::TextSize,
) -> Vec<(SyntaxToken, DefKind<'db>)> {
    let expr = crate::spelling::naming_expr(&body.body, expr);
    let Expr::Call {
        args, arg_names, ..
    } = &body.body.exprs[expr]
    else {
        return Vec::new();
    };
    if arg_names.iter().all(Option::is_none) {
        return Vec::new();
    }
    let selected = inference
        .constructor_resolution(expr)
        .or_else(|| inference.call_resolutions.get(expr))
        .or_else(|| inference.delegated_constructor(expr))
        .or_else(|| inference.value_callee(expr));
    let callee = match selected.map(|def| crate::spelling::declared(db, view, &def.kind)) {
        Some(DefKind::Function(member)) => Callee::new(db, member.owner, Some(member.index), false),
        Some(DefKind::Constructor(member)) => {
            Callee::new(db, member.owner, Some(member.index), true)
        }
        Some(DefKind::Type(owner)) => Callee::new(db, owner, None, true),
        // A local function is in the same file as its calls.
        Some(local @ DefKind::Local { .. }) => {
            let declared = declared_parameters(db, &local);
            return labels(&declared, body, args, arg_names, root, body_base);
        }
        _ => return Vec::new(),
    };
    labels(
        &parameters(db, callee),
        body,
        args,
        arg_names,
        root,
        body_base,
    )
}

/// The label of each named argument of `args` that names one of `declared`.
fn labels<'db>(
    declared: &Parameters<'db>,
    body: &vlie_hir_queries::BodyWithSourceMap<'db>,
    args: &[ExprId<'db>],
    arg_names: &[Option<SmolStr>],
    root: &SyntaxNode,
    body_base: rowan::TextSize,
) -> Vec<(SyntaxToken, DefKind<'db>)> {
    let mut named_arguments = 0usize;
    let mut parameter_lookups = 0usize;
    let mut out = Vec::new();
    for (&arg, name) in args.iter().zip(arg_names) {
        let Some(name) = name.as_deref() else {
            continue;
        };
        named_arguments += 1;
        parameter_lookups += 1;
        let Some(symbol) = named(declared, name) else {
            continue;
        };
        // The argument is the nearest one around where its value starts.
        let start = body.source_map.expr_range_at(arg, body_base).start();
        let Some(token) = vlie_parse_queries::positioning::token_at_offset(root, start)
            .right_biased()
            .and_then(|token| {
                token
                    .parent_ancestors()
                    .find(|n| n.kind() == SyntaxKind::KT_VALUE_ARG)
            })
            .and_then(|argument| label_of(&argument))
            .filter(|token| names(token, vlie_parse_queries::identifier_name(name)))
        else {
            continue;
        };
        out.push((token, symbol));
    }
    tracing::trace!(
        target: "vlie_analysis_symbols::argument_labels",
        named_arguments,
        parameter_lookups,
        resolved = out.len(),
        "resolved Kotlin call argument labels"
    );
    out
}

/// The parameter or Java annotation element that `token`, the label of an
/// argument of a Kotlin annotation, names. An annotation is no expression, so
/// its class is the one its own name spells.
pub fn annotation_label<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
) -> Option<DefKind<'db>> {
    let argument = token
        .parent()
        .filter(|n| n.kind() == SyntaxKind::KT_NAME_REF)?
        .parent()
        .filter(|n| n.kind() == SyntaxKind::KT_VALUE_ARG)?;
    if label_of(&argument).as_ref() != Some(token) {
        return None;
    }
    let annotation = argument
        .parent()
        .filter(|n| n.kind() == SyntaxKind::KT_VALUE_ARG_LIST)?
        .parent()
        .filter(|n| n.kind() == SyntaxKind::KT_ANNOTATION_ENTRY)?;
    let owner = resolve_segments(
        db,
        file,
        &annotation_name(&annotation),
        &enclosing_class_path(token),
    )?;
    named(
        &parameters(db, Callee::new(db, owner, None, true)),
        token.text(),
    )
    .or_else(|| {
        let element = vlie_item_tree::Name::new(vlie_parse_queries::identifier_name(token.text()));
        let member = type_decl(db, symbol_view(db, file), owner)
            .members_by_name(db, &element)
            .iter()
            .find(|m| {
                matches!(
                    m.kind,
                    vlie_declaration_types::MemberDeclKind::Method { .. }
                )
            })?
            .member_index;
        Some(DefKind::Function(MemberId::new(owner, member)))
    })
}

/// Whether `token` is the label of a named argument.
pub fn is_label(token: &SyntaxToken) -> bool {
    token
        .parent()
        .filter(|n| n.kind() == SyntaxKind::KT_NAME_REF)
        .and_then(|name| name.parent())
        .filter(|n| n.kind() == SyntaxKind::KT_VALUE_ARG)
        .is_some_and(|argument| label_of(&argument).as_ref() == Some(token))
}
