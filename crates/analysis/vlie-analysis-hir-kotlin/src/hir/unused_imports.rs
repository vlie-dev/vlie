// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K50001 `KUnusedImport` (SPC-1950, REQ-9966): a named import that nothing
//! in the file resolves to.
//!
//! Each place that writes the imported name is judged by what it denotes: a
//! declaration of its own, a local, a type parameter, a nested classifier or
//! another function or property is no use of the import. Kotlin also calls an
//! imported `plus`, `getValue` or `componentN` without writing its name, so
//! for such a name the check reads what each construct resolved to. It is a
//! zero false positive rule, so anything it can't decide keeps the import.

use std::cell::OnceCell;

use rowan::TextRange;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::{SmolStr, format_smolstr};
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_hir_queries::{
    ConventionSiteKind, DefId, DefKind, Expr, ExprId, InferenceResult, function_body,
};
use vlie_inference_bodies::inference;
use vlie_name_resolution::{
    ConventionName, ImportTarget, is_component_name, operator_functions, operator_tokens,
};
use vlie_parse_queries::positioning::significant_range;
use vlie_parse_queries::{SyntaxNode, SyntaxToken, identifier_name, kotlin_string_ref_name};
use vlie_salsa::TypeId;
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_hir_context::HirFileCheck;
use vlie_analysis_semantic_context::semantic::SemanticContext;

/// The check that reports K50001 on each unused Kotlin import.
pub struct UnusedImports;

impl HirFileCheck for UnusedImports {
    fn name(&self) -> &'static str {
        "KotlinUnusedImports"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KUnusedImport]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        let root = cx.cst_root();
        let imports = named_imports(&root);
        if imports.is_empty() {
            return;
        }
        vlie_runtime::counters::record_check(DiagnosticKind::KUnusedImport);
        let written = Written::of(&root);
        let map = cx.import_map();
        // A name an import reports an error for keeps every import of it:
        // which of two conflicting imports to drop is the author's choice.
        let reported: FxHashSet<&SmolStr> = imports
            .iter()
            .filter(|import| {
                map.diagnostics.iter().any(|d| {
                    d.range
                        .intersect(import.range)
                        .is_some_and(|r| !r.is_empty())
                })
            })
            .map(|import| &import.key)
            .collect();
        // Inference is read once, and only for a name that a value position
        // or a construct may use.
        let bodies = OnceCell::new();
        for import in &imports {
            if written.commented.contains(&import.key) || reported.contains(&import.key) {
                continue;
            }
            let targets = map.explicit.get(&import.key).map_or(&[][..], |t| t);
            // An unresolved import reports on its own, and removing it would
            // hide that.
            if targets
                .iter()
                .all(|t| matches!(t, ImportTarget::Unresolved))
            {
                continue;
            }
            let read = || bodies.get_or_init(|| Bodies::of(cx, &root));
            let used = written.names.get(&import.key).is_some_and(|places| {
                places
                    .iter()
                    .any(|p| may_use(cx, p, import, targets, &read))
            }) || (is_convention(&import.key)
                && read().keeps_convention(cx, import, targets));
            if !used {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KUnusedImport,
                    import.range,
                    [import.path.clone()],
                ));
            }
        }
    }
}

/// One `import a.b.name` or `import a.b.name as key`.
struct NamedImport {
    /// The dotted path as written.
    path: SmolStr,
    /// The name it brings into the file: the alias, else the last segment.
    key: SmolStr,
    /// The directive's significant range.
    range: TextRange,
}

/// The named imports of the file; an on-demand import brings names no check
/// of one name can see.
fn named_imports(root: &SyntaxNode) -> Vec<NamedImport> {
    root.descendants()
        .filter(|n| n.kind() == SyntaxKind::KT_IMPORT_DIRECTIVE)
        .filter_map(|node| {
            if node
                .children_with_tokens()
                .any(|e| e.kind() == SyntaxKind::STAR)
            {
                return None;
            }
            let segments: Vec<SmolStr> = node
                .children()
                .filter(|c| c.kind() == SyntaxKind::KT_NAME_REF)
                .filter_map(|c| ident_of(&c))
                .collect();
            let alias = node
                .children()
                .find(|c| c.kind() == SyntaxKind::KT_NAME)
                .and_then(|c| ident_of(&c));
            let key = alias.or_else(|| segments.last().cloned())?;
            Some(NamedImport {
                path: SmolStr::new(segments.join(".")),
                key,
                range: significant_range(root, node.text_range()),
            })
        })
        .collect()
}

