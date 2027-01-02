// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Overriding & inheritance semantic checks (theme `EJ13`).
//!
//! Structural supertype-list rules that run over the resolved model: they
//! resolve each `extends`/`implements` reference to its declaration and inspect
//! the supertype closure. Ranges come from the CST (`cx.cst_root()`), which the
//! diet item tree does not carry.

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_analysis_semantic_context::semantic::common::class_item_of;
use vlie_analysis_semantic_context::semantic::common::last_ident;
use vlie_declaration_types::DeclKind;
use vlie_diagnostics::Diagnostic;
use vlie_item_tree::MemberItem;
use vlie_item_tree::Name;
use vlie_item_tree::TypeRef;
use vlie_parse_queries::AstNode;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::ast::java::modifier_annotations;
use vlie_salsa::TypeId;
use vlie_salsa::WellKnownAnnotation;
use vlie_syntax_kind::SyntaxKind;

mod abstract_methods;
mod conflicts;
mod cycles;
mod hierarchy;
mod members;
mod overrides;

pub use self::abstract_methods::AbstractMethodNotImplementedCheck;
pub use self::conflicts::{
    ConcreteInheritanceConflictCheck, InheritsGenericWithDifferentArgsCheck,
};
pub use self::hierarchy::{
    CannotInheritFromFinalCheck, CyclicInheritanceCheck, EnumSubclassCheck, InterfaceRoleCheck,
    InvalidSupertypeCheck, RepeatedInterfaceCheck,
};
pub use self::members::{
    AnonymousDiamondMethodCheck, DefaultOverridesObjectMemberCheck, EqualsWithoutHashCodeCheck,
    NameClashSameErasureCheck,
};
pub use self::overrides::{NotAnOverrideCheck, OverrideRulesCheck};

/// The base type name of a `CLASS_TYPE` node — the last `NAME_REF` that is a
/// direct child (so type arguments inside a `TYPE_ARG_LIST` are ignored, unlike
/// `last_ident`, which would return a generic argument's name).
fn class_type_base_name(class_type: &SyntaxNode) -> Option<SmolStr> {
    class_type_name_ref_idents(class_type).last().cloned()
}

/// Every direct-child `NAME_REF` segment's `IDENT` text, in source order
/// (`a.b.C` → `["a", "b", "C"]`). Shared by [`class_type_base_name`] (the
/// last segment) and [`class_type_qualified_ref`] (the full dotted path).
fn class_type_name_ref_idents(class_type: &SyntaxNode) -> Vec<SmolStr> {
    class_type
        .children()
        .filter(|c| c.kind() == SyntaxKind::NAME_REF)
        .filter_map(|nr| {
            nr.children_with_tokens()
                .filter_map(|c| c.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| SmolStr::new(t.text()))
        })
        .collect()
}

/// A `CLASS_TYPE` node's full dotted reference (`ListView.Iterator` →
/// qualifier `["ListView"]`, name `"Iterator"`), not just its last segment —
/// needed to resolve a qualified `extends`/`implements` entry to the right
/// declaration (a nested type reached through its own enclosing class, not
/// an unrelated same-simple-name top-level type). `named_ref`'s bare form
/// silently dropped every qualifier segment, so `extends Outer.Inner`
/// resolved "Inner" through ordinary unqualified scope resolution instead
/// of walking through `Outer` — landing on any other same-named type
/// (`ListView.Iterator`, implementing `java.util.Iterator`, resolved as
/// `io.vavr.collection.Iterator`, an unrelated interface) and misreporting
/// a perfectly legal `extends` as `J14009`.
fn class_type_qualified_ref(class_type: &SyntaxNode) -> Option<TypeRef> {
    let idents = class_type_name_ref_idents(class_type);
    let (name, qualifier) = idents.split_last()?;
    Some(TypeRef::named(
        qualifier
            .iter()
            .map(|s| Name::new(s.as_str()))
            .collect::<Vec<_>>(),
        Name::new(name.as_str()),
    ))
}

