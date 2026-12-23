// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin redeclaration and conflict semantic checks (theme `K05`): two
//! declarations that share a scope and a name or a JVM signature collide.

use rustc_hash::FxHashMap;

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_parser::SyntaxNode;

use crate::semantic::common::ident_text;
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// The `KT_NAME` child of a Kotlin declaration, if it has a simple name.
fn kotlin_name_node(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.children().find(|c| c.kind() == SyntaxKind::KT_NAME)
}

/// The Kotlin classifier syntax kinds that introduce a named classifier into
/// their enclosing scope (`class`, `interface`, `object`, `typealias`).
const KOTLIN_CLASSIFIER_KINDS: &[SyntaxKind] = &[
    SyntaxKind::KT_CLASS_DECL,
    SyntaxKind::KT_OBJECT_DECL,
    SyntaxKind::KT_TYPEALIAS_DECL,
];

/// Buckets declarations by `(enclosing scope offset, simple name)` in pre-order
/// and flags every declaration after the first as a redeclaration. Shared by the
/// two Kotlin checks below, which differ only in the emitted kind and which
/// declaration nodes they visit.
#[derive(Default)]
struct KotlinNameBucket {
    /// `(enclosing scope offset, name, what else tells it apart) → count`.
    seen: FxHashMap<(u32, String, String), usize>,
}

impl KotlinNameBucket {
    fn record(
        &mut self,
        node: &SyntaxNode,
        distinction: String,
        kind: DiagnosticKind,
        out: &mut Vec<Diagnostic>,
    ) {
        let Some(name_node) = kotlin_name_node(node) else {
            return;
        };
        let Some(name) = ident_text(&name_node) else {
            return;
        };
        let scope = node
            .parent()
            .map(|p| u32::from(p.text_range().start()))
            .unwrap_or(0);
        let count = self
            .seen
            .entry((scope, name.clone(), distinction))
            .or_insert(0);
        *count += 1;
        if *count >= 2 {
            out.push(Diagnostic::with_args(
                kind,
                name_node.text_range(),
                [SmolStr::new(&name)],
            ));
        }
    }
}

/// K05001 — two property declarations in one scope share a simple name
/// (`val item = 1; val item = 2`), an extension receiver and context
/// parameters. Functions are excluded: same-named functions are governed by
/// overload resolution, not redeclaration.
pub struct KotlinRedeclarationCheck;

impl SemanticCheck for KotlinRedeclarationCheck {
    fn name(&self) -> &'static str {
        "KotlinRedeclarationCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KRedeclaration]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinRedeclarationVisitor::default())
    }
}

#[derive(Default)]
struct KotlinRedeclarationVisitor(KotlinNameBucket);

impl SemanticVisitor for KotlinRedeclarationVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_PROPERTY_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if is_hidden_by_deprecation(node) {
            return;
        }
        // A receiver that doesn't resolve is never taken for another's.
        if let Some(inputs) = receiver_and_context_key(node, cx) {
            self.0
                .record(node, inputs, DiagnosticKind::KRedeclaration, out);
        }
    }
}

/// K05002 — two classifiers (`class`, `object`, `typealias`) in one scope share a
/// simple name (`class Box; typealias Box = List<Int>`).
pub struct KotlinClassifierRedeclarationCheck;

impl SemanticCheck for KotlinClassifierRedeclarationCheck {
    fn name(&self) -> &'static str {
        "KotlinClassifierRedeclarationCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KClassifierRedeclaration]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinClassifierRedeclarationVisitor::default())
    }
}

#[derive(Default)]
struct KotlinClassifierRedeclarationVisitor(KotlinNameBucket);

impl SemanticVisitor for KotlinClassifierRedeclarationVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        KOTLIN_CLASSIFIER_KINDS
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        self.0.record(
            node,
            String::new(),
            DiagnosticKind::KClassifierRedeclaration,
            out,
        );
    }
}

// ── K05003 KConflictingOverloads ──────────────────────────────────────────────

