// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin redeclaration and conflict semantic checks (theme `K05`): two
//! declarations that share a scope and a name or a JVM signature collide.

/// Package-scoped declarations and redeclaration queries.
pub mod package;

use rowan::TextRange;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_item_tree::{DeclarationNodeTable, TypeRef};
use vlie_parse_queries::{SyntaxNode, identifier_name};
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::common::ident_text;
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

use super::modifiers::has_modifier;
use super::resolution::is_type_node;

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
    let table = DeclarationNodeTable::new(&cx.cst_root(), cx.language());
    out.extend(collisions.iter().filter_map(|collision| {
        let name_node = table.get(collision.ast_id).and_then(kotlin_name_node)?;
        let name = collision.name.clone();
        Some(Diagnostic::with_args(kind, name_node.text_range(), [name]))
    }));
}

/// How a declaration shares its name with another one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Standing {
    /// Final, or local to a body.
    Final,
    /// Final and deprecated at the hidden level: it gives its name up to
    /// another final declaration.
    Hidden,
    /// A declaration an override can replace, which its deprecation leaves in
    /// place, or a classifier, which has none to read.
    Kept,
}

/// How many declarations of each [`Standing`] a bucket holds.
#[derive(Default)]
struct Tally {
    visible: usize,
    hidden: usize,
    kept: usize,
}

impl Tally {
    fn add(&mut self, standing: Standing) {
        match standing {
            Standing::Final => self.visible += 1,
            Standing::Hidden => self.hidden += 1,
            Standing::Kept => self.kept += 1,
        }
    }

    /// Whether another declaration collides with one of `standing` here.
    fn collides(&self, standing: Standing) -> bool {
        match standing {
            Standing::Final => self.visible > 1 || self.kept > 0,
            Standing::Hidden => self.kept > 0,
            Standing::Kept => self.visible + self.hidden + self.kept > 1,
        }
    }
}

/// The range of the scope a declaration is in, and its simple name. Scopes can
/// start at one offset, as a script and a lambda at its beginning do.
type ScopedName = (TextRange, String);

/// A named declaration of a file.
struct Declared {
    name: ScopedName,
    /// Where its name is written.
    range: TextRange,
    standing: Standing,
    /// The index of its bucket.
    bucket: usize,
}

impl Declared {
    fn report(&self, kind: DiagnosticKind) -> Diagnostic {
        Diagnostic::with_args(kind, self.range, [SmolStr::new(&self.name.1)])
    }
}

/// Buckets the declarations of one file by enclosing scope, simple name and
/// what else tells them apart. Used for member and local scopes, Kotlin
/// scripts and overloads; top-level `.kt` properties and classifiers are
/// checked by [`package_top_level_redeclarations`].
#[derive(Default)]
struct ScopeBuckets {
    /// The bucket of each `(scope and name, distinction)`.
    buckets: FxHashMap<(ScopedName, String), usize>,
    tallies: Vec<Tally>,
    declared: Vec<Declared>,
}

impl ScopeBuckets {
    /// Add `node`, and give back its scope and name if it has one.
    fn record(
        &mut self,
        node: &SyntaxNode,
        distinction: String,
        standing: Standing,
    ) -> Option<&ScopedName> {
        let name_node = kotlin_name_node(node)?;
        let name = (scope_range(node), simple_name(&name_node)?);
        let bucket = *self
            .buckets
            .entry((name.clone(), distinction))
            .or_insert_with(|| {
                self.tallies.push(Tally::default());
                self.tallies.len() - 1
            });
        self.tallies[bucket].add(standing);
        self.declared.push(Declared {
            name,
            range: name_node.text_range(),
            standing,
            bucket,
        });
        self.declared.last().map(|declared| &declared.name)
    }

    /// Each declaration, and whether it collides with one of its bucket. A
    /// bucket reports every declaration that does, as kotlinc does.
    fn judged(&self) -> impl Iterator<Item = (&Declared, bool)> {
        self.declared
            .iter()
            .map(|one| (one, self.tallies[one.bucket].collides(one.standing)))
    }

    fn report(&self, kind: DiagnosticKind, out: &mut Vec<Diagnostic>) {
        out.extend(
            self.judged()
                .filter(|(_, collides)| *collides)
                .map(|(declared, _)| declared.report(kind)),
        );
    }
}