fn ident_of(node: &SyntaxNode) -> Option<SmolStr> {
    node.children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(identifier_name(t.text())))
}

/// What the file writes outside its import and package directives.
#[derive(Default)]
struct Written {
    /// Each identifier and `$name` template entry that may refer to
    /// something, by the name it spells; a declaration's own name refers to
    /// nothing.
    names: FxHashMap<SmolStr, Vec<SyntaxToken>>,
    /// Each word of each comment, a KDoc link included.
    commented: FxHashSet<SmolStr>,
}

impl Written {
    fn of(root: &SyntaxNode) -> Self {
        let mut written = Written::default();
        let mut walk = root.preorder_with_tokens();
        while let Some(event) = walk.next() {
            let rowan::WalkEvent::Enter(element) = event else {
                continue;
            };
            let token = match element {
                rowan::NodeOrToken::Node(node) => {
                    if matches!(
                        node.kind(),
                        SyntaxKind::KT_IMPORT_DIRECTIVE | SyntaxKind::KT_PACKAGE_DIRECTIVE
                    ) {
                        walk.skip_subtree();
                    }
                    continue;
                }
                rowan::NodeOrToken::Token(token) => token,
            };
            let name = match token.kind() {
                SyntaxKind::IDENT
                    if token
                        .parent()
                        .is_some_and(|p| p.kind() == SyntaxKind::KT_NAME) =>
                {
                    continue;
                }
                SyntaxKind::IDENT => identifier_name(token.text()),
                SyntaxKind::STRING_REF => kotlin_string_ref_name(token.text()),
                kind => {
                    if kind.is_trivia() {
                        written.commented.extend(
                            token
                                .text()
                                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                                .filter(|w| !w.is_empty())
                                .map(SmolStr::new),
                        );
                    }
                    continue;
                }
            };
            let name = SmolStr::new(name);
            written.names.entry(name).or_default().push(token);
        }
        written
    }
}

/// Whether the name `token` writes may refer to what `import` brings in.
/// Only a place that evidently denotes something else does not.
fn may_use<'a, 'db: 'a>(
    cx: &SemanticContext<'db>,
    token: &SyntaxToken,
    import: &NamedImport,
    targets: &[ImportTarget<'db>],
    bodies: &dyn Fn() -> &'a Bodies<'db>,
) -> bool {
    let Some(parent) = token.parent() else {
        return true;
    };
    if token.kind() == SyntaxKind::STRING_REF {
        return !bodies().denotes_another(
            cx,
            &[(token.text_range(), token.kind())],
            import,
            targets,
        );
    }
    let node = match parent.kind() {
        SyntaxKind::KT_INFIX_EXPR => parent,
        SyntaxKind::KT_NAME_REF => {
            let Some(user) = parent.parent() else {
                return true;
            };
            if user.kind() == SyntaxKind::KT_USER_TYPE {
                // A later segment of a qualified type is a member of the
                // segment before it.
                let qualified = std::iter::successors(parent.prev_sibling_or_token(), |e| {
                    e.prev_sibling_or_token()
                })
                .any(|e| e.kind() == SyntaxKind::DOT);
                return !qualified && !declares_type_around(&parent, &import.key);
            }
            expression_of(&parent)
        }
        _ => return true,
    };
    // A call records its function on itself, not on its callee.
    let mut places = vec![(node.text_range(), node.kind())];
    if let Some(call) = node.parent().filter(|call| {
        call.kind() == SyntaxKind::KT_CALL_EXPR && call.first_child().as_ref() == Some(&node)
    }) {
        places.push((call.text_range(), call.kind()));
    }
    !bodies().denotes_another(cx, &places, import, targets)
}

/// The expression the name `name_ref` closes: its name expression, or the
/// selection or callable reference whose name it is.
fn expression_of(name_ref: &SyntaxNode) -> SyntaxNode {
    let mut node = name_ref.clone();
    if let Some(expr) = node
        .parent()
        .filter(|p| p.kind() == SyntaxKind::KT_NAME_EXPR)
    {
        node = expr;
    }
    match node.parent() {
        Some(owner)
            if matches!(
                owner.kind(),
                SyntaxKind::KT_DOT_EXPR | SyntaxKind::KT_SAFE_ACCESS_EXPR
            ) && owner.first_child().as_ref() != Some(&node) =>
        {
            owner
        }
        Some(owner) if owner.kind() == SyntaxKind::KT_CALLABLE_REF => owner,
        _ => node,
    }
}