/// K05003 — two function declarations in one scope share a name and an identical
/// parameter-type signature, extension receiver and context parameters
/// included.
///
/// Sound subset: the signature key is built only from *resolved* declared types —
/// each parameter (and extension receiver) type is resolved to its canonical
/// `TypeId`, recursing through type arguments and preserving nullability, arrays,
/// function types, and `vararg`. If any parameter type fails to resolve (an
/// unresolved reference or a type parameter), the function is skipped entirely, so
/// the check never guesses a collision. No expression inference is needed.
pub struct KotlinConflictingOverloadsCheck;

impl SemanticCheck for KotlinConflictingOverloadsCheck {
    fn name(&self) -> &'static str {
        "KotlinConflictingOverloadsCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KConflictingOverloads]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinConflictingOverloadsVisitor::default())
    }
}

#[derive(Default)]
struct KotlinConflictingOverloadsVisitor {
    /// `(enclosing scope offset, name, signature key) → count`.
    seen: FxHashMap<(u32, String, String), usize>,
}

impl SemanticVisitor for KotlinConflictingOverloadsVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_FUN_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(name_node) = kotlin_name_node(node) else {
            return;
        };
        let Some(name) = ident_text(&name_node) else {
            return;
        };
        if is_hidden_by_deprecation(node) {
            return;
        }
        let Some(sig) = overload_signature_key(node, cx) else {
            return; // an unresolved / type-parameter signature is never compared
        };
        let scope = node
            .parent()
            .map(|p| u32::from(p.text_range().start()))
            .unwrap_or(0);
        let count = self.seen.entry((scope, name.clone(), sig)).or_insert(0);
        *count += 1;
        if *count >= 2 {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KConflictingOverloads,
                name_node.text_range(),
                [SmolStr::new(&name)],
            ));
        }
    }
}

/// Whether `node` is annotated `@Deprecated(level = DeprecationLevel.HIDDEN)`,
/// which leaves its name free for another declaration.
fn is_hidden_by_deprecation(node: &SyntaxNode) -> bool {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .flat_map(|list| list.children())
        .filter(|c| c.kind() == SyntaxKind::KT_ANNOTATION)
        .any(|annotation| {
            let names = annotation
                .descendants_with_tokens()
                .filter_map(|e| e.into_token())
                .filter(|t| t.kind() == SyntaxKind::IDENT);
            let mut deprecated = false;
            for name in names {
                match name.text() {
                    "Deprecated" => deprecated = true,
                    "HIDDEN" if deprecated => return true,
                    _ => {}
                }
            }
            false
        })
}

/// Build a canonical signature key for a function, or `None` if any part fails to
/// resolve (so the function is excluded from overload comparison).
fn overload_signature_key(node: &SyntaxNode, cx: &SemanticContext<'_>) -> Option<String> {
    let mut key = type_parameters_key(node);
    key.push_str(&receiver_and_context_key(node, cx)?);
    key.push('(');
    for list in node
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_PARAM_LIST)
    {
        for param in list.children().filter(|c| c.kind() == SyntaxKind::KT_PARAM) {
            if param_is_vararg(&param) {
                key.push_str("vararg ");
            }
            let ty = param.children().find(|c| is_kt_type_node(c.kind()))?;
            key.push_str(&type_node_key(&ty, cx)?);
            key.push(',');
        }
    }
    key.push(')');
    Some(key)
}

/// The part of a function's signature its type parameters make, which is
/// their number: `fun <T> f()` and `fun f()` are two overloads, and two
/// functions whose bounds alone differ conflict.
fn type_parameters_key(node: &SyntaxNode) -> String {
    let count = node
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM_LIST)
        .flat_map(|list| list.children())
        .filter(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM)
        .count();
    format!("<{count}>")
}

