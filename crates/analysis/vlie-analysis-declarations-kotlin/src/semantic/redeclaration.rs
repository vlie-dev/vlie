// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin redeclaration and conflict semantic checks (theme `K05`): two
//! declarations that share a scope and a name or a JVM signature collide.

/// Package-scoped declarations and redeclaration queries.
pub mod package;

use std::collections::hash_map::Entry;

use rowan::TextRange;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_item_tree::{DeclarationNodeTable, TypeRef};
use vlie_parse_queries::{SyntaxNode, identifier_name};
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::common::ident_text;
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

use self::package::{TopLevelCollision, package_scope_of, package_top_level_redeclarations};

/// The `KT_NAME` child of a Kotlin declaration, if it has a simple name.
fn kotlin_name_node(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.children().find(|c| c.kind() == SyntaxKind::KT_NAME)
}

/// The simple name `name_node` declares, without the backticks that may
/// quote it.
fn simple_name(name_node: &SyntaxNode) -> Option<String> {
    ident_text(name_node).map(|text| identifier_name(&text).to_owned())
}

/// Whether the property `node` declares no name: a local or script
/// property spelled `_`, as `val _ = next()`. A class member of that
/// spelling keeps it as its name, and so does a backticked `_`. This is
/// the rule of kotlinc's raw FIR builder (`toFirProperty`), which gives only
/// a local or script property `UNDERSCORE_FOR_UNUSED_VAR`; the
/// `UnnamedLocalsAreNotRedeclarations` and `UnderscoreMemberRedeclaration`
/// fixtures record its verdicts.
pub(super) fn is_unnamed_property(node: &SyntaxNode) -> bool {
    node.parent()
        .is_some_and(|p| p.kind() != SyntaxKind::KT_CLASS_BODY)
        && kotlin_name_node(node)
            .and_then(|name| ident_text(&name))
            .is_some_and(|text| text == "_")
}

/// Whether `node` is a top-level declaration of a Kotlin file.
fn is_top_level(node: &SyntaxNode) -> bool {
    node.parent()
        .is_some_and(|p| p.kind() == SyntaxKind::KT_SOURCE_FILE)
}

/// The Kotlin classifier syntax kinds that introduce a named classifier into
/// their enclosing scope (`class`, `interface`, `object`, `typealias`).
const KOTLIN_CLASSIFIER_KINDS: &[SyntaxKind] = &[
    SyntaxKind::KT_CLASS_DECL,
    SyntaxKind::KT_OBJECT_DECL,
    SyntaxKind::KT_TYPEALIAS_DECL,
];

/// Emit `kind` at each colliding top-level declaration recorded for `cx.file()`.
fn emit_top_level_collisions(
    collisions: &[TopLevelCollision],
    kind: DiagnosticKind,
    cx: &SemanticContext<'_>,
    out: &mut Vec<Diagnostic>,
) {
    if collisions.is_empty() {
        return;
    }
    let table = DeclarationNodeTable::new(&cx.cst_root(), cx.language());
    for collision in collisions {
        let Some(node) = table.get(collision.ast_id) else {
            continue;
        };
        let Some(name_node) = kotlin_name_node(node) else {
            continue;
        };
        out.push(Diagnostic::with_args(
            kind,
            name_node.text_range(),
            [collision.name.clone()],
        ));
    }
}

/// Buckets the declarations of one file by enclosing scope, simple name and
/// what else tells them apart, and reports every declaration of a bucket
/// that holds more than one, as kotlinc does. Used for member and local
/// scopes, Kotlin scripts and overloads; top-level `.kt` properties and
/// classifiers are checked by [`package_top_level_redeclarations`].
#[derive(Default)]
struct ScopeBuckets {
    /// `(enclosing scope offset, name, distinction)` to the name range of
    /// the bucket's first declaration, until a second one reports it.
    first: FxHashMap<(u32, String, String), Option<TextRange>>,
}

impl ScopeBuckets {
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
        let Some(name) = simple_name(&name_node) else {
            return;
        };
        let scope = node
            .parent()
            .map(|p| u32::from(p.text_range().start()))
            .unwrap_or(0);
        let range = name_node.text_range();
        match self.first.entry((scope, name.clone(), distinction)) {
            Entry::Vacant(slot) => {
                slot.insert(Some(range));
            }
            Entry::Occupied(mut slot) => {
                for site in slot.get_mut().take().into_iter().chain([range]) {
                    out.push(Diagnostic::with_args(kind, site, [SmolStr::new(&name)]));
                }
            }
        }
    }
}