/// Whether a declaration around `node` gives the type name `name` a meaning
/// that shadows an import: a type parameter, a classifier a class body around
/// it declares, or a local classifier declared before it.
fn declares_type_around(node: &SyntaxNode, name: &str) -> bool {
    let named = |decl: &SyntaxNode| {
        decl.children()
            .find(|c| c.kind() == SyntaxKind::KT_NAME)
            .and_then(|c| ident_of(&c))
            .is_some_and(|n| n == name)
    };
    let classifier = |kind: SyntaxKind| {
        matches!(
            kind,
            SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL | SyntaxKind::KT_TYPEALIAS_DECL
        )
    };
    let start = node.text_range().start();
    // A nested classifier doesn't see the type parameters around it, so none
    // beyond the nearest classifier is counted.
    let mut parameters_in_scope = true;
    node.ancestors().any(|scope| {
        let parameter = parameters_in_scope
            && scope
                .children()
                .filter(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM_LIST)
                .flat_map(|list| list.children())
                .any(|param| named(&param));
        parameters_in_scope &= !classifier(scope.kind());
        let member = matches!(
            scope.kind(),
            SyntaxKind::KT_CLASS_BODY | SyntaxKind::KT_BLOCK
        ) && scope.children().any(|decl| {
            classifier(decl.kind())
                && named(&decl)
                && (scope.kind() == SyntaxKind::KT_CLASS_BODY || decl.text_range().start() < start)
        });
        parameter || member
    })
}

/// Whether a construct can call a function of this name without writing it.
fn is_convention(name: &str) -> bool {
    ConventionName::from_name(name).is_some() || is_component_name(name)
}

/// What the file's bodies say its names and constructs resolve to.
#[derive(Default)]
struct Bodies<'db> {
    /// What inference resolved each expression written at a place of the tree
    /// to.
    resolved: FxHashMap<(TextRange, SyntaxKind), Vec<DefKind<'db>>>,
    /// Every function a call or an operator of the file resolves to.
    called: Vec<DefId<'db>>,
    /// The names of which some construct's function isn't decided.
    undecided: FxHashSet<SmolStr>,
    /// Whether a body reports an error, after which no construct is settled.
    broken: bool,
}

impl<'db> Bodies<'db> {
    fn of(cx: &SemanticContext<'db>, root: &SyntaxNode) -> Self {
        let db = cx.db();
        let file = cx.file();
        let mut uses = Bodies::default();
        // Whether each expression written at a place of the tree has a type.
        let mut typed: FxHashMap<(TextRange, SyntaxKind), bool> = FxHashMap::default();
        // The places a convention call that no name spells is resolved at.
        let mut sites: Vec<TextRange> = Vec::new();
        let bodies = crate::navigation::file_bodies(db, file);
        for func in bodies {
            let body = function_body(db, func);
            let body_base = vlie_hir_queries::body_base_offset(db, func);
            let infer = inference(db, func);
            uses.broken |= infer
                .diagnostics
                .iter()
                .chain(body.source_map.diagnostics().iter())
                .any(|d| d.kind.default_severity() == Severity::Error);
            uses.called
                .extend(infer.operator_resolutions().iter().map(|(_, def)| *def));
            uses.called.extend(
                body.body
                    .exprs
                    .iter()
                    .filter_map(|(expr, _)| infer.call_resolutions.get(expr).copied()),
            );
            for (ptr, &expr) in body.source_map.expr_sources() {
                *typed
                    .entry((ptr.file_range(body_base), ptr.kind()))
                    .or_default() |= has_type(db, &infer, expr);
                uses.resolved
                    .entry((ptr.file_range(body_base), ptr.kind()))
                    .or_default()
                    .extend(resolutions(&infer, expr));
            }
            for site in body.source_map.convention_sites() {
                let resolved = infer.call_resolutions.get(site.expr).is_some()
                    || infer.operator_resolutions_of(site.expr).next().is_some();
                if resolved {
                    sites.push(site.file_range(body_base));
                    continue;
                }
                match (site.kind, &body.body.exprs[site.expr]) {
                    (ConventionSiteKind::Delegate, _) => uses.undecided.extend(
                        ["getValue", "setValue", "provideDelegate"].map(SmolStr::new_static),
                    ),
                    (ConventionSiteKind::Unnamed, Expr::Call { method_name, .. }) => {
                        uses.undecided.insert(method_name.clone());
                    }
                    _ => {}
                }
            }
        }
        // Recovery from a syntax error can drop a construct.
        uses.broken |= root.descendants().any(|n| n.kind() == SyntaxKind::ERROR);
        uses.read_tree(root, &typed, &sites);
        uses
    }

