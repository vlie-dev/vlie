// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K50001 `KUnusedImport` (SPC-1950, REQ-9930): a named import whose name the
//! file spells nowhere and whose function no construct calls by convention.
//!
//! Kotlin calls an imported `plus`, `getValue` or `componentN` without
//! writing its name, so a name alone can't settle such an import. For an
//! import of a convention name the check reads what inference resolved, and
//! keeps the import unless every construct of the file that could call the
//! name was decided: a zero false positive rule, so anything unknown keeps
//! it.

use rowan::TextRange;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, Severity, SyntaxKind};
use vlie_hir::{
    ConventionSiteKind, DefId, DefKind, Expr, ExprId, FunctionLoc, InferenceResult,
    file_annotation_bodies, file_field_initializers, file_functions, function_body,
};
use vlie_infer::inference;
use vlie_parser::positioning::significant_range;
use vlie_parser::{SyntaxNode, identifier_name, kotlin_string_ref_name};
use vlie_resolve::{
    ConventionName, ImportTarget, is_component_name, operator_functions, operator_tokens,
};

use crate::hir::HirFileCheck;
use crate::semantic::SemanticContext;

/// The check that reports K50001 on each unused Kotlin import.
pub struct UnusedImports;

impl HirFileCheck for UnusedImports {
    fn name(&self) -> &'static str {
        "KotlinUnusedImports"
    }

    fn kinds(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KUnusedImport]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        let root = cx.cst_root();
        let imports = named_imports(&root);
        if imports.is_empty() {
            return;
        }
        vlie_common::counters::record_check(DiagnosticKind::KUnusedImport);
        let spelled = spelled_names(&root);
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
        let unspelled: Vec<&NamedImport> = imports
            .iter()
            .filter(|import| !spelled.contains(&import.key) && !reported.contains(&import.key))
            // An unresolved import reports on its own, and removing it
            // would hide that.
            .filter(|import| {
                map.explicit.get(&import.key).is_some_and(|targets| {
                    targets
                        .iter()
                        .any(|t| !matches!(t, ImportTarget::Unresolved))
                })
            })
            .collect();
        if unspelled.is_empty() {
            return;
        }
        // Inference runs only for a file with an unspelled import of a name a
        // construct can call.
        let conventions = unspelled
            .iter()
            .any(|import| is_convention(&import.key))
            .then(|| Conventions::of(cx, &root));
        for import in unspelled {
            if is_convention(&import.key)
                && conventions.as_ref().is_some_and(|uses| {
                    uses.keep(
                        cx,
                        import,
                        map.explicit.get(&import.key).map_or(&[], |t| t.as_slice()),
                    )
                })
            {
                continue;
            }
            out.push(Diagnostic::with_args(
                DiagnosticKind::KUnusedImport,
                import.range,
                [import.path.clone()],
            ));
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

/// Every name the file spells outside its import and package directives:
/// each identifier, each `$name` template entry, and each word of each
/// comment, a KDoc link included.
fn spelled_names(root: &SyntaxNode) -> FxHashSet<SmolStr> {
    let mut names = FxHashSet::default();
    let mut walk = root.preorder_with_tokens();
    while let Some(event) = walk.next() {
        let rowan::WalkEvent::Enter(element) = event else {
            continue;
        };
        match element {
            rowan::NodeOrToken::Node(node) => {
                if matches!(
                    node.kind(),
                    SyntaxKind::KT_IMPORT_DIRECTIVE | SyntaxKind::KT_PACKAGE_DIRECTIVE
                ) {
                    walk.skip_subtree();
                }
            }
            rowan::NodeOrToken::Token(token) => match token.kind() {
                SyntaxKind::IDENT => {
                    names.insert(SmolStr::new(identifier_name(token.text())));
                }
                SyntaxKind::STRING_REF => {
                    names.insert(SmolStr::new(kotlin_string_ref_name(token.text())));
                }
                kind if kind.is_trivia() => names.extend(
                    token
                        .text()
                        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                        .filter(|w| !w.is_empty())
                        .map(SmolStr::new),
                ),
                _ => {}
            },
        }
    }
    names
}

/// Whether a construct can call a function of this name without writing it.
fn is_convention(name: &str) -> bool {
    ConventionName::from_name(name).is_some() || is_component_name(name)
}

/// What the file's bodies say its constructs call by convention.
#[derive(Default)]
struct Conventions<'db> {
    /// Every function a call or an operator of the file resolves to.
    called: Vec<DefId<'db>>,
    /// The names of which some construct's function isn't decided.
    undecided: FxHashSet<SmolStr>,
    /// Whether a body reports an error, after which no construct is settled.
    broken: bool,
}

