// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J24011 `PossibleThisEscape`: a constructor of a class a subclass in
//! another compilation unit can extend hands the object under construction
//! to code that subclass can supply, before the subclass's own constructor
//! has run. javac reports it in its `this-escape` lint category, off by
//! default.
//!
//! The analysis scope is the top-level class: its constructors, field
//! initializers, instance initializer blocks, and the non-overridable
//! methods, non-public/in-scope constructors, member/local/anonymous class
//! creations, and invoked lambdas they reach inside it are followed. A leak
//! is a point where the object (directly, via a public outer instance, or
//! indirectly via an array or deferred lambda/method reference) reaches code
//! outside that scope or an overridable method. Each unit (constructor,
//! field initializer, or instance initializer block) reports at most once,
//! at the leak whose innermost point comes first in source, with a related
//! location for each followed call down to it.

use std::cmp::Ordering;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_declaration_types::ItemLoc;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::FunctionLoc;
use vlie_item_tree::{ClassItem, ClassKind, Item, ItemTree, MemberItem, Modifiers, Visibility};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};

use vlie_analysis_hir_context::HirFileCheck;
use vlie_analysis_semantic_context::semantic::SemanticContext;

mod control;
mod eval;
mod init;
mod invoke;
mod refs;
mod resolve;
mod state;

use state::{Scope, Warning};

/// The message of each related location, one per followed call.
pub(super) const VIA_INVOCATION: &str =
    "The possible 'this' escape continues here, through this call.";

/// HIR file check emitting J24011 `PossibleThisEscape`.
pub(super) struct ThisEscapeCheck;

impl HirFileCheck for ThisEscapeCheck {
    fn name(&self) -> &'static str {
        "ThisEscapeCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::PossibleThisEscape]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        let kind = DiagnosticKind::PossibleThisEscape;
        if !cx.check_enabled(kind) {
            return;
        }
        vlie_runtime::counters::record_check(kind);
        let db = cx.db();
        let file = cx.file();
        if !package_exported(db, file) {
            return;
        }
        let tree = vlie_item_tree::queries::item_tree(db, file);
        let root = cx.cst_root();
        let suppressions = vlie_analysis_suppression::suppression::suppressions(db, file);
        let file_id = file.file_id(db);

        for (top, item) in tree.items.iter().enumerate() {
            let Item::Class(class) = item else {
                continue;
            };
            let Some(top_name) = class.name.as_ref() else {
                continue;
            };
            let mut scope = Scope::new(db, file_id, tree, &root, SmolStr::new(top_name.as_str()));
            let public = class.visibility == Visibility::Public;
            each_class(
                class,
                &ItemLoc::top_level(top as u32),
                public,
                &mut |class, loc| {
                    scope.analyze_class(class, loc);
                },
            );
            emit_warnings(file_id, scope.into_warnings(), &suppressions, out);
        }
    }
}

/// Filter suppressed warnings, trim initializer frames, sort from innermost
/// leak backwards, remove redundant chains, cap to one warning per unit, and
/// emit diagnostics.
fn emit_warnings<'db>(
    file_id: FileId,
    mut warnings: Vec<Warning<'db>>,
    suppressions: &[vlie_analysis_suppression::suppression::Suppression],
    out: &mut Vec<Diagnostic>,
) {
    // Suppression is evaluated before trimming initializer frames so a
    // `@SuppressWarnings("this-escape")` on a constructor also silences the
    // field initializers and initializer blocks that only it runs.
    warnings.retain(|w| !w.is_suppressed(suppressions));

    for warning in &mut warnings {
        warning.trim_initializer_frames();
    }
    warnings.retain(|w| !w.stack.is_empty());

    // Sort by stack frames in reverse calling order (innermost leak first,
    // shorter chain before longer chain on identical suffix) so redundant
    // chains immediately follow the chain that subsumes them.
    warnings.sort_by(Warning::cmp_reverse_stack);

    let mut deduped: Vec<Warning<'db>> = Vec::with_capacity(warnings.len());
    for warning in warnings {
        if deduped
            .last()
            .is_some_and(|prev| warning.is_redundant_with(prev))
        {
            continue;
        }
        deduped.push(warning);
    }

    // Emit at most one warning per unit (constructor, field initializer, or
    // instance initializer block).
    let mut warned_origins: FxHashSet<WarningOrigin<'db>> = FxHashSet::default();
    for warning in deduped {
        if warned_origins.insert(warning.origin) {
            out.push(report(file_id, &warning.stack));
        }
    }
}

/// The unit that owns a warning: a constructor, a field initializer, or an
/// instance initializer block.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum WarningOrigin<'db> {
    Body(FunctionLoc<'db>),
}

/// One frame in a warning's call stack.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct StackFrame<'db> {
    pub(super) origin: WarningOrigin<'db>,
    pub(super) site: rowan::TextRange,
    pub(super) is_initializer: bool,
    pub(super) suppressible: bool,
}

impl<'db> Warning<'db> {
    fn is_suppressed(
        &self,
        suppressions: &[vlie_analysis_suppression::suppression::Suppression],
    ) -> bool {
        let kind = DiagnosticKind::PossibleThisEscape;
        self.stack.iter().rev().any(|frame| {
            frame.suppressible
                && vlie_analysis_suppression::suppression::silenced_at(
                    suppressions,
                    kind,
                    frame.site.start(),
                    kind.default_severity(),
                )
        })
    }