    /// Whether everything resolved at `places`, the expressions that write
    /// the name of `import`, is something other than what it brings in. A
    /// place nothing is resolved at is undecided.
    fn denotes_another(
        &self,
        cx: &SemanticContext<'db>,
        places: &[(TextRange, SyntaxKind)],
        import: &NamedImport,
        targets: &[ImportTarget<'db>],
    ) -> bool {
        let found = || {
            places
                .iter()
                .filter_map(|place| self.resolved.get(place))
                .flatten()
        };
        // A call of the imported function is a use, whatever its callee is.
        if found().any(|def| {
            matches!(*def, DefKind::Function(member)
                if is_imported(cx, member.owner, member.index, import, targets))
        }) {
            return false;
        }
        // A local is found by its scope, whatever else the file gets wrong.
        if found().any(|def| matches!(def, DefKind::Local { .. })) {
            return true;
        }
        let other = |def: &DefKind<'db>| {
            let db = cx.db();
            match *def {
                DefKind::Function(member) | DefKind::Field(member) | DefKind::Property(member) => {
                    member_elsewhere(cx, member.owner, member.index, import, targets)
                }
                DefKind::Constructor(member) => type_elsewhere(db, member.owner, import, targets),
                DefKind::Type(owner) => type_elsewhere(db, owner, import, targets),
                _ => false,
            }
        };
        !self.broken && found().next().is_some() && found().all(other)
    }

    /// Mark undecided every name a construct of the tree can call that no
    /// body accounts for, such as one in a place no body is lowered from.
    fn read_tree(
        &mut self,
        root: &SyntaxNode,
        typed: &FxHashMap<(TextRange, SyntaxKind), bool>,
        sites: &[TextRange],
    ) {
        let is_typed =
            |node: &SyntaxNode| typed.get(&(node.text_range(), node.kind())) == Some(&true);
        let has_site = |node: &SyntaxNode| {
            sites
                .iter()
                .any(|&site| node.text_range().contains_range(site))
        };
        for node in root.descendants() {
            match node.kind() {
                SyntaxKind::KT_FOR_STMT if !has_site(&node) => self
                    .undecided
                    .extend(["iterator", "hasNext", "next"].map(SmolStr::new_static)),
                SyntaxKind::KT_PROPERTY_DELEGATE if !has_site(&node) => self
                    .undecided
                    .extend(["getValue", "setValue", "provideDelegate"].map(SmolStr::new_static)),
                SyntaxKind::KT_DESTRUCTURING_COMPONENT if !has_site(&node) => {
                    // The component's position names the function it calls.
                    let position = node
                        .parent()
                        .into_iter()
                        .flat_map(|p| p.children())
                        .filter(|c| c.kind() == SyntaxKind::KT_DESTRUCTURING_COMPONENT)
                        .position(|c| c == node);
                    if let Some(position) = position {
                        self.undecided
                            .insert(format_smolstr!("component{}", position + 1));
                    }
                }
                // A call of a value is an `invoke`.
                SyntaxKind::KT_CALL_EXPR if !is_typed(&node) => {
                    self.undecided.insert(SmolStr::new_static("invoke"));
                }
                _ => {}
            }
            // An operator is settled once each of its operands has a type, a
            // `when` condition's subject included.
            let subject = (node.kind() == SyntaxKind::KT_WHEN_CONDITION)
                .then(|| {
                    node.ancestors()
                        .find(|a| a.kind() == SyntaxKind::KT_WHEN_EXPR)
                })
                .flatten()
                .and_then(|when| {
                    when.children()
                        .find(|c| c.kind() == SyntaxKind::KT_WHEN_SUBJECT)
                })
                .and_then(|subject| subject.children().last());
            if operator_tokens(&node).next().is_some()
                && !node.children().chain(subject).all(|c| is_typed(&c))
            {
                for token in operator_tokens(&node) {
                    self.undecided.extend(
                        operator_functions(token.kind())
                            .iter()
                            .map(|name| SmolStr::new_static(name.as_str())),
                    );
                }
            }
        }
    }

