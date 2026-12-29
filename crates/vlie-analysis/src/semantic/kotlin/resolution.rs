// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin resolution semantic checks (theme `EK06`) — the structural subset.
//!
//! The full resolution theme is a by-product of the Kotlin `inference` walk,
//! which does not yet resolve references. But one card has a **sound structural
//! subset** detectable today without expression inference: a *type reference in a
//! type position* — a declaration (parameter, return/receiver, property type,
//! supertype, type-parameter bound) or the type operand of a cast / `is` /
//! `when`-`is` — that binds to no declaration. In every case the resolution of the
//! type needs only the import map plus the classpath, never the type of an
//! expression.
//!
//! Resolution of a declared type needs only the file's import map plus the
//! classpath (both already available here) — not the type of any expression. The
//! real `kotlin-stdlib.jar` on the gold classpath means built-in types such as
//! `Int`/`String`/`List` resolve, so a `None` from the resolver on a *named* type
//! is a genuine unresolved reference, not a missing-stdlib artifact.
//!
//! Soundness — the check fires only when every one of these holds, so it never
//! flags valid code:
//!
//! - the type node is a `KT_USER_TYPE` (a *named* reference); nullable/function/
//!   parenthesized wrappers are unwrapped and their inner named heads checked,
//!   never the wrapper itself;
//! - the simple name is non-empty (error nodes are skipped);
//! - a bare (unqualified) name is **not** an in-scope type parameter (`T`, `R`, …)
//!   gathered from every enclosing function/class/type-alias type-parameter list;
//! - a bare name is **not** a type declared anywhere in the same file (top-level
//!   or nested class, or `typealias`) — these can resolve by simple name even when
//!   the classpath-first resolver does not reach a nested declaration;
//! - `resolve_type_ref_to_id` returns `None` (source + classpath both miss).

use rustc_hash::FxHashSet;

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::{DeclKind, Item, MemberDeclKind, Name, TypeRef};
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_types::Nullability;

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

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

        // Reconstruct the dotted path segments in source order.
        let mut segments: Vec<SmolStr> = Vec::new();
        for nr in node
            .descendants()
            .filter(|d| d.kind() == SyntaxKind::KT_NAME_REF)
        {
            if let Some(id) = nr
                .children_with_tokens()
                .filter_map(|c| c.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
            {
                segments.push(SmolStr::new(vlie_parser::identifier_name(id.text())));
            }
        }
        if segments.len() < 2 {
            return;
        }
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
        let type_ref = TypeRef::Named {
            qualifier: segments[..segments.len() - 1]
                .iter()
                .map(|s| vlie_def::Name::new(s.as_str()))
                .collect(),
            name: vlie_def::Name::new(segments[segments.len() - 1].as_str()),
            type_args: Box::new([]),
            qualifier_args: Box::default(),
            nullable: vlie_types::Nullability::NotNull,
        };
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
        let type_params = in_scope_type_param_names(node);
        for child in node.children() {
            if is_type_node(child.kind()) {
                self.check_type(&child, cx, &type_params, out);
            }
        }
    }
}

