// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K07004 `KInaccessibleOuterClassReceiver` (SPC-1580, REQ-5904): a bare name
//! inside a nested class that isn't `inner`, which only an instance of a
//! class around it has.
//!
//! The rule reads the names each lowered body resolves, and what inference
//! found out about the receivers of the lambdas around them. A known
//! nearer binding or an incomplete classpath leaves no finding.

use std::cell::OnceCell;
use std::sync::Arc;

use rowan::TextRange;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_declaration_types::{DeclKind, MemberDeclKind};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{BodyWithSourceMap, Expr, ExprId, FunctionLoc, ScopeIdx};
use vlie_item_tree::{Modifiers, Name, TypeRef};
use vlie_name_resolution::{Namespace, ResolvedName};
use vlie_salsa::{Db, TypeId};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Type, TypeKind};

use vlie_analysis_hir_context::HirFileCheck;
use vlie_analysis_semantic_context::semantic::SemanticContext;

/// The check that reports K07004 on each bare name that needs an instance of
/// an outer class.
pub struct InaccessibleOuterClassReceiver;

impl HirFileCheck for InaccessibleOuterClassReceiver {
    fn name(&self) -> &'static str {
        "KotlinInaccessibleOuterClassReceiver"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KInaccessibleOuterClassReceiver]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        // A property's value can be lowered in more than one body.
        let mut reported = FxHashSet::default();
        for func in cx.functions() {
            check_outer_names(cx, func, &mut reported, out);
        }
        vlie_runtime::counters::record_check(DiagnosticKind::KInaccessibleOuterClassReceiver);
    }
}

/// Report the bare names of `func` that only an instance of a class around it
/// has, with no instance of that class to read them from.
fn check_outer_names<'db>(
    cx: &SemanticContext<'db>,
    func: FunctionLoc<'db>,
    reported: &mut FxHashSet<TextRange>,
    out: &mut Vec<Diagnostic>,
) {
    let db = cx.db();
    let enclosing = vlie_name_resolution::enclosing_type_ids(db, func);
    // The innermost class that holds no instance of the class around it.
    let Some(boundary) = enclosing
        .iter()
        .position(|&class| !cx.type_decl(class).is_inner_class(db))
    else {
        return;
    };
    let (nested, outer) = enclosing.split_at(boundary + 1);
    if outer.is_empty() {
        return;
    }
    let body = vlie_hir_queries::function_body(db, func);
    let sites = vlie_hir_queries::body_sites(db, func);
    let mut receivers = BodyReceivers {
        func,
        body: &body,
        inferred: OnceCell::new(),
        unknown_call_lambdas: None,
    };
    let base = vlie_hir_queries::body_base_offset(db, func);
    for (expr, node) in body.body.exprs.iter() {
        let (name, called) = match node {
            Expr::Path(path) if path.segments.len() == 1 => (&path.segments[0], false),
            Expr::Call {
                receiver: None,
                method_name,
                ..
            } => (method_name, true),
            _ => continue,
        };
        if sites.kotlin().implicit_it(&expr).is_some() {
            continue;
        }
        let Some(range) = name_range(cx, &body, expr, name, base) else {
            continue;
        };
        let scope = body
            .scopes
            .expr_scopes
            .get(&expr)
            .copied()
            .unwrap_or(body.scopes.root);
        let Some(owner) = inaccessible_owner(
            cx,
            &mut receivers,
            scope,
            NameUse {
                name,
                called,
                range,
            },
            nested,
            outer,
        ) else {
            continue;
        };
        if reported.insert(range) {
            let simple_name = |class: TypeId<'db>| {
                let path = &class.fqn_ref(db).class_path;
                path.last()
                    .map(|name| SmolStr::new(name.as_str()))
                    .unwrap_or_default()
            };
            out.push(Diagnostic::with_args(
                DiagnosticKind::KInaccessibleOuterClassReceiver,
                range,
                [simple_name(owner), simple_name(nested[boundary])],
            ));
        }
    }
}

/// A bare name a body writes.
#[derive(Clone, Copy)]
struct NameUse<'a> {
    name: &'a SmolStr,
    /// Whether the name is the callee of a call.
    called: bool,
    /// Where the source writes it.
    range: TextRange,
}

/// Facts shared across names in a body. Resolving a nearby binding
/// needs no inference.
struct BodyReceivers<'a, 'db> {
    func: FunctionLoc<'db>,
    body: &'a BodyWithSourceMap<'db>,
    inferred: OnceCell<Arc<vlie_hir_queries::InferenceResult<'db>>>,
    unknown_call_lambdas: Option<FxHashSet<ScopeIdx<'db>>>,
}