    /// Whether a construct may call by convention what the import of the
    /// convention name brings in.
    fn keeps_convention(
        &self,
        cx: &SemanticContext<'db>,
        import: &NamedImport,
        targets: &[ImportTarget<'db>],
    ) -> bool {
        self.broken
            || self.undecided.contains(&import.key)
            || self.called.iter().any(|def| {
                matches!(def.kind, DefKind::Function(function)
                    if is_imported(cx, function.owner, function.index, import, targets))
            })
    }
}

/// What inference resolved the expression `expr` to.
fn resolutions<'db>(
    infer: &InferenceResult<'db>,
    expr: ExprId<'db>,
) -> impl Iterator<Item = DefKind<'db>> {
    let path = infer.path_resolutions.get(expr);
    let named = infer
        .type_name(expr)
        .filter(|_| path.is_none())
        .map(|name| DefKind::Type(name.type_id()));
    [
        path,
        infer.field_resolutions.get(expr),
        infer.method_ref_resolution(expr),
        infer.call_resolutions.get(expr),
        infer.constructor_resolution(expr),
        infer.value_callee(expr),
    ]
    .into_iter()
    .flatten()
    .map(|def| def.kind)
    .chain(named)
}

/// Whether the member `index` of `owner` is one `import` brings in.
fn is_imported<'db>(
    cx: &SemanticContext<'db>,
    owner: TypeId<'db>,
    index: u32,
    import: &NamedImport,
    targets: &[ImportTarget<'db>],
) -> bool {
    let db = cx.db();
    let decl = cx.type_decl(owner);
    let Some(member) = decl.member(db, index) else {
        return false;
    };
    let name = member.name.as_str();
    let facade = decl.is_kotlin_file_facade(db);
    // A member an import takes from an object or a companion object, which a
    // supertype of it may declare.
    let from_class = targets.iter().any(|target| {
        matches!(target, ImportTarget::Member { owner, .. }
            if !cx.type_decl(*owner).is_kotlin_file_facade(db))
    });
    if from_class && !facade && import.path.rsplit('.').next() == Some(name) {
        return true;
    }
    // A top-level function is imported through its package, not the facade
    // class that holds it.
    let fqn = owner.fqn(db);
    let container = if facade {
        fqn.package.to_string()
    } else {
        fqn.display()
    };
    import.path.strip_suffix(name).is_some_and(|rest| {
        (container.is_empty() && rest.is_empty())
            || rest.strip_suffix('.') == Some(container.as_str())
    })
}

/// Whether the member `index` of `owner`, resolved where the name of `import`
/// is written, is another declaration of that name. One of another name, such
/// as the `invoke` of an imported value, says nothing about the name.
fn member_elsewhere<'db>(
    cx: &SemanticContext<'db>,
    owner: TypeId<'db>,
    index: u32,
    import: &NamedImport,
    targets: &[ImportTarget<'db>],
) -> bool {
    cx.type_decl(owner)
        .member(cx.db(), index)
        .is_some_and(|member| member.name.as_str() == import.key.as_str())
        && !is_imported(cx, owner, index, import, targets)
}

/// Whether the classifier `owner`, resolved where the name of `import` is
/// written, is another classifier of that name than the one it brings in.
fn type_elsewhere<'db>(
    db: &'db dyn vlie_salsa::Db,
    owner: TypeId<'db>,
    import: &NamedImport,
    targets: &[ImportTarget<'db>],
) -> bool {
    let mut imported = targets
        .iter()
        .filter_map(|target| match target {
            ImportTarget::Type(id) => Some(*id),
            _ => None,
        })
        .peekable();
    imported.peek().is_some()
        && imported.all(|id| id != owner)
        && owner.fqn(db).display().rsplit('.').next() == Some(import.key.as_str())
}

/// Whether inference gave `expr` a type with no error in it.
fn has_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    infer: &InferenceResult<'db>,
    expr: ExprId<'db>,
) -> bool {
    infer
        .expr_types
        .get(expr)
        .is_some_and(|ty| !ty.has_error(db))
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    #[test]
    fn is_imported_requires_dot_separator_before_member_name() {
        let mut db = TestDb::new();
        db.add_kotlin("package a.x\nfun foo() = 1\n");
        let (file, _) = db.add_kotlin("package app\nimport a.xfoo\nfun use() = 1\n");
        db.seal_workspace();
        let cx = SemanticContext::new(db.db(), file);
        let top = vlie_declaration_index::source_package_members(
            db.db(),
            file.file_id(db.db()),
            "a.x",
            "foo",
        );
        let first = top.first().expect("a.x.foo");
        let fake_import = NamedImport {
            path: SmolStr::new("a.xfoo"),
            key: SmolStr::new("xfoo"),
            range: TextRange::default(),
        };
        assert!(!is_imported(
            &cx,
            first.facade,
            first.item_index,
            &fake_import,
            &[]
        ));
    }
}