/// K05001 — two property declarations in one scope share a simple name
/// (`val item = 1; val item = 2`), an extension receiver and context
/// parameters. Top-level `.kt` properties are checked across all files of the
/// package via `package_top_level_redeclarations`; member, local, and script
/// properties stay per file. Functions are excluded: same-named functions are
/// governed by overload resolution, not redeclaration.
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
struct KotlinRedeclarationVisitor(ScopeBuckets);

impl SemanticVisitor for KotlinRedeclarationVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_PROPERTY_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if cx.language() == Language::Kotlin && is_top_level(node) {
            return;
        }
        if is_unnamed_property(node) || is_hidden_by_deprecation(node) {
            return;
        }
        // A receiver that doesn't resolve is never taken for another's.
        if let Some(inputs) = receiver_and_context_key(node, cx) {
            self.0
                .record(node, inputs, DiagnosticKind::KRedeclaration, out);
        }
    }

    fn finish(&mut self, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(pkg) = package_scope_of(cx.db(), cx.file()) else {
            return;
        };
        let redeclarations = package_top_level_redeclarations(cx.db(), pkg);
        if let Some(collisions) = redeclarations.properties.get(&cx.file().file_id(cx.db())) {
            emit_top_level_collisions(collisions, DiagnosticKind::KRedeclaration, cx, out);
        }
    }
}

/// K05002 — two classifiers (`class`, `object`, `typealias`) in one scope share a
/// simple name (`class Box; typealias Box = List<Int>`). Top-level `.kt`
/// classifiers are checked across all files of the package via
/// `package_top_level_redeclarations`; nested, local, and script classifiers
/// stay per file.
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
struct KotlinClassifierRedeclarationVisitor(ScopeBuckets);

impl SemanticVisitor for KotlinClassifierRedeclarationVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        KOTLIN_CLASSIFIER_KINDS
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if cx.language() == Language::Kotlin && is_top_level(node) {
            return;
        }
        self.0.record(
            node,
            String::new(),
            DiagnosticKind::KClassifierRedeclaration,
            out,
        );
    }

    fn finish(&mut self, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(pkg) = package_scope_of(cx.db(), cx.file()) else {
            return;
        };
        let redeclarations = package_top_level_redeclarations(cx.db(), pkg);
        if let Some(collisions) = redeclarations.classifiers.get(&cx.file().file_id(cx.db())) {
            emit_top_level_collisions(
                collisions,
                DiagnosticKind::KClassifierRedeclaration,
                cx,
                out,
            );
        }
    }
}

// ── K05003 KConflictingOverloads ──────────────────────────────────────────────

/// K05003 — two function declarations in one scope share a name and an identical
/// parameter-type signature, extension receiver and context parameters
/// included.
///
/// Sound subset: the signature key is built only from *resolved* declared types —
/// each parameter (and extension receiver) type is expanded through aliases
/// and named heads resolve to their canonical `TypeId`, preserving nullability, arrays,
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
struct KotlinConflictingOverloadsVisitor(ScopeBuckets);

impl SemanticVisitor for KotlinConflictingOverloadsVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_FUN_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if is_hidden_by_deprecation(node) {
            return;
        }
        // An unresolved or type-parameter signature is never compared.
        if let Some(signature) = overload_signature_key(node, cx) {
            self.0
                .record(node, signature, DiagnosticKind::KConflictingOverloads, out);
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
    let scope = SignatureScope::Lexical { cx, at: ty };
    canon_type_ref(&vlie_item_tree::kotlin_type_ref(ty), &scope, None, 0)
}

/// The scope of a signature as written, either in the CST or an item tree.
enum SignatureScope<'a, 'db> {
    Lexical {
        cx: &'a SemanticContext<'db>,
        at: &'a SyntaxNode,
    },
    File {
        db: &'db dyn vlie_salsa::Db,
        imports: &'a vlie_name_resolution::FileImportMap<'db>,
        type_params: &'a [vlie_item_tree::TypeParam],
    },
}