    fn trim_initializer_frames(&mut self) {
        if let Some(pos) = self.stack.iter().position(|f| f.is_initializer) {
            self.stack.drain(..=pos);
        }
    }

    fn cmp_reverse_stack(&self, other: &Self) -> Ordering {
        let mut i = self.stack.len();
        let mut j = other.stack.len();
        loop {
            match (i.checked_sub(1), j.checked_sub(1)) {
                (None, None) => return Ordering::Equal,
                (None, Some(_)) => return Ordering::Less,
                (Some(_), None) => return Ordering::Greater,
                (Some(ni), Some(nj)) => {
                    i = ni;
                    j = nj;
                    let ord = self.stack[i]
                        .site
                        .start()
                        .cmp(&other.stack[j].site.start())
                        .then_with(|| self.stack[i].site.end().cmp(&other.stack[j].site.end()));
                    if ord != Ordering::Equal {
                        return ord;
                    }
                }
            }
        }
    }

    fn is_redundant_with(&self, other: &Self) -> bool {
        let Some(extra) = self.stack.len().checked_sub(other.stack.len()) else {
            return false;
        };
        other
            .stack
            .iter()
            .enumerate()
            .all(|(idx, frame)| self.stack[extra + idx].site == frame.site)
    }
}

/// The warning at the chain's first point, with a related location for each
/// later one.
fn report(file_id: FileId, stack: &[StackFrame<'_>]) -> Diagnostic {
    let mut diagnostic = Diagnostic::new(DiagnosticKind::PossibleThisEscape, stack[0].site);
    for frame in &stack[1..] {
        diagnostic = diagnostic.with_related(file_id, frame.site, VIA_INVOCATION);
    }
    diagnostic
}

/// Call `f` on `class` and every member class inside it, at any depth, with
/// whether each one and every class enclosing it are public, a member of an
/// interface or an annotation interface counting as public.
pub(super) fn each_class(
    class: &ClassItem,
    loc: &ItemLoc,
    public_chain: bool,
    f: &mut impl FnMut(&ClassItem, &ItemLoc),
) {
    if public_chain {
        f(class, loc);
    }
    for (index, member) in class.members.iter().enumerate() {
        if let MemberItem::Nested(inner) = member {
            let public = inner.visibility == Visibility::Public
                || (class.kind.members_are_implicitly_public()
                    && inner.visibility == Visibility::PackagePrivate);
            each_class(
                inner,
                &loc.clone().nested(index as u32),
                public_chain && public,
                f,
            );
        }
    }
}

/// Whether the file's package can be seen by a subclass in another module:
/// any package of the unnamed module, and a package the descriptor of the
/// file's own source root exports, to every module or only to some.
fn package_exported(db: &dyn Db, file: vlie_salsa::SourceFile) -> bool {
    let graph = vlie_analysis_modules::module_graph::module_graph(db);
    let Some((_, descriptor)) = graph.owning_descriptor(db, file) else {
        return true;
    };
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let package = tree
        .package
        .as_ref()
        .map(|p| {
            p.segments()
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(".")
        })
        .unwrap_or_default();
    descriptor.exports.iter().any(|e| e.package == package)
}

/// Whether a class whose enclosing classes are all public can be extended
/// from another compilation unit: a class or an interface that is neither
/// final nor sealed.
pub(super) fn extensible(class: &ClassItem) -> bool {
    matches!(class.kind, ClassKind::Class | ClassKind::Interface)
        && !class.modifiers.contains(Modifiers::FINAL)
        && !class.modifiers.contains(Modifiers::SEALED)
}

/// The class at `loc` in `tree`.
pub(super) fn class_at<'t>(tree: &'t ItemTree, loc: &ItemLoc) -> Option<&'t ClassItem> {
    let Some(Item::Class(top)) = tree.items.get(loc.top_level as usize) else {
        return None;
    };
    let mut class = top;
    for &index in loc.nesting.iter() {
        let Some(MemberItem::Nested(inner)) = class.members.get(index as usize) else {
            return None;
        };
        class = inner;
    }
    Some(class)
}

/// Whether `owner` and every class enclosing it in `tree` are public.
pub(super) fn is_public_chain(tree: &ItemTree, loc: &ItemLoc) -> bool {
    let Some(Item::Class(top)) = tree.items.get(loc.top_level as usize) else {
        return false;
    };
    if top.visibility != Visibility::Public {
        return false;
    }
    let mut class = top;
    for &index in loc.nesting.iter() {
        let Some(MemberItem::Nested(inner)) = class.members.get(index as usize) else {
            return false;
        };
        let public = inner.visibility == Visibility::Public
            || (class.kind.members_are_implicitly_public()
                && inner.visibility == Visibility::PackagePrivate);
        if !public {
            return false;
        }
        class = inner;
    }
    true
}

/// Map `loc` to its source `TypeId` in `file_id`.
pub(super) fn source_type_id<'db>(
    db: &'db dyn Db,
    file_id: FileId,
    tree: &ItemTree,
    loc: &ItemLoc,
) -> Option<TypeId<'db>> {
    let fqn = vlie_declaration_index::compute_fqn(file_id, tree, loc);
    (!fqn.class_path.is_empty()).then(|| TypeId::new(db, DeclOrigin::Source(file_id), fqn))
}

/// Helper alias for cached supertype sets.
pub(super) type SupertypeCache<'db> = FxHashMap<TypeId<'db>, FxHashSet<TypeId<'db>>>;

/// Syntax root wrapper re-exported for `eval`.
pub(super) type CstRoot<'a> = &'a SyntaxNode;