/// Whether `tid` resolves to an `enum` type, including body-local enums.
fn is_enum(cx: &SemanticContext<'_>, tid: TypeId<'_>) -> bool {
    if let Some(item) = vlie_hir_queries::local_class_item(cx.db(), tid) {
        return item.kind == vlie_item_tree::ClassKind::Enum;
    }
    matches!(cx.type_decl(tid).kind(cx.db()), DeclKind::Enum)
}

/// Whether the first bound in `TYPE_BOUND` names an in-scope type variable
/// followed by additional bounds, which `MalformedBoundsCheck` (`J09009`)
/// reports without checking trailing bounds further.
fn first_bound_is_type_variable_with_tail(bound: &SyntaxNode, cx: &SemanticContext<'_>) -> bool {
    let mut bounds = bound
        .children()
        .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE);
    let Some(first) = bounds.next() else {
        return false;
    };
    if bounds.next().is_none() {
        return false;
    }
    matches!(
        class_type_qualified_ref(&first),
        Some(TypeRef::Named { qualifier, name, .. })
            if qualifier.is_empty() && cx.names_type_variable(&first, name.as_str())
    )
}

/// The `@Override` annotation on a `METHOD_DECL`, where javac reports the
/// override errors it checks (JLS 9.6.4.4).
fn override_annotation(cx: &SemanticContext<'_>, method: &SyntaxNode) -> Option<SyntaxNode> {
    modifier_annotations(method)
        .find(|ann| {
            last_ident(ann.syntax()).is_some_and(|n| n == "Override")
                && names_java_lang_override(cx, ann.syntax())
        })
        .map(|ann| ann.syntax().clone())
}

/// Whether `annotation`, named `Override`, is `java.lang.Override`: a member
/// or imported annotation interface named `Override` shadows it (JLS 6.4.1),
/// and javac checks only `java.lang.Override`'s use (`Check.checkOverrideAnnotations`).
/// A name that resolves to nothing is read as `java.lang.Override`.
fn names_java_lang_override(cx: &SemanticContext<'_>, annotation: &SyntaxNode) -> bool {
    let Some(type_ref) = vlie_analysis_symbols::annotation_syntax::annotation_type_ref(annotation)
    else {
        return true;
    };
    match cx.resolve_type_ref_at(annotation, &type_ref) {
        Some(tid) => tid
            .fqn(cx.db())
            .is_annotation(WellKnownAnnotation::Override),
        None => true,
    }
}

/// The significant identifier range of a written method declaration.
fn method_name_range(method: &SyntaxNode) -> Option<TextRange> {
    method
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME)?
        .children_with_tokens()
        .find(|token| token.kind() == SyntaxKind::IDENT)
        .map(|token| token.text_range())
}

/// Adds the overridden source method's name as a related location. A class
/// file has no source range to show (REQ-3420).
fn with_overridden<'db>(
    diagnostic: Diagnostic,
    cx: &SemanticContext<'db>,
    owner: TypeId<'db>,
    index: u32,
) -> Diagnostic {
    let db = cx.db();
    let location = if vlie_hir_queries::is_local_or_anonymous(db, owner) {
        vlie_hir_queries::inner_member_function(db, owner, index).and_then(|func| {
            let syntax = vlie_hir_queries::function_declaration_node(db, func)?;
            Some((func.file(db), method_name_range(&syntax)?))
        })
    } else if let vlie_salsa::DeclOrigin::Source(file) = owner.origin(db) {
        class_item_of(cx, owner).and_then(|item| {
            let MemberItem::Method(method) = item.members.get(index as usize)? else {
                return None;
            };
            let source = db.lookup_file(file)?;
            let range =
                *vlie_hir_queries::decl_name_ranges(db, source).get(method.ast_id.0 as usize)?;
            Some((file, range))
        })
    } else {
        None
    };
    match location {
        Some((file, range)) => diagnostic.with_related(file, range, "overridden method"),
        None => diagnostic,
    }
}
