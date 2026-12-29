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
//!   according to the semantic type-parameter scope lookup;
//! - a bare name is **not** a type declared anywhere in the same file (top-level
//!   or nested class, or `typealias`) — these can resolve by simple name even when
//!   the classpath-first resolver does not reach a nested declaration;
//! - the semantic resolver cannot resolve the name in its scope.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::{DeclKind, Item, MemberDeclKind, Name, TypeRef};
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_types::Nullability;

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor, kotlin_type_parameter_at};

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
    // `<T : Bound>` — type-parameter bound.
    SyntaxKind::KT_TYPE_PARAM,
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
fn is_type_node(kind: SyntaxKind) -> bool {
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
        if !vlie_def::package_exists(cx.db(), &joined) {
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
        if node.kind() != SyntaxKind::KT_NAME_REF {
            return None;
        }
        node.children_with_tokens()
            .filter_map(|child| child.into_token())
            .find(|token| token.kind() == SyntaxKind::IDENT)
            .map(|token| SmolStr::new(vlie_parser::identifier_name(token.text())))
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
        Box::new(KotlinUnresolvedTypeRefVisitor::default())
    }
}

#[derive(Default)]
struct KotlinUnresolvedTypeRefVisitor {
    /// Simple names of every type declared in this file (classes incl. nested,
    /// and type aliases). Computed lazily on first `visit`.
    file_types: Option<FxHashSet<String>>,
}

impl SemanticVisitor for KotlinUnresolvedTypeRefVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        TYPE_POSITION_KINDS
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if self.file_types.is_none() {
            self.file_types = Some(collect_file_type_names(cx));
        }
        for child in node.children() {
            if is_type_node(child.kind()) {
                self.check_type(&child, cx, out);
            }
        }
    }
}

impl KotlinUnresolvedTypeRefVisitor {
    /// Each named type in this position, excluding positions visited on their own.
    fn check_type(&self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        for head in type_heads(node, TypePositions::Separate) {
            self.check_named_head(&head, cx, out);
        }
    }

    /// Resolve the named head of a `KT_USER_TYPE`; emit if it binds to nothing.
    fn check_named_head(
        &self,
        user_type: &SyntaxNode,
        cx: &SemanticContext<'_>,
        out: &mut Vec<Diagnostic>,
    ) {
        let type_ref = vlie_def::kotlin_type_ref(user_type);
        let TypeRef::Named {
            qualifier, name, ..
        } = type_ref.unannotated()
        else {
            return;
        };
        let name_str = name.as_str();
        if name_str.is_empty() {
            return;
        }
        // A bare name may be an in-scope type parameter or a same-file type; a
        // qualified name (`a.b.C`) is neither.
        if qualifier.is_empty() {
            if kotlin_type_parameter_at(user_type, &type_ref) {
                return;
            }
            if self
                .file_types
                .as_ref()
                .is_some_and(|t| t.contains(name_str))
            {
                return;
            }
        }
        if cx.resolve_type_ref_at(user_type, &type_ref).is_some() {
            return;
        }
        let head = qualifier.first().unwrap_or(name);
        // A typealias gives no access to the classes nested in what it names,
        // so a local one is known only by its bare name.
        if class_in_enclosing_body(cx, user_type, head.as_str())
            || (qualifier.is_empty() && alias_in_enclosing_block(user_type, name_str))
        {
            return;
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
            out.push(Diagnostic::with_args(
                DiagnosticKind::KEnumEntryAsType,
                range,
                [enum_name],
            ));
            return;
        }
        out.push(Diagnostic::with_args(
            DiagnosticKind::KUnresolvedTypeRef,
            range,
            [SmolStr::new(name_str)],
        ));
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
    let tid = vlie_resolve::resolve_type_ref_to_id(cx.db(), &import_map, &enum_ref)?;
    let decl = cx.type_decl(tid);
    if decl.kind(cx.db()) != DeclKind::Enum {
        return None;
    }
    let is_entry = decl
        .members_by_name(cx.db(), entry)
        .iter()
        .any(|m| matches!(m.kind, MemberDeclKind::EnumConstant { .. }));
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

/// Whether a block around `node` declares a typealias named `name` before it.
/// The type of an alias can't name the alias.
fn alias_in_enclosing_block(node: &SyntaxNode, name: &str) -> bool {
    node.ancestors()
        .filter(|scope| scope.kind() == SyntaxKind::KT_BLOCK)
        .flat_map(|block| block.children())
        .any(|c| {
            c.kind() == SyntaxKind::KT_TYPEALIAS_DECL
                && c.text_range().end() <= node.text_range().start()
                && super::receivers::decl_name(&c).as_deref() == Some(name)
        })
}

/// Whether a class named `name` is in scope at `node` that no item tree has:
/// one a block around it declares before it, or one a class around it
/// declares or inherits when that class is itself declared in a body.
fn class_in_enclosing_body(cx: &SemanticContext<'_>, node: &SyntaxNode, name: &str) -> bool {
    let declares = |scope: &SyntaxNode, before: Option<rowan::TextSize>| {
        scope.children().any(|c| {
            matches!(
                c.kind(),
                SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL
            ) && before.is_none_or(|before| c.text_range().start() <= before)
                && super::receivers::decl_name(&c).as_deref() == Some(name)
        })
    };
    node.ancestors().any(|scope| match scope.kind() {
        SyntaxKind::KT_BLOCK => declares(&scope, Some(node.text_range().start())),
        SyntaxKind::KT_CLASS_BODY => {
            declares(&scope, None)
                || scope.parent().is_some_and(|class| {
                    super::receivers::direct_supertype_nodes(&class)
                        .into_iter()
                        .filter(|supertype| {
                            !supertype.text_range().contains_range(node.text_range())
                        })
                        .filter_map(|supertype| {
                            cx.resolve_type_ref_at(&class, &vlie_def::kotlin_type_ref(&supertype))
                        })
                        .any(|class| {
                            vlie_resolve::resolve_nested_type_in(cx.db(), cx.view(), class, name)
                                .type_id()
                                .is_some()
                        })
                })
        }
        _ => false,
    })
}

/// Simple names of every type declared in the file: classes (recursively, to
/// include nested types) and top-level type aliases.
fn collect_file_type_names(cx: &SemanticContext<'_>) -> FxHashSet<String> {
    use vlie_def::queries::item_tree;

    let mut names = FxHashSet::default();
    let tree = item_tree(cx.db(), cx.file());
    let mut classes = Vec::new();
    for item in tree.items.iter() {
        match item {
            Item::Class(cls) => classes.push(cls.as_ref()),
            Item::TypeAlias(alias) => {
                names.insert(alias.name.as_str().to_string());
            }
            _ => {}
        }
    }
    while let Some(cls) = classes.pop() {
        if let Some(name) = &cls.name {
            names.insert(name.as_str().to_string());
        }
        for member in cls.members.iter() {
            if let vlie_def::MemberItem::Nested(nested) = member {
                classes.push(nested.as_ref());
            }
        }
    }
    names
}