impl<'db> Conventions<'db> {
    fn of(cx: &SemanticContext<'db>, root: &SyntaxNode) -> Self {
        let db = cx.db();
        let file = cx.file();
        let mut uses = Conventions::default();
        // Whether each expression written at a place of the tree has a type.
        let mut typed: FxHashMap<(TextRange, SyntaxKind), bool> = FxHashMap::default();
        // The places a convention call that no name spells is resolved at.
        let mut sites: Vec<TextRange> = Vec::new();
        let bodies: Vec<FunctionLoc<'db>> = file_functions(db, file)
            .into_iter()
            .chain(file_field_initializers(db, file))
            .chain(file_annotation_bodies(db, file))
            .collect();
        for func in bodies {
            let body = function_body(db, func);
            let infer = inference(db, func);
            uses.broken |= infer
                .diagnostics
                .iter()
                .chain(body.source_map.diagnostics.iter())
                .any(|d| d.kind.default_severity() == Severity::Error);
            uses.called
                .extend(infer.operator_resolutions().iter().map(|(_, def)| *def));
            uses.called.extend(
                body.body
                    .exprs
                    .iter()
                    .filter_map(|(expr, _)| infer.call_resolutions.get(expr).copied()),
            );
            for (ptr, &expr) in &body.source_map.expr_map {
                *typed.entry((ptr.range, ptr.kind)).or_default() |= has_type(db, &infer, expr);
            }
            for site in &body.source_map.convention_sites {
                let resolved = infer.call_resolutions.get(site.expr).is_some()
                    || infer.operator_resolutions_of(site.expr).next().is_some();
                if resolved {
                    sites.push(site.range);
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
                            .insert(SmolStr::new(format!("component{}", position + 1)));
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

    /// Whether the import of a convention name may be used.
    fn keep(
        &self,
        cx: &SemanticContext<'db>,
        import: &NamedImport,
        targets: &[ImportTarget<'db>],
    ) -> bool {
        if self.broken || self.undecided.contains(&import.key) {
            return true;
        }
        let db = cx.db();
        // A member an import takes from an object or a companion object, which
        // a supertype of it may declare.
        let from_class = targets.iter().any(|target| {
            matches!(target, ImportTarget::Member { owner, .. }
                if !cx.type_decl(*owner).is_kotlin_file_facade(db))
        });
        self.called.iter().any(|def| {
            let DefKind::Function(function) = def.kind else {
                return false;
            };
            let decl = cx.type_decl(function.owner);
            let Some(member) = decl.member(db, function.index) else {
                return false;
            };
            let name = member.name.as_str();
            let facade = decl.is_kotlin_file_facade(db);
            if from_class && !facade && name == import.key.as_str() {
                return true;
            }
            // A top-level function is imported through its package, not the
            // facade class that holds it.
            let owner = function.owner.fqn(db);
            let container = if facade {
                owner.package.to_string()
            } else {
                owner.display()
            };
            import
                .path
                .strip_suffix(name)
                .is_some_and(|rest| rest.strip_suffix('.').unwrap_or(rest) == container.as_str())
        })
    }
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
