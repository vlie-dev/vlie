// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J09010 `RawTypeUse`: a raw type named (JLS 4.8), a generic class or
//! interface without type arguments or a non-static member class of a raw
//! type, which javac reports in its `rawtypes` category, off by default.
//!
//! javac leaves alone the places a raw type is the only spelling: the type a
//! class literal names, an `instanceof` tests without a pattern or a cast
//! converts to, each of them an array of one included, an import, and a
//! record pattern, whose type arguments inference supplies. A type
//! argument inside such a type is a use of its own. A name that only
//! qualifies another, `Map` in `Map.Entry`, is no use of its own either.

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::{AstNode, SyntaxNode, ast::java::ClassType};
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::common::{
    resolve_class_including_local, resolved_java_class_type,
};
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// J09010 at a raw generic class or raw-enclosed inner class type reference.
pub struct RawTypeUseCheck;

impl SemanticCheck for RawTypeUseCheck {
    fn name(&self) -> &'static str {
        "RawTypeUseCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::RawTypeUse]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(RawTypeUseVisitor)
    }
}

struct RawTypeUseVisitor;

impl SemanticVisitor for RawTypeUseVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_TYPE]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if !cx.check_enabled(DiagnosticKind::RawTypeUse) {
            return;
        }
        vlie_runtime::counters::record_check(DiagnosticKind::RawTypeUse);
        if ClassType::cast(node.clone())
            .and_then(|ty| ty.referenced_type_arguments())
            .is_some()
            || exempt_position(node)
            || argument_of_outer_class_type(node, cx)
        {
            return;
        }
        let Some(name) = node
            .children()
            .filter(|c| c.kind() == SyntaxKind::NAME_REF)
            .last()
            .and_then(|n| {
                n.children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| t.kind() == SyntaxKind::IDENT)
            })
        else {
            return;
        };
        let type_ref = vlie_item_tree::java_type_ref(node);
        let Some(tid) = raw_class(cx, node, &type_ref) else {
            return;
        };
        let fqn = tid.fqn(cx.db());
        let classes = fqn.class_path.join(".");
        let qualified = if fqn.package.is_empty() {
            classes
        } else {
            format!("{}.{classes}", fqn.package)
        };
        // javac reports a qualified name at its last `.`.
        let at = node
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .filter(|t| t.kind() == SyntaxKind::DOT)
            .last()
            .map_or(name.text_range(), |dot| dot.text_range());
        out.push(Diagnostic::with_args(
            DiagnosticKind::RawTypeUse,
            at,
            [SmolStr::from(qualified)],
        ));
    }
}

/// Whether the class type `node` is a type argument, or an array of one, of
/// a `java.lang.Class<...>` that is itself no type argument: javac's
/// `Check.Validator.visitTypeApply` validates the arguments of an outermost
/// `Class` without its raw check, so `Class<Job>` of a generic `Job` is no
/// raw use, while `List<Class<Job>>` is.
fn argument_of_outer_class_type(node: &SyntaxNode, cx: &SemanticContext<'_>) -> bool {
    let Some(list) = node
        .ancestors()
        .skip(1)
        .find(|a| !matches!(a.kind(), SyntaxKind::ARRAY_TYPE | SyntaxKind::TYPE_ARG))
        .filter(|a| a.kind() == SyntaxKind::TYPE_ARG_LIST)
    else {
        return false;
    };
    let Some(class_type) = list.parent().filter(|p| p.kind() == SyntaxKind::CLASS_TYPE) else {
        return false;
    };
    let outer = !class_type
        .ancestors()
        .skip(1)
        .take_while(|a| {
            matches!(
                a.kind(),
                SyntaxKind::ARRAY_TYPE
                    | SyntaxKind::TYPE_ARG
                    | SyntaxKind::TYPE_ARG_LIST
                    | SyntaxKind::CLASS_TYPE
                    | SyntaxKind::WILDCARD_TYPE
            )
        })
        .any(|a| a.kind() == SyntaxKind::TYPE_ARG_LIST);
    if !outer {
        return false;
    }
    let type_ref = vlie_item_tree::java_type_ref(&class_type);
    cx.resolve_type_ref_at(&class_type, &type_ref)
        .is_some_and(|tid| tid.is(cx.db(), vlie_salsa::WellKnownType::JavaLangClass))
}

/// The class named raw at this position, if any. Resolved declaration
/// identity and the class's own type parameters cover ordinary raw uses;
/// member classes additionally need the enclosing instance from this scope.
fn raw_class<'db>(
    cx: &SemanticContext<'db>,
    node: &SyntaxNode,
    type_ref: &vlie_item_tree::TypeRef,
) -> Option<vlie_salsa::TypeId<'db>> {
    let db = cx.db();
    let view = cx.view();
    let resolved = resolve_class_including_local(cx, node, type_ref);
    if let Some(tid) = resolved {
        if !vlie_hir_queries::class_type_params(db, view, tid).is_empty() {
            return Some(tid);
        }
        if !vlie_inference_bodies::is_generic_class(db, view, tid) {
            return None;
        }
    }
    let (tid, ty) = resolved_java_class_type(cx, node, type_ref)?;
    vlie_inference_bodies::is_raw_class_type(db, view, ty).then_some(tid)
}

/// Whether the class type sits where javac takes a raw type as written: as
/// the type, or an array of it, of a class literal, of an `instanceof` with
/// no pattern, of a cast or of an import, as a subclass a `permits` clause
/// names, or as the qualifier of another class type.
fn exempt_position(node: &SyntaxNode) -> bool {
    use SyntaxKind::*;
    if node.parent().is_some_and(|p| p.kind() == CLASS_TYPE) {
        return true;
    }
    // An annotated type in an expression, the qualifier of `@A T::new` or
    // `@A T.class`, sits in a `NAME_EXPR` of its own, which says nothing about
    // where the type is.
    let outside_the_type = node
        .ancestors()
        .skip(1)
        .find(|a| !matches!(a.kind(), ARRAY_TYPE | NAME_EXPR));
    outside_the_type.is_some_and(|a| match a.kind() {
        // An array constructor reference, `List[]::new`, creates the array
        // a raw type's array is.
        CAST_EXPR | CLASS_LITERAL_EXPR | IMPORT_DECL | METHOD_REF_EXPR => true,
        // A `permits` clause names classes, not types (JLS 8.1.6), so a
        // generic subclass there is no raw use: junit's
        // `permits AbstractConfiguration, ..`.
        PERMITS_LIST => true,
        // A record pattern's raw type takes the type arguments inference
        // gives it from the type it matches (JLS 18.5.5), so it is no raw
        // use while they infer.
        RECORD_PATTERN => true,
        // `instanceof List` parses its bare type as a pattern with no
        // variable; `instanceof List l` is a type pattern, a use.
        TYPE_PATTERN => {
            !a.children().any(|c| c.kind() == NAME)
                && a.parent().is_some_and(|p| p.kind() == INSTANCEOF_EXPR)
        }
        _ => false,
    })
}