/// The part of a declaration's signature its context parameters and its
/// extension receiver make, or `None` if any of their types fails to
/// resolve. Empty for a declaration with neither.
fn receiver_and_context_key(node: &SyntaxNode, cx: &SemanticContext<'_>) -> Option<String> {
    let mut key = String::new();
    let in_parameter_list = node
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_PARAM_LIST)
        .flat_map(|list| list.children());
    let context = node
        .children()
        .chain(in_parameter_list)
        .filter(|c| c.kind() == SyntaxKind::KT_CONTEXT_RECEIVER_LIST)
        .flat_map(|list| list.children())
        .filter(|c| c.kind() == SyntaxKind::KT_PARAM);
    for param in context {
        let ty = param.children().find(|c| is_kt_type_node(c.kind()))?;
        key.push_str("context:");
        key.push_str(&type_node_key(&ty, cx)?);
        key.push('|');
    }
    if let Some(recv) = node
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_RECEIVER_TYPE)
    {
        let ty = recv.children().find(|c| is_kt_type_node(c.kind()))?;
        key.push_str("recv:");
        key.push_str(&type_node_key(&ty, cx)?);
        key.push('|');
    }
    Some(key)
}

fn param_is_vararg(param: &SyntaxNode) -> bool {
    param
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .flat_map(|m| m.children_with_tokens())
        .filter_map(|c| c.into_token())
        .any(|t| t.kind() == SyntaxKind::IDENT && t.text() == "vararg")
}

fn is_kt_type_node(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_USER_TYPE
            | SyntaxKind::KT_NULLABLE_TYPE
            | SyntaxKind::KT_FUNCTION_TYPE
            | SyntaxKind::KT_PAREN_TYPE
            | SyntaxKind::KT_DEFINITELY_NON_NULL_TYPE
    )
}

fn type_node_key(ty: &SyntaxNode, cx: &SemanticContext<'_>) -> Option<String> {
    canon_type_ref(&vlie_def::kotlin_type_ref(ty), cx, ty)
}

/// Canonicalize a `TypeRef` to a comparable string, resolving every named head to
/// its `TypeId`. Returns `None` on any unresolved head or unsupported form, so an
/// incomplete signature is never treated as matching another.
/// `at` is the type node `tr` was read from, whose enclosing classes scope
/// every name in it.
fn canon_type_ref(
    tr: &vlie_def::TypeRef,
    cx: &SemanticContext<'_>,
    at: &SyntaxNode,
) -> Option<String> {
    use vlie_def::TypeRef;
    use vlie_types::Nullability;
    match tr {
        TypeRef::Named {
            type_args,
            nullable,
            ..
        } => {
            let tid = cx.resolve_type_ref_at(at, tr)?;
            let base = format!("{:?}", tid.fqn(cx.db()));
            let mut args = Vec::with_capacity(type_args.len());
            for a in type_args.iter() {
                args.push(canon_type_ref(a, cx, at)?);
            }
            let nul = if *nullable == Nullability::Nullable {
                "?"
            } else {
                ""
            };
            Some(format!("{base}<{}>{nul}", args.join(",")))
        }
        TypeRef::Array { element, .. } => Some(format!("[{}]", canon_type_ref(element, cx, at)?)),
        TypeRef::Primitive(p) => Some(format!("p:{p:?}")),
        TypeRef::Annotated { inner, .. } => canon_type_ref(inner, cx, at),
        TypeRef::DefinitelyNonNull(inner) => {
            Some(format!("{} & Any", canon_type_ref(inner, cx, at)?))
        }
        TypeRef::Function {
            context,
            receiver,
            params,
            ret,
            suspend,
            nullable,
        } => {
            let recv = match receiver {
                Some(r) => format!("{}.", canon_type_ref(r, cx, at)?),
                None => String::new(),
            };
            let mut ps = Vec::with_capacity(params.len());
            for p in context.iter().chain(params.iter()) {
                ps.push(canon_type_ref(p, cx, at)?);
            }
            let nul = if *nullable == Nullability::Nullable {
                "?"
            } else {
                ""
            };
            let s = if *suspend { "suspend " } else { "" };
            Some(format!(
                "{s}fn {recv}({})->{}{nul}",
                ps.join(","),
                canon_type_ref(ret, cx, at)?
            ))
        }
        // Wildcards, intersections, and error types are not comparable soundly.
        _ => None,
    }
}
