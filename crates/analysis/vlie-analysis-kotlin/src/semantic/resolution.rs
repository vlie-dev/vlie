// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin resolution semantic checks (theme `EK06`) — the structural subset.
//!
//! This module checks type references in declaration and type-test positions
//! without expression inference. The use-site rules whose decision depends on
//! expression types live in the inference walk. A dotted package spelling in
//! value position is also checked here.
//!
//! Type references read the lexical declaration scopes, import map and
//! classpath. The gold classpath contains the Kotlin standard library so
//! its types resolve through the same declaration lookup as other types.
//!
//! An unresolved type reference is reported only when each of these holds:
//!
//! - the type node is a `KT_USER_TYPE` (a *named* reference); nullable/function/
//!   parenthesized wrappers are unwrapped and their inner named heads checked,
//!   never the wrapper itself;
//! - the simple name is non-empty (error nodes are skipped);
//! - a bare (unqualified) name is **not** an in-scope type parameter (`T`, `R`, …)
//!   gathered from every enclosing function/class/type-alias type-parameter list;
//! - lexical scope contains no declaration recognized by the syntax fallback
//!   for local or recovery declarations, or a modeled member alias is on a
//!   cycle that the name is a part of;
//! - lexical class resolution returns `None` (source and classpath both miss),
//!   and the name denotes no declared alias.
//!
//! A name that several declarations of one scope share, as two star imports
//! bring in, is no unresolved one: [`KotlinAmbiguousClassifierCheck`] reports it
//! as K06008.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_declarations_kotlin::ClassifierLookup;
use vlie_declaration_types::{DeclKind, MemberDeclKind};
use vlie_item_tree::{Name, TypeRef};
use vlie_declaration_index::TypeAliasLoc;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::Nullability;

use vlie_analysis_semantic_context::semantic::{
    SemanticCheck, SemanticContext, SemanticVisitor, kotlin_type_parameter_at,
};

/// Container kinds whose *direct* type-node children are type references we
/// resolve. Every entry exposes a genuine type reference whose resolution needs
/// only the import map plus the classpath — never the type of an expression — so
/// the check stays sound. A container's non-type children (an operand expression,
/// a value/range `when` condition) are simply not type nodes and are skipped.
const TYPE_POSITION_KINDS: &[SyntaxKind] = &[
    // `fun f(x: T)` — value parameter type; `(val x: T)` — constructor parameter.
    SyntaxKind::KT_PARAM,
    SyntaxKind::KT_CLASS_PARAM,
    // `fun f(): T` — the return type is a direct `KT_USER_TYPE` child of the fn.
    SyntaxKind::KT_FUN_DECL,
    // `fun T.ext()` — extension receiver.
    SyntaxKind::KT_RECEIVER_TYPE,
    // `val p: T` — property/val/var type.
    SyntaxKind::KT_PROPERTY_DECL,
    // `class C : Base(), Iface`, `object : T {}` — each supertype.
    SyntaxKind::KT_DELEGATION_SPECIFIER,
    // `<T : Bound>` and `where T : Bound` — type-parameter bounds.
    SyntaxKind::KT_TYPE_PARAM,
    SyntaxKind::KT_TYPE_CONSTRAINT,
    // `x as T` / `x as? T` — the cast target type (independent of `x`'s type).
    SyntaxKind::KT_AS_EXPR,
    // `x is T` — the checked type (independent of `x`'s type).
    SyntaxKind::KT_IS_EXPR,
    // `when (x) { is T -> … }` — the type operand of an `is` condition. Value and
    // range conditions have no direct type-node child and are skipped.
    SyntaxKind::KT_WHEN_CONDITION,
    // `typealias Foo = T` — the expanded (right-hand-side) type. The alias name is
    // a `KT_NAME`, not a type node, so only the RHS is checked.
    SyntaxKind::KT_TYPEALIAS_DECL,
];

/// Kotlin type-node kinds. A `KT_USER_TYPE` is the only *named* form; the rest
/// are wrappers we descend into to reach the named heads inside them.
pub(crate) fn is_type_node(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_USER_TYPE
            | SyntaxKind::KT_NULLABLE_TYPE
            | SyntaxKind::KT_FUNCTION_TYPE
            | SyntaxKind::KT_PAREN_TYPE
            | SyntaxKind::KT_DEFINITELY_NON_NULL_TYPE
    )
}