/// The implicit receivers of the body `func` outside its lambdas, innermost
/// first. Every name of the body that no nearer binding answers asks for
/// them, and building them walks the classes around the body.
#[salsa::tracked(lru = 128, returns(clone))]
fn receivers_around_body<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<[Type<'db>]> {
    vlie_inference_bodies::ImplicitReceivers::of_body(db, func)
        .around
        .into()
}

/// The class of `outer` whose instance alone has the member `name` reads at
/// `scope`. `None` when the name binds to anything the body can reach, and,
/// while dependencies may still load, when a receiver or a supertype that
/// could have the name doesn't resolve.
fn inaccessible_owner<'db>(
    cx: &SemanticContext<'db>,
    receivers: &mut BodyReceivers<'_, 'db>,
    scope: ScopeIdx<'db>,
    used: NameUse<'_>,
    nested: &[TypeId<'db>],
    outer: &[TypeId<'db>],
) -> Option<TypeId<'db>> {
    let db = cx.db();
    let NameUse { name, called, .. } = used;
    let func = receivers.func;
    let body = receivers.body;
    let file = func.file(db);
    let imports = cx.import_map();
    let resolved = if called {
        vlie_name_resolution::resolve_name_in_body(
            db,
            &imports,
            func,
            body,
            scope,
            name,
            Namespace::Value,
            &vlie_inference_bodies::InferredFacts,
        )
    } else {
        // A name read with no call takes no function.
        vlie_name_resolution::resolve_kotlin_variable_in_body(
            db,
            &imports,
            func,
            body,
            scope,
            name,
            &vlie_inference_bodies::InferredFacts,
        )
    };
    let instance_member = |found: &ResolvedName<'db>| match *found {
        ResolvedName::Member {
            owner,
            member_index,
        } => is_instance_member(cx, owner, member_index),
        _ => false,
    };
    if resolved.is_empty() || !resolved.iter().all(instance_member) {
        return None;
    }
    // A name read with no call is answered by no function, wherever one is.
    let answering = |found| {
        if called {
            found
        } else {
            vlie_name_resolution::without_functions(db, file, found)
        }
    };
    let has_member = |class: TypeId<'db>| {
        !answering(vlie_name_resolution::members_over_type_closure(
            db, class, name, file,
        ))
        .is_empty()
    };
    // Every object is its own instance.
    let holder = outer.iter().copied().find(|&class| has_member(class))?;
    let is_object = |class: TypeId<'db>| {
        matches!(
            cx.type_decl(class).kind(db),
            DeclKind::Object | DeclKind::CompanionObject
        )
    };
    if is_object(holder)
        || nested
            .iter()
            .any(|&class| cx.type_decl(class).kind(db) == DeclKind::CompanionObject)
    {
        return None;
    }
    // On a complete classpath an unresolved written supertype contributes
    // no receiver, as FIR's error supertype does. An incomplete workspace
    // may still acquire a nearer declaration when its dependencies load.
    let incomplete = db
        .classpath_completeness()
        .is_some_and(|cc| cc.is_incomplete(db, file));
    let reachable = nested.iter().any(|&class| {
        has_member(class)
            || (incomplete && !vlie_inference_bodies::supertypes_resolved(db, cx.view(), class))
    }) || outer
        .iter()
        .filter_map(|&class| vlie_declaration_index::companion_type_id(db, class))
        .any(has_member)
        || !answering(vlie_name_resolution::resolve_name_in_class(
            db,
            &imports,
            file,
            &[],
            name,
            Namespace::Value,
        ))
        .is_empty();
    if reachable || classifier_answers(cx, used) {
        return None;
    }
    let inferred = receivers
        .inferred
        .get_or_init(|| vlie_inference_bodies::inference(db, func));
    if in_lambda_of_unknown_call(inferred, body, scope, &mut receivers.unknown_call_lambdas) {
        return None;
    }
    // A function literal's receiver, as `with(outer) { name }` gives one, and
    // an extension's. One that is no class type can still have the member.
    let around = receivers_around_body(db, func).to_vec();
    let received = vlie_inference_bodies::ImplicitReceivers { around }
        .at(db, &body.scopes, scope, inferred)
        .into_iter()
        .any(|receiver| match receiver.kind(db) {
            TypeKind::Applied { base, .. } => has_member(*base),
            _ => true,
        });
    if received
        || (incomplete && has_unresolved_receiver(cx, func, nested[0], body, scope, inferred))
    {
        return None;
    }
    Some(holder)
}