/// The scope that holds the name of `node`. A property a primary constructor
/// declares is a member of its class.
fn scope_range(node: &SyntaxNode) -> TextRange {
    let scope = if node.kind() == SyntaxKind::KT_CLASS_PARAM {
        node.ancestors()
            .find(|around| around.kind() == SyntaxKind::KT_CLASS_DECL)
            .map(|class| {
                let body = class
                    .children()
                    .find(|c| c.kind() == SyntaxKind::KT_CLASS_BODY);
                body.unwrap_or(class)
            })
    } else {
        node.parent()
    };
    scope.map_or_else(|| node.text_range(), |scope| scope.text_range())
}

/// How the property or function `node` shares its name.
fn standing(node: &SyntaxNode, cx: &SemanticContext<'_>) -> Standing {
    let class = match node.parent() {
        Some(list) if node.kind() == SyntaxKind::KT_CLASS_PARAM => list
            .ancestors()
            .find(|n| n.kind() == SyntaxKind::KT_CLASS_DECL),
        Some(body) if body.kind() == SyntaxKind::KT_CLASS_BODY => body.parent(),
        Some(file) if file.kind() == SyntaxKind::KT_SOURCE_FILE => None,
        // kotlinc reads no deprecation of a local declaration.
        _ => return Standing::Final,
    };
    if class.is_some_and(|class| !is_final_member(node, &class)) {
        Standing::Kept
    } else if is_hidden_by_deprecation(node, cx) {
        Standing::Hidden
    } else {
        Standing::Final
    }
}

/// Whether no class can override the member `node` of `class`.
fn is_final_member(node: &SyntaxNode, class: &SyntaxNode) -> bool {
    let has_any = |of: &SyntaxNode, names: &[&str]| names.iter().any(|name| has_modifier(of, name));
    let is_interface = class
        .children_with_tokens()
        .any(|c| c.kind() == SyntaxKind::KT_INTERFACE_KW);
    let is_final = has_any(node, &["final", "private"])
        || !(is_interface || has_any(node, &["open", "abstract", "override"]));
    // The entries of an enum class are classes beneath it.
    let final_class = class.kind() != SyntaxKind::KT_CLASS_DECL
        || !(is_interface || has_any(class, &["open", "abstract", "sealed", "enum"]));
    is_final || final_class
}

/// K05001 — two property declarations in one scope share a simple name
/// (`val item = 1; val item = 2`), an extension receiver and context
/// parameters, or a property that extends nothing shares its name with a
/// classifier (`val Item = 1; class Item`). Top-level `.kt` declarations are
/// checked across all files of the package via
/// `package_top_level_redeclarations`; member, local, and script ones stay per
/// file. Functions are excluded: same-named functions are governed by overload
/// resolution, not redeclaration.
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

/// What a scope gives one name besides extension properties. A script's own
/// scope gives none: its properties and its classes don't collide.
#[derive(Default)]
struct Namesakes {
    property: bool,
    classifier: bool,
}

#[derive(Default)]
struct KotlinRedeclarationVisitor {
    properties: ScopeBuckets,
    classifiers: ScopeBuckets,
    namesakes: FxHashMap<ScopedName, Namesakes>,
    /// The places in `properties` of those that extend a type.
    extensions: FxHashSet<usize>,
}

impl SemanticVisitor for KotlinRedeclarationVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::KT_PROPERTY_DECL,
            SyntaxKind::KT_CLASS_PARAM,
            SyntaxKind::KT_ENUM_ENTRY,
            SyntaxKind::KT_CLASS_DECL,
            SyntaxKind::KT_OBJECT_DECL,
            SyntaxKind::KT_TYPEALIAS_DECL,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, _: &mut Vec<Diagnostic>) {
        if cx.language() == Language::Kotlin && is_top_level(node) {
            return;
        }
        if KOTLIN_CLASSIFIER_KINDS.contains(&node.kind()) {
            let named = self
                .classifiers
                .record(node, String::new(), Standing::Kept)
                .cloned();
            if let Some(name) = named
                && !is_top_level(node)
            {
                self.namesakes.entry(name).or_default().classifier = true;
            }
            return;
        }
        if is_unnamed_property(node)
            || (node.kind() == SyntaxKind::KT_CLASS_PARAM && !declares_property(node))
        {
            return;
        }
        // A receiver that doesn't resolve is never taken for another's.
        let Some(inputs) = receiver_and_context_key(node, cx) else {
            return;
        };
        let is_extension = node
            .children()
            .any(|c| c.kind() == SyntaxKind::KT_RECEIVER_TYPE);
        let place = self.properties.declared.len();
        let named = self
            .properties
            .record(node, inputs, standing(node, cx))
            .cloned();
        match named {
            Some(_) if is_extension => {
                self.extensions.insert(place);
            }
            Some(name) if !is_top_level(node) => {
                self.namesakes.entry(name).or_default().property = true;
            }
            _ => {}
        }
    }

    fn finish(&mut self, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let kind = DiagnosticKind::KRedeclaration;
        let has = |name: &ScopedName, namesake: fn(&Namesakes) -> bool| {
            self.namesakes.get(name).is_some_and(namesake)
        };
        for (place, (declared, collides)) in self.properties.judged().enumerate() {
            if collides
                || (!self.extensions.contains(&place)
                    && has(&declared.name, |others| others.classifier))
            {
                out.push(declared.report(kind));
            }
        }
        // A classifier that collides with another one is K05002's.
        for (declared, collides) in self.classifiers.judged() {
            if !collides && has(&declared.name, |others| others.property) {
                out.push(declared.report(kind));
            }
        }

        let Some(pkg) = package_scope_of(cx.db(), cx.file()) else {
            return;
        };
        let redeclarations = package_top_level_redeclarations(cx.db(), pkg);
        if let Some(collisions) = redeclarations.properties.get(&cx.file().file_id(cx.db())) {
            emit_top_level_collisions(collisions, kind, cx, out);
        }
    }
}