/// Whether nested parameter and receiver positions are visited independently.
#[derive(Copy, Clone)]
pub(super) enum TypePositions {
    Separate,
    Nested,
}

/// Iterate the named heads in a type's syntax, including its type arguments.
/// Qualifier prefixes contribute type arguments but no separate head. Only
/// grammar type containers are traversed: annotations and parameter defaults
/// are expressions and cannot leak a declaration's visibility.
pub(super) fn type_heads(
    root: &SyntaxNode,
    positions: TypePositions,
) -> impl Iterator<Item = SyntaxNode> {
    let mut pending = vec![root.clone()];
    std::iter::from_fn(move || {
        while let Some(node) = pending.pop() {
            let kind = node.kind();
            pending.extend(node.children().filter(|child| {
                let child_kind = child.kind();
                if matches!(positions, TypePositions::Separate)
                    && TYPE_POSITION_KINDS.contains(&child_kind)
                {
                    return false;
                }
                if kind == SyntaxKind::KT_USER_TYPE {
                    return matches!(
                        child_kind,
                        SyntaxKind::KT_USER_TYPE | SyntaxKind::KT_TYPE_ARG_LIST
                    );
                }
                is_type_node(child_kind)
                    || matches!(
                        child_kind,
                        SyntaxKind::KT_TYPE_ARG_LIST
                            | SyntaxKind::KT_TYPE_PROJECTION
                            | SyntaxKind::KT_PARAM_LIST
                            | SyntaxKind::KT_PARAM
                            | SyntaxKind::KT_RECEIVER_TYPE
                            | SyntaxKind::KT_CONTEXT_RECEIVER_LIST
                    )
            }));
            if kind == SyntaxKind::KT_USER_TYPE
                && !node
                    .parent()
                    .is_some_and(|p| p.kind() == SyntaxKind::KT_USER_TYPE)
            {
                return Some(node);
            }
        }
        None
    })
}

/// K06010 — a bare **package name** stands in expression (value) position, e.g.
/// `val x = java.util`. A dotted path whose every segment forms a real package and
/// which is not the receiver of a further member access, nor a call callee, nor in
/// a type/import/package position, is a package used where a value is required.
pub struct KotlinExpressionExpectedPackageCheck;

impl SemanticCheck for KotlinExpressionExpectedPackageCheck {
    fn name(&self) -> &'static str {
        "KotlinExpressionExpectedPackageCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KExpressionExpectedPackageFound]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinExpressionExpectedPackageVisitor)
    }
}

struct KotlinExpressionExpectedPackageVisitor;

impl SemanticVisitor for KotlinExpressionExpectedPackageVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_DOT_EXPR]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // Only the *outermost* dotted path in a value position is a candidate: skip
        // a node that is the receiver of a further access or the callee of a call
        // (then it is a qualifier, not a standalone value), and anything under an
        // import or package directive.
        let Some(parent) = node.parent() else {
            return;
        };
        if matches!(
            parent.kind(),
            SyntaxKind::KT_DOT_EXPR | SyntaxKind::KT_CALL_EXPR | SyntaxKind::KT_SAFE_ACCESS_EXPR
        ) && parent.children().next().as_ref() == Some(node)
        {
            return;
        }
        if node.ancestors().any(|a| {
            matches!(
                a.kind(),
                SyntaxKind::KT_IMPORT_DIRECTIVE | SyntaxKind::KT_PACKAGE_DIRECTIVE
            )
        }) {
            return;
        }

        let Some(segments) = dotted_name_segments(node) else {
            return;
        };
        let joined = segments
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join(".");
        // The whole path must be a real package (so no member follows it) and must
        // not itself name a type — then it is a bare package used as a value.
        if !vlie_declaration_index::package_exists(cx.db(), vlie_core::Language::Kotlin, &joined) {
            return;
        }
        let Some((name, qualifier)) = segments.split_last() else {
            return;
        };
        let type_ref = TypeRef::named(
            qualifier
                .iter()
                .map(|s| Name::new(s.as_str()))
                .collect::<Box<[_]>>(),
            Name::new(name.as_str()),
        );
        if cx.resolve_type_ref_at(node, &type_ref).is_some() {
            return;
        }
        out.push(Diagnostic::with_args(
            DiagnosticKind::KExpressionExpectedPackageFound,
            node.text_range(),
            [SmolStr::new(joined)],
        ));
    }
}