/// Whether a classifier in scope at `used` has its name and answers it: with
/// its object or companion object, or, for a call, with its constructor.
fn classifier_answers<'db>(cx: &SemanticContext<'db>, used: NameUse<'_>) -> bool {
    let db = cx.db();
    let node = match cx.cst_root().covering_element(used.range) {
        rowan::NodeOrToken::Node(node) => Some(node),
        rowan::NodeOrToken::Token(token) => token.parent(),
    };
    let Some(node) = node else {
        return false;
    };
    // Kotlin has no local object or interface.
    if cx.local_type_in_scope(&node, used.name) {
        return true;
    }
    let named = TypeRef::named([], Name::new(used.name.clone()));
    let Some(found) = cx.resolve_type_ref_at(&node, &named) else {
        return false;
    };
    if !used.called {
        return true;
    }
    let invokes = |class: TypeId<'db>| {
        !vlie_name_resolution::members_over_type_closure(db, class, "invoke", cx.file().file_id(db))
            .is_empty()
    };
    match cx.type_decl(found).kind(db) {
        DeclKind::Object | DeclKind::CompanionObject => invokes(found),
        DeclKind::Interface => {
            vlie_declaration_index::companion_type_id(db, found).is_some_and(invokes)
        }
        _ => true,
    }
}

/// Whether the extension `func`, a member of `class`, or a function literal
/// around `scope` has a receiver whose type doesn't resolve.
fn has_unresolved_receiver<'db>(
    cx: &SemanticContext<'db>,
    func: FunctionLoc<'db>,
    class: TypeId<'db>,
    body: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    inferred: &vlie_hir_queries::InferenceResult<'db>,
) -> bool {
    let db = cx.db();
    let of_literal = body
        .scopes
        .lambda_scopes(scope)
        .filter_map(|lambda| inferred.lambda_receiver(lambda))
        .any(|receiver| receiver.has_error(db));
    if of_literal {
        return true;
    }
    let tree = vlie_item_tree::queries::item_tree(db, cx.file());
    let written = match func.declaration(db, tree) {
        Some(function) => function.receiver_type.clone(),
        None => func
            .property_item(db, tree)
            .and_then(|property| property.receiver_type.clone()),
    };
    written.is_some_and(|ty| {
        vlie_name_resolution::resolve_type_ref_in_class_in(db, cx.view(), class, &ty).is_none()
    })
}

/// Whether the member of `owner` at `member_index` is read from an instance.
fn is_instance_member<'db>(
    cx: &SemanticContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    let decl = cx.type_decl(owner);
    decl.member(cx.db(), member_index).is_some_and(|member| {
        matches!(
            member.kind,
            MemberDeclKind::Method { .. } | MemberDeclKind::Property { .. }
        ) && !member.modifiers.contains(Modifiers::STATIC)
            && !member.modifiers.contains(Modifiers::CONST)
            && !member.modifiers.contains(Modifiers::COMPANION)
    })
}

/// Whether `scope` is in a function literal passed to a call that resolves to
/// nothing, which could give the literal any receiver.
fn in_lambda_of_unknown_call<'db>(
    inferred: &vlie_hir_queries::InferenceResult<'db>,
    body: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    cache: &mut Option<FxHashSet<ScopeIdx<'db>>>,
) -> bool {
    if body.scopes.lambda_scopes(scope).next().is_none() {
        return false;
    }
    let lambda_scopes = cache.get_or_insert_with(|| inferred.unresolved_call_lambda_scopes(body));
    let mut current = Some(scope);
    while let Some(s) = current {
        if lambda_scopes.contains(&s) {
            return true;
        }
        current = body.scopes.get(s).and_then(|data| data.parent());
    }
    false
}

/// The range of `name` where `expr` writes it. `None` for a read lowering
/// makes up, which the source doesn't write.
fn name_range<'db>(
    cx: &SemanticContext<'db>,
    body: &BodyWithSourceMap<'db>,
    expr: ExprId<'db>,
    name: &str,
    body_base: rowan::TextSize,
) -> Option<TextRange> {
    let ptr = body.source_map.expr_source(expr)?.as_ref()?;
    if ptr.kind() == SyntaxKind::STRING_REF {
        return Some(ptr.file_range(body_base));
    }
    // A node holds the trivia before its first token.
    let written = ptr
        .node_in_file(&cx.cst_root(), body_base)?
        .descendants_with_tokens()
        .filter_map(|child| child.into_token())
        .find(|token| !token.kind().is_trivia())?;
    (written.kind() == SyntaxKind::IDENT
        && vlie_parse_queries::identifier_name(written.text()) == name)
        .then(|| written.text_range())
}