impl<'db> SignatureScope<'_, 'db> {
    fn db(&self) -> &'db dyn vlie_salsa::Db {
        match self {
            Self::Lexical { cx, .. } => cx.db(),
            Self::File { db, .. } => *db,
        }
    }

    fn file(&self) -> vlie_core::FileId {
        match self {
            Self::Lexical { cx, .. } => cx.file().file_id(cx.db()),
            Self::File { imports, .. } => imports.file,
        }
    }

    fn file_parameter(&self, tr: &TypeRef) -> bool {
        matches!((self, tr), (Self::File { type_params, .. }, TypeRef::Named { qualifier, name, .. })
            if qualifier.is_empty() && type_params.iter().any(|tp| tp.name == *name))
    }

    fn alias(&self, tr: &TypeRef) -> Option<vlie_declaration_index::TypeAliasLoc<'db>> {
        if self.file_parameter(tr) {
            return None;
        }
        match self {
            Self::Lexical { cx, at } => cx.type_alias_loc_at(at, tr),
            Self::File { db, imports, .. } => {
                vlie_declarations_kotlin::type_alias_named(*db, imports.file, tr)
            }
        }
    }

    fn resolve(&self, tr: &TypeRef) -> Option<vlie_salsa::TypeId<'db>> {
        if self.file_parameter(tr) {
            return None;
        }
        match self {
            Self::Lexical { cx, at } => cx.resolve_type_ref_at(at, tr),
            Self::File { db, imports, .. } => {
                vlie_name_resolution::resolve_type_ref_to_id(*db, imports, tr)
            }
        }
    }
}

/// Alias bodies contain fully qualified class names, while substituted
/// arguments still belong to the original signature's lexical scope.
#[derive(Clone, Copy)]
struct AliasArguments<'a> {
    params: &'a [vlie_item_tree::Name],
    args: &'a [TypeRef],
}

/// Canonicalize a source type or an expanded alias body to a comparable key.
/// Unresolved or unsupported types cannot establish a conflict.
fn canon_type_ref(
    tr: &TypeRef,
    scope: &SignatureScope<'_, '_>,
    expanded: Option<AliasArguments<'_>>,
    alias_depth: u8,
) -> Option<String> {
    use vlie_type_model::Nullability;
    match tr {
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            nullable,
            ..
        } => {
            if alias_depth > 8 {
                return None;
            }
            let db = scope.db();
            let file = scope.file();
            let tid = if let Some(arguments) = expanded {
                if qualifier.is_empty()
                    && let Some(index) = arguments.params.iter().position(|param| param == name)
                {
                    let arg = arguments.args.get(index)?.clone().or_nullable(*nullable);
                    return canon_type_ref(&arg, scope, None, alias_depth);
                }
                vlie_name_resolution::aliased_class(db, file, tr)?
            } else {
                if let Some(loc) = scope.alias(tr) {
                    let (params, rhs) =
                        vlie_declarations_kotlin::aliased_with_params(db, file, loc)?;
                    let arguments = AliasArguments {
                        params: &params,
                        args: type_args,
                    };
                    return canon_type_ref(
                        &rhs.or_nullable(*nullable),
                        scope,
                        Some(arguments),
                        alias_depth + 1,
                    );
                }
                scope.resolve(tr)?
            };
            let base = format!("{:?}", tid.fqn(db));
            let mut args = Vec::with_capacity(type_args.len());
            for a in type_args.iter() {
                args.push(canon_type_ref(a, scope, expanded, alias_depth)?);
            }
            let nul = if *nullable == Nullability::Nullable {
                "?"
            } else {
                ""
            };
            Some(format!("{base}<{}>{nul}", args.join(",")))
        }
        TypeRef::Array { element, .. } => Some(format!(
            "[{}]",
            canon_type_ref(element, scope, expanded, alias_depth)?
        )),
        TypeRef::Primitive(p) => Some(format!("p:{p:?}")),
        TypeRef::Annotated { inner, .. } => canon_type_ref(inner, scope, expanded, alias_depth),
        TypeRef::DefinitelyNonNull(inner) => Some(format!(
            "{} & Any",
            canon_type_ref(inner, scope, expanded, alias_depth)?
        )),
        TypeRef::Function {
            context,
            receiver,
            params,
            ret,
            suspend,
            nullable,
        } => {
            let recv = match receiver {
                Some(r) => format!("{}.", canon_type_ref(r, scope, expanded, alias_depth)?),
                None => String::new(),
            };
            let mut ps = Vec::with_capacity(params.len());
            for p in context.iter().chain(params.iter()) {
                ps.push(canon_type_ref(p, scope, expanded, alias_depth)?);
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
                canon_type_ref(ret, scope, expanded, alias_depth)?
            ))
        }
        // Wildcards, intersections, and error types are not comparable soundly.
        _ => None,
    }
}