/// Extract a dotted path consisting exclusively of name references. A call,
/// parenthesized expression or other computed receiver is never a package path.
fn dotted_name_segments(node: &SyntaxNode) -> Option<Vec<SmolStr>> {
    fn name(node: &SyntaxNode) -> Option<SmolStr> {
        let reference = match node.kind() {
            SyntaxKind::KT_NAME_REF => node.clone(),
            SyntaxKind::KT_NAME_EXPR => {
                let mut children = node.children();
                let reference = children.next()?;
                if reference.kind() != SyntaxKind::KT_NAME_REF || children.next().is_some() {
                    return None;
                }
                reference
            }
            _ => return None,
        };
        reference
            .children_with_tokens()
            .filter_map(|child| child.into_token())
            .find(|token| token.kind() == SyntaxKind::IDENT)
            .map(|token| SmolStr::new(vlie_parse_queries::identifier_name(token.text())))
    }
    let mut reversed = Vec::new();
    let mut current = node.clone();
    while current.kind() == SyntaxKind::KT_DOT_EXPR {
        let mut children = current.children();
        let receiver = children.next()?;
        reversed.push(name(&children.next()?)?);
        if children.next().is_some() {
            return None;
        }
        current = receiver;
    }
    reversed.push(name(&current)?);
    reversed.reverse();
    Some(reversed)
}

/// K06001 — a named type reference in a declaration position resolves to no
/// declaration (not a type parameter, not a same-file type, not on the classpath).
pub struct KotlinUnresolvedTypeRefCheck;

impl SemanticCheck for KotlinUnresolvedTypeRefCheck {
    fn name(&self) -> &'static str {
        "KotlinUnresolvedTypeRefCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::KEnumEntryAsType,
            DiagnosticKind::KUnresolvedTypeRef,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinUnresolvedTypeRefVisitor)
    }
}

struct KotlinUnresolvedTypeRefVisitor;

impl SemanticVisitor for KotlinUnresolvedTypeRefVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        TYPE_POSITION_KINDS
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let type_params = in_scope_type_param_names(node);
        for child in node.children() {
            if is_type_node(child.kind()) {
                self.check_type(&child, cx, &type_params, out);
            }
        }
    }
}

impl KotlinUnresolvedTypeRefVisitor {
    /// Each named type in this position, excluding positions visited on their own.
    fn check_type(
        &self,
        node: &SyntaxNode,
        cx: &SemanticContext<'_>,
        type_params: &FxHashSet<String>,
        out: &mut Vec<Diagnostic>,
    ) {
        for head in type_heads(node, TypePositions::Separate) {
            self.check_named_head(&head, cx, type_params, out);
        }
    }

    /// Report the named head of a `KT_USER_TYPE` that binds to nothing, unless
    /// it is a tested name that only the type of the tested value can resolve.
    fn check_named_head(
        &self,
        user_type: &SyntaxNode,
        cx: &SemanticContext<'_>,
        type_params: &FxHashSet<String>,
        out: &mut Vec<Diagnostic>,
    ) {
        if tested_bare_name(user_type).is_some() && context_sensitive_names_enabled(cx) {
            return;
        }
        out.extend(unresolved_head(cx, user_type, type_params));
    }
}

/// Whether a bare name may resolve to a classifier nested in the type its
/// position expects.
pub(crate) fn context_sensitive_names_enabled(cx: &SemanticContext<'_>) -> bool {
    vlie_salsa::resolve_target_versions(cx.db(), cx.file().file_id(cx.db()))
        .kotlin_feature_enabled("ContextSensitiveResolutionUsingExpectedType")
}