impl KotlinUnresolvedTypeRefVisitor {
    /// Recursively check a type subtree. For a `KT_USER_TYPE`, resolve its named
    /// head and then descend into its type arguments only (never its qualifier
    /// prefix). For wrapper kinds, descend into their child type nodes.
    fn check_type(
        &self,
        node: &SyntaxNode,
        cx: &SemanticContext<'_>,
        type_params: &FxHashSet<String>,
        out: &mut Vec<Diagnostic>,
    ) {
        match node.kind() {
            SyntaxKind::KT_USER_TYPE => {
                self.check_named_head(node, cx, type_params, out);
                // Recurse into type arguments (`List<Foo>` → check `Foo`), but not
                // into the qualifier prefix (a nested `KT_USER_TYPE`), which the
                // head already accounts for.
                for arg_list in node
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::KT_TYPE_ARG_LIST)
                {
                    self.descend(&arg_list, cx, type_params, out);
                }
            }
            _ => self.descend(node, cx, type_params, out),
        }
    }

    /// Descend into every child of a wrapper/container node, checking each type
    /// node found. Used for nullable/function/paren/definitely-non-null wrappers
    /// and for type-argument lists (whose children are projections or types).
    fn descend(
        &self,
        node: &SyntaxNode,
        cx: &SemanticContext<'_>,
        type_params: &FxHashSet<String>,
        out: &mut Vec<Diagnostic>,
    ) {
        for child in node.children() {
            if is_type_node(child.kind()) {
                self.check_type(&child, cx, type_params, out);
            } else if !TYPE_POSITION_KINDS.contains(&child.kind()) {
                // Projections (`KT_TYPE_PROJECTION`), function-type parameter
                // lists, etc. wrap the type node one level deeper. A position
                // of its own, as a function type's parameter is, gets its own
                // visit.
                self.descend(&child, cx, type_params, out);
            }
        }
    }

    /// Resolve the named head of a `KT_USER_TYPE`; emit if it binds to nothing.
    fn check_named_head(
        &self,
        user_type: &SyntaxNode,
        cx: &SemanticContext<'_>,
        type_params: &FxHashSet<String>,
        out: &mut Vec<Diagnostic>,
    ) {
        let type_ref = vlie_def::kotlin_type_ref(user_type);
        let TypeRef::Named {
            qualifier, name, ..
        } = &type_ref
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
            if type_params.contains(name_str) {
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
        // Recovery contract for bounded typealias expansion: a declared alias
        // that resolved cleanly or hit the expansion limit (not unresolved and
        // not cyclic) must not trigger a spurious K06001 diagnostic when its
        // TypeRef projection recovers to Error.
        if let Some(alias_loc) = cx.type_alias_loc_at(user_type, &type_ref)
            && let Some(expanded) =
                vlie_def::expanded_alias_decl(cx.db(), cx.file().file_id(cx.db()), alias_loc)
            && !matches!(
                expanded.body.error_kind(),
                Some(vlie_def::AliasError::Unresolved | vlie_def::AliasError::Recursive)
            )
        {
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
fn user_type_name_token(user_type: &SyntaxNode) -> Option<SyntaxToken> {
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
pub(super) fn in_scope_type_param_names(node: &SyntaxNode) -> FxHashSet<String> {
    let mut names = FxHashSet::default();
    for (ancestor, _) in crate::semantic::type_param_owners(node) {
        for list in ancestor
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM_LIST)
        {
            for param in list
                .children()
                .filter(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM)
            {
                if let Some(name) = param
                    .children()
                    .find(|c| c.kind() == SyntaxKind::KT_NAME)
                    .and_then(|n| kt_name_ident(&n))
                {
                    names.insert(name);
                }
            }
        }
    }
    names
}

/// The `IDENT` text of a `KT_NAME` node.
fn kt_name_ident(name: &SyntaxNode) -> Option<String> {
    name.children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| t.text().to_string())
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

    fn add_class(cls: &vlie_def::ClassItem, out: &mut FxHashSet<String>) {
        if let Some(name) = &cls.name {
            out.insert(name.as_str().to_string());
        }
        for member in cls.members.iter() {
            if let vlie_def::MemberItem::Nested(nested) = member {
                add_class(nested, out);
            }
        }
    }

    let mut names = FxHashSet::default();
    let tree = item_tree(cx.db(), cx.file());
    for item in tree.items.iter() {
        match item {
            Item::Class(cls) => add_class(cls, &mut names),
            Item::TypeAlias(alias) => {
                names.insert(alias.name.as_str().to_string());
            }
            _ => {}
        }
    }
    names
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
    /// `vlie-infer`, terminate in bounded time without panicking, and emit no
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