/// Whether the parameter `param` declares a property of its class.
fn declares_property(param: &SyntaxNode) -> bool {
    param
        .children_with_tokens()
        .any(|c| matches!(c.kind(), SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW))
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

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, _: &mut Vec<Diagnostic>) {
        if cx.language() == Language::Kotlin && is_top_level(node) {
            return;
        }
        self.0.record(node, String::new(), Standing::Kept);
    }

    fn finish(&mut self, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        self.0.report(DiagnosticKind::KClassifierRedeclaration, out);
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

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, _: &mut Vec<Diagnostic>) {
        // An unresolved or type-parameter signature is never compared.
        if let Some(signature) = overload_signature_key(node, cx) {
            self.0.record(node, signature, standing(node, cx));
        }
    }

    fn finish(&mut self, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        self.0.report(DiagnosticKind::KConflictingOverloads, out);
    }
}

/// Whether the annotations of `node` hide it from the code that names it.
fn is_hidden_by_deprecation(node: &SyntaxNode, cx: &SemanticContext<'_>) -> bool {
    let annotations = vlie_item_tree::decl_syntax::kotlin_node_annotations(node);
    package::are_hiding(cx.db(), cx.file().file_id(cx.db()), &annotations)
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
            let ty = param.children().find(|c| is_type_node(c.kind()))?;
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
        let ty = param.children().find(|c| is_type_node(c.kind()))?;
        key.push_str("context:");
        key.push_str(&type_node_key(&ty, cx)?);
        key.push('|');
    }
    if let Some(recv) = node
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_RECEIVER_TYPE)
    {
        let ty = recv.children().find(|c| is_type_node(c.kind()))?;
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
        let Self::File { type_params, .. } = self else {
            return false;
        };
        matches!(tr, TypeRef::Named { qualifier, name, .. }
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

/// How many aliases an argument can stand in, each in the arguments of the one
/// around it. An alias that names its parameter twice doubles the key each
/// time. A chain of aliases is one, since its body comes expanded.
const MAX_ALIAS_DEPTH: u8 = 8;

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
            qualifier_args,
            nullable,
        } => {
            if alias_depth > MAX_ALIAS_DEPTH {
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
            // `Outer<Int>.Inner` and `Outer<String>.Inner` are two types.
            let mut args = Vec::with_capacity(type_args.len());
            for a in qualifier_args.iter().flatten().chain(type_args.iter()) {
                args.push(canon_type_ref(a, scope, expanded, alias_depth)?);
            }
            let nul = if *nullable == Nullability::Nullable {
                "?"
            } else {
                ""
            };
            Some(format!("{base}<{}>{nul}", args.join(",")))
        }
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
            // A context parameter and a receiver are parameters of the type,
            // so `A.(B) -> C` and `(A, B) -> C` are one.
            let mut ps = Vec::with_capacity(params.len() + 1);
            for p in context
                .iter()
                .chain(receiver.as_deref())
                .chain(params.iter())
            {
                ps.push(canon_type_ref(p, scope, expanded, alias_depth)?);
            }
            let nul = if *nullable == Nullability::Nullable {
                "?"
            } else {
                ""
            };
            let s = if *suspend { "suspend " } else { "" };
            // The parentheses tell `(() -> A)?` from `() -> A?`.
            Some(format!(
                "({s}fn ({})->{}){nul}",
                ps.join(","),
                canon_type_ref(ret, scope, expanded, alias_depth)?
            ))
        }
        // Wildcards, intersections, error types and the arrays and primitives
        // of a Java class are not comparable soundly.
        _ => None,
    }
}