/// The `is` check or `is` condition that tests a value against `user_type`,
/// when that is a bare name with no type arguments. The HIR tier reports such a
/// name where context-sensitive resolution is enabled, since the type of the
/// tested value may resolve it.
pub(crate) fn tested_bare_name(user_type: &SyntaxNode) -> Option<SyntaxNode> {
    let test = user_type
        .ancestors()
        .skip(1)
        .find(|node| !is_type_node(node.kind()))?;
    if !matches!(
        test.kind(),
        SyntaxKind::KT_IS_EXPR | SyntaxKind::KT_WHEN_CONDITION
    ) {
        return None;
    }
    let type_ref = vlie_item_tree::kotlin_type_ref(user_type);
    let TypeRef::Named {
        qualifier,
        type_args,
        ..
    } = type_ref.unannotated()
    else {
        return None;
    };
    (qualifier.is_empty() && type_args.is_empty()).then_some(test)
}

/// The diagnostic for the named head of a `KT_USER_TYPE` that binds to
/// nothing.
pub(crate) fn unresolved_head(
    cx: &SemanticContext<'_>,
    user_type: &SyntaxNode,
    type_params: &FxHashSet<String>,
) -> Option<Diagnostic> {
    let type_ref = vlie_item_tree::kotlin_type_ref(user_type);
    let TypeRef::Named {
        qualifier, name, ..
    } = type_ref.unannotated()
    else {
        return None;
    };
    let name_str = name.as_str();
    if name_str.is_empty() {
        return None;
    }
    // A bare name may be an in-scope type parameter; a qualified name
    // (`a.b.C`) is not.
    if qualifier.is_empty()
        && (type_params.contains(name_str) || kotlin_type_parameter_at(user_type, &type_ref))
    {
        return None;
    }
    if qualifier.is_empty()
        && user_type
            .ancestors()
            .find(|ancestor| ancestor.kind() == SyntaxKind::KT_RECEIVER_TYPE)
            .is_some_and(|receiver| {
                super::generics::companion_receiver_type_parameter(&receiver, cx)
                    .is_some_and(|target| target.as_str() == name_str)
            })
    {
        return None;
    }
    if cx.resolve_type_ref_at(user_type, &type_ref).is_some() {
        return None;
    }
    let classifier = cx.classifier_at(user_type, &type_ref);
    if classifier == Some(ClassifierLookup::Ambiguous) {
        return None;
    }
    // The name binds to a declared alias. What keeps the alias from standing
    // for a class is reported where the alias is written, or is no error, as a
    // function type and an expansion past the limit.
    if let Some(ClassifierLookup::Alias(alias)) = classifier
        && !closes_alias_cycle(cx, user_type, alias)
    {
        return None;
    }
    let head = qualifier.first().unwrap_or(name);
    if let Some(scope) = declaring_scope(cx, user_type, head.as_str(), qualifier.is_empty()) {
        // A local declaration shadows the enclosing declaration model.
        if scope.kind() == SyntaxKind::KT_BLOCK
            || vlie_analysis_semantic_context::semantic::common::is_kotlin_local(&scope)
        {
            return None;
        }
        // The syntax fallback is needed for local and recovery
        // declarations. A modeled member alias already has a binding,
        // which here is on a cycle.
        if !matches!(
            classifier,
            Some(ClassifierLookup::Alias(TypeAliasLoc::Member { .. }))
        ) {
            return None;
        }
    }
    let range = user_type_name_token(user_type)
        .map(|t| t.text_range())
        .unwrap_or_else(|| user_type.text_range());
    // K06003 — a qualified head that binds to nothing may be an enum entry
    // used as a type (`Color.RED`): the prefix resolves to an enum whose
    // entries include the final segment. That is a wrong-kind reference, not
    // an unresolved one, so it owns the node.
    if !qualifier.is_empty()
        && let Some(enum_name) = enum_entry_as_type(cx, qualifier, name)
    {
        return Some(Diagnostic::with_args(
            DiagnosticKind::KEnumEntryAsType,
            range,
            [enum_name],
        ));
    }
    Some(Diagnostic::with_args(
        DiagnosticKind::KUnresolvedTypeRef,
        range,
        [SmolStr::new(name_str)],
    ))
}

