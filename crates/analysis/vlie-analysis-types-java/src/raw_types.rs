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
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::{
    SemanticCheck, SemanticContext, SemanticVisitor, enclosing_class_path,
};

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
        if node
            .descendants()
            .any(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST && is_qualifier_part(node, &c))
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
        let Some(tid) = cx.resolve_type_ref_at(node, &type_ref) else {
            return;
        };
        if !is_raw(cx, node, &type_ref, tid) {
            return;
        }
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

/// Whether `list`, a type-argument list under the class type `node`, gives
/// arguments to `node`'s class or a class qualifying it, rather than sitting
/// inside one of those arguments.
fn is_qualifier_part(node: &SyntaxNode, list: &SyntaxNode) -> bool {
    list.parent().is_some_and(|p| {
        p == *node
            || (p.kind() == SyntaxKind::CLASS_TYPE
                && p.ancestors()
                    .skip(1)
                    .take_while(|a| a.kind() == SyntaxKind::CLASS_TYPE)
                    .any(|a| a == *node))
    })
}

/// Whether the class type `node`, named without type arguments and resolved
/// to `tid`, denotes a raw type: `tid` is generic, or it is a non-static
/// member class whose enclosing type is raw, which the type the scope around
/// the name gives decides.
fn is_raw<'db>(
    cx: &SemanticContext<'db>,
    node: &SyntaxNode,
    type_ref: &vlie_item_tree::TypeRef,
    tid: vlie_salsa::TypeId<'db>,
) -> bool {
    let db = cx.db();
    if !cx.type_decl(tid).type_params(db).is_empty() {
        return true;
    }
    let view = cx.view();
    if !std::iter::successors(
        vlie_declaration_index::enclosing_instance_class_in(db, view, tid),
        |c| vlie_declaration_index::enclosing_instance_class_in(db, view, *c),
    )
    .any(|c| !cx.type_decl(c).type_params(db).is_empty())
    {
        return false;
    }
    // The class whose body the name is written in, none for a name outside
    // every class body; a local class's is left undecided rather than
    // guessed.
    let path = enclosing_class_path(db, cx.file().file_id(db), node);
    let lexical = match path.split_last() {
        None => None,
        Some((last, outer)) => {
            let lexical_ref = vlie_item_tree::TypeRef::named(
                outer
                    .iter()
                    .map(|s| vlie_item_tree::Name::new(s.as_str()))
                    .collect::<Vec<_>>(),
                vlie_item_tree::Name::new(last.as_str()),
            );
            let Some(lexical) = vlie_name_resolution::resolve_type_ref_to_id_in_class_scope(
                db,
                &cx.import_map(),
                &lexical_ref,
                &[],
            ) else {
                return false;
            };
            Some(lexical)
        }
    };
    matches!(
        vlie_inference_bodies::java_class_type_rawness(db, &cx.import_map(), type_ref, lexical),
        Some((named, true)) if named == tid
    )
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