/// K06008 for the type or annotation name `written` at `node`, when it denotes
/// several declarations. The report stands at the first segment, which is what
/// they share.
fn ambiguous_name(
    cx: &SemanticContext<'_>,
    node: &SyntaxNode,
    written: &TypeRef,
) -> Option<Diagnostic> {
    let TypeRef::Named {
        qualifier, name, ..
    } = written
    else {
        return None;
    };
    // Star imports alone put several declarations of a name in one scope with
    // no report of its own at the import.
    let imports = cx.import_map();
    if imports.first_implicit < 2 {
        return None;
    }
    let head = qualifier.first().unwrap_or(name);
    if cx.classifier_at(node, written) != Some(ClassifierLookup::Ambiguous)
        || declaring_scope(cx, node, head.as_str(), qualifier.is_empty()).is_some()
    {
        return None;
    }
    let token = node
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .find(|token| token.kind() == SyntaxKind::IDENT)?;
    imports.ambiguous_classifier(head.as_str(), token.text_range())
}

/// K06008 — the name of a type or an annotation denotes several declarations.
/// That holds for a tested name too, which the type of the tested value resolves
/// only where nothing else has the name. A name in value position is type
/// inference's.
pub struct KotlinAmbiguousClassifierCheck;

impl SemanticCheck for KotlinAmbiguousClassifierCheck {
    fn name(&self) -> &'static str {
        "KotlinAmbiguousClassifierCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KOverloadResolutionAmbiguity]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinAmbiguousClassifierVisitor)
    }
}

struct KotlinAmbiguousClassifierVisitor;

impl SemanticVisitor for KotlinAmbiguousClassifierVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_ANNOTATION_ENTRY, SyntaxKind::KT_USER_TYPE]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if node.kind() == SyntaxKind::KT_ANNOTATION_ENTRY {
            out.extend(
                annotation_name(node).and_then(|written| ambiguous_name(cx, node, &written)),
            );
            return;
        }
        // The prefix of a qualified type is a part of the name around it.
        let is_prefix = node
            .parent()
            .is_some_and(|parent| parent.kind() == SyntaxKind::KT_USER_TYPE);
        if !is_prefix {
            out.extend(ambiguous_name(cx, node, &vlie_item_tree::kotlin_type_ref(node)));
        }
    }
}

/// The name that the `KT_ANNOTATION_ENTRY` `entry` writes.
fn annotation_name(entry: &SyntaxNode) -> Option<TypeRef> {
    let mut segments: Vec<Name> = entry
        .children()
        .filter(|child| child.kind() == SyntaxKind::KT_NAME_REF)
        .filter_map(|child| {
            child
                .children_with_tokens()
                .filter_map(|element| element.into_token())
                .find(|token| token.kind() == SyntaxKind::IDENT)
        })
        .map(|token| Name::new(vlie_parse_queries::identifier_name(token.text())))
        .collect();
    let name = segments.pop()?;
    Some(TypeRef::named(segments, name))
}

/// Whether the name of `alias` at `node` is a part of the cycle `alias` is on:
/// it stands in the type of an alias on a cycle, or in the header of a class,
/// whose supertypes the cycle can pass through. Any other use names a declared
/// alias, and kotlinc reports the cycle at its declarations alone.
fn closes_alias_cycle<'db>(
    cx: &SemanticContext<'db>,
    node: &SyntaxNode,
    alias: TypeAliasLoc<'db>,
) -> bool {
    if !vlie_declarations_kotlin::alias_on_cycle(cx.db(), alias) {
        return false;
    }
    let Some(position) = node.ancestors().find(|ancestor| {
        matches!(
            ancestor.kind(),
            SyntaxKind::KT_TYPEALIAS_DECL
                | SyntaxKind::KT_DELEGATION_SPECIFIER
                | SyntaxKind::KT_CLASS_BODY
                | SyntaxKind::KT_BLOCK
        )
    }) else {
        return false;
    };
    match position.kind() {
        SyntaxKind::KT_DELEGATION_SPECIFIER => true,
        SyntaxKind::KT_TYPEALIAS_DECL
            if !vlie_analysis_semantic_context::semantic::common::is_kotlin_local(&position) =>
        {
            super::receivers::decl_name(&position)
                .and_then(|name| {
                    cx.type_alias_loc_at(&position, &TypeRef::named([], Name::new(name)))
                })
                .is_some_and(|written| vlie_declarations_kotlin::alias_on_cycle(cx.db(), written))
        }
        _ => false,
    }
}

/// When a qualified type head `A.…​.Enum.Entry` binds to no declaration, decide
/// whether it is an enum entry used as a type: the qualifier (all but the final
/// segment) resolves to an `enum` declaration whose entries include the final
/// segment. Returns the enum's simple name for the message, or `None`.
fn enum_entry_as_type(
    cx: &SemanticContext<'_>,
    qualifier: &[Name],
    entry: &Name,
) -> Option<SmolStr> {
    let (enum_seg, prefix) = qualifier.split_last()?;
    let enum_ref = TypeRef::Named {
        qualifier: prefix.to_vec().into_boxed_slice(),
        name: enum_seg.clone(),
        type_args: Box::new([]),
        qualifier_args: Box::default(),
        nullable: Nullability::NotNull,
    };
    let import_map = cx.import_map();
    let tid = vlie_name_resolution::resolve_type_ref_to_id(cx.db(), &import_map, &enum_ref)?;
    let decl = cx.type_decl(tid);
    if decl.kind(cx.db()) != DeclKind::Enum {
        return None;
    }
    let is_entry = decl
        .members_by_name(cx.db(), entry)
        .iter()
        .any(|m| matches!(m.kind, MemberDeclKind::EnumConstant));
    is_entry.then(|| SmolStr::new(enum_seg.as_str()))
}

/// The name identifier token of a `KT_USER_TYPE`'s own head: the last direct
/// `KT_NAME_REF` child's `IDENT`, or a direct `IDENT` token when the name has no
/// wrapper (`fun T.ext()` lowers the receiver name to a bare token).
pub(super) fn user_type_name_token(user_type: &SyntaxNode) -> Option<SyntaxToken> {
    if let Some(name_ref) = user_type
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_NAME_REF)
        .last()
    {
        return name_ref
            .children_with_tokens()
            .filter_map(|c| c.into_token())
            .find(|t| t.kind() == SyntaxKind::IDENT);
    }
    user_type
        .children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
}

/// Type-parameter names in scope at `node`: the union of every enclosing
/// `KT_TYPE_PARAM_LIST` (function, class, and outer classes for nested types, and
/// `typealias`). A bare named type equal to one of these is a type-variable use,
/// never an unresolved reference.
pub(crate) fn in_scope_type_param_names(node: &SyntaxNode) -> FxHashSet<String> {
    super::type_parameters::type_param_names_in_scope(node)
        .map(|name| name.to_string())
        .collect()
}

/// The first scope around `node` that puts a classifier named `name` in
/// scope that class resolution does not reach: a local class or typealias of
/// a block, or a classifier of a body around `node`, of its companion object
/// or of its supertypes. A `bare` name, one without a qualifier, can also be a
/// typealias, which gives no access to the classes nested in what it names,
/// or a top-level declaration of the file. A declaration's header is outside
/// its body, so its own classifiers are not in scope there.
fn declaring_scope(
    cx: &SemanticContext<'_>,
    node: &SyntaxNode,
    name: &str,
    bare: bool,
) -> Option<SyntaxNode> {
    let start = node.text_range().start();
    let declares = |scope: &SyntaxNode, block: bool| {
        scope.children().any(|c| {
            let in_order = match c.kind() {
                SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL => {
                    !block || c.text_range().start() <= start
                }
                // The type of a local alias can't name the alias.
                SyntaxKind::KT_TYPEALIAS_DECL => bare && (!block || c.text_range().end() <= start),
                _ => false,
            };
            in_order && super::receivers::decl_name(&c).as_deref() == Some(name)
        })
    };
    let inherits = |class: &SyntaxNode| {
        super::receivers::direct_supertype_nodes(class)
            .into_iter()
            .filter(|supertype| !supertype.text_range().contains_range(node.text_range()))
            .filter_map(|supertype| {
                cx.resolve_type_ref_at(&supertype, &vlie_item_tree::kotlin_type_ref(&supertype))
            })
            .any(|class| {
                vlie_name_resolution::resolve_nested_type_in(cx.db(), cx.view(), class, name)
                    .type_id()
                    .is_some()
            })
    };
    vlie_analysis_semantic_context::semantic::scope_ancestors(node).find(|scope| match scope.kind() {
        SyntaxKind::KT_BLOCK => declares(scope, true),
        SyntaxKind::KT_SOURCE_FILE => bare && declares(scope, false),
        kind if super::receivers::is_class_like(kind) => {
            let in_body = scope
                .children()
                .filter(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
                .any(|body| {
                    declares(&body, false)
                        || body
                            .children()
                            .filter(|c| {
                                c.kind() == SyntaxKind::KT_OBJECT_DECL
                                    && super::modifiers::has_modifier(c, "companion")
                            })
                            .flat_map(|companion| companion.children())
                            .any(|c| c.kind() == SyntaxKind::KT_CLASS_BODY && declares(&c, false))
                });
            in_body || inherits(scope)
        }
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use std::fmt::Write;

    use vlie_salsa::{Language, TestDb};

    /// Recovery contract: an oversized or 2^30-shared typealias expansion used
    /// across files produces no spurious inference or unresolved-type
    /// diagnostics and terminates within bounded resources.
    #[test]
    fn oversized_and_exponential_typealiases_emit_no_spurious_diagnostics() {
        let mut defs = String::from("package defs\nclass Pair<A, B>\n");
        defs.push_str("typealias A0 = Int\n");
        for i in 1..=30 {
            let _ = writeln!(defs, "typealias A{i} = Pair<A{}, A{}>", i - 1, i - 1);
        }
        defs.push_str("typealias C0 = Int\n");
        for i in 1..=70 {
            let _ = writeln!(defs, "typealias C{i} = C{}", i - 1);
        }
        defs.push_str("typealias B1<T, U> = Pair<T, U>\n");
        for i in 2..=16 {
            let _ = writeln!(
                defs,
                "typealias B{i}<T, U> = B{}<B{}<T, U>, B{}<U, T>>",
                i - 1,
                i - 1,
                i - 1
            );
        }
        defs.push_str("typealias Asym = B16<Int, String>\n");

        let use_src = r#"package usepkg
import defs.A30
import defs.C70
import defs.Asym

fun acceptOversized(a: A30, c: C70, b: Asym): C70 {
    val copyA = a
    val copyB = b
    val copyC = c
    return copyC
}
"#;

        let mut db = TestDb::new();
        db.add_file_at("defs/Defs.kt", &defs, Language::Kotlin);
        let (use_sf, _) = db.add_file_at("usepkg/Use.kt", use_src, Language::Kotlin);
        db.seal_workspace();

        let diags = crate::all_diagnostics(db.db(), use_sf);
        assert!(
            diags.is_empty(),
            "expected zero spurious diagnostics over bounded alias recovery, got: {diags:#?}"
        );
    }

    /// Deeply nested use-site applications of a generic duplicating alias
    /// (`Twice<Twice<...>>`) share a per-resolution expansion guard in
    /// `vlie-inference-bodies`, terminate in bounded time without panicking, and emit no
    /// spurious diagnostics.
    #[test]
    fn nested_use_site_typealias_application_is_bounded() {
        let mut ty = String::from("Int");
        for _ in 0..20 {
            ty = format!("Twice<{ty}>");
        }
        let src = format!(
            "package p\nclass Pair<A, B>\ntypealias Twice<T> = Pair<T, T>\n\
             fun accept(x: {ty}): Any? {{ return x }}\n"
        );
        let start = std::time::Instant::now();
        let mut db = TestDb::new();
        let (sf, _) = db.add_file_at("p/NestedUse.kt", &src, Language::Kotlin);
        db.seal_workspace();

        let diags = crate::all_diagnostics(db.db(), sf);
        assert!(
            diags.is_empty(),
            "expected zero spurious diagnostics on bounded use-site alias nesting, got: {diags:#?}"
        );
        assert!(
            start.elapsed().as_secs() < 10,
            "nested use-site alias application took too long: {:?}",
            start.elapsed()
        );
    }
}
