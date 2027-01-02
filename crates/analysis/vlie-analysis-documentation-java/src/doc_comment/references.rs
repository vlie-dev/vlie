// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J28023 to J28033 — the `reference` group of javac's `-Xdoclint`
//! (SPC-1828): a reference that names nothing, and a tag that doesn't fit
//! the declaration it documents, as `Checker` in `jdk.javadoc` reads them.
//!
//! The references are resolved once a file, by
//! [`doc_reference_targets`](vlie_analysis_documentation::documentation::java::doc_reference_targets).

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::CstPtr;
use vlie_parse_queries::doc_comment::{
    AttachedComment, DocComment, DocItem, ReferenceTag, attached_comment, documented_declarations,
    is_anonymous_class_body,
};
use vlie_parse_queries::{AstNode, SyntaxNode, ast::java::MethodDecl};
use vlie_salsa::TypeId;
use vlie_syntax_kind::SyntaxKind;

use super::{enclosing_type, name_text, parameters, type_parameters};
use vlie_analysis_declarations_java::checked::resolve_fqn;
use vlie_analysis_documentation::documentation::java::{
    DocReferenceTargets, JavaDocScope, JavaDocTarget, doc_reference_targets,
};
use vlie_analysis_semantic_context::semantic::{
    SemanticCheck, SemanticContext, SemanticVisitor, TypeNameAt, type_name_at,
};

/// The declarations of a file that carry a documentation comment javac
/// reads, each with that comment and its start. Anonymous class bodies and
/// compact compilation units' implicit classes carry no comment of their
/// own; a field declaration's variables share one `FIELD_DECL` node.
fn commented(root: &SyntaxNode) -> Vec<(SyntaxNode, TextSize, DocComment)> {
    documented_declarations(root)
        .into_iter()
        .filter(|decl| {
            !is_anonymous_class_body(decl)
                && !vlie_analysis_declarations_java::is_implicit_class(decl)
        })
        .filter_map(|decl| {
            let attached: AttachedComment = attached_comment(&decl)?;
            let start = attached.first_token().text_range().start();
            Some((decl, start, attached.parse()?))
        })
        .collect()
}

/// The `reference` group of javac's `-Xdoclint`.
pub struct DocReferenceCheck;

const CODES: &[DiagnosticKind] = &[
    DiagnosticKind::UnresolvedDocReference,
    DiagnosticKind::DocParamNamesNoParameter,
    DiagnosticKind::ThrowsTagForUndeclaredException,
    DiagnosticKind::DocValueTagInvalid,
    DiagnosticKind::DocParamInvalid,
    DiagnosticKind::DocReturnInvalid,
    DiagnosticKind::DocThrowsInvalid,
    DiagnosticKind::DocProvidesInvalid,
    DiagnosticKind::DocUsesInvalid,
    DiagnosticKind::DocServiceNotFound,
    DiagnosticKind::DocRefInMissingModule,
];

impl SemanticCheck for DocReferenceCheck {
    fn name(&self) -> &'static str {
        "DocReferenceCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        CODES
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(DocReferenceVisitor)
    }
}

struct DocReferenceVisitor;

impl SemanticVisitor for DocReferenceVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::SOURCE_FILE]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let enabled: Vec<DiagnosticKind> = CODES
            .iter()
            .copied()
            .filter(|kind| cx.check_enabled(*kind))
            .collect();
        if enabled.is_empty() {
            return;
        }
        for kind in &enabled {
            vlie_runtime::counters::record_check(*kind);
        }
        let mut reader = Reader {
            cx,
            targets: doc_reference_targets(cx.db(), cx.file()),
            imports_fail: imports_fail(cx),
            classpath_incomplete: cx
                .db()
                .classpath_completeness()
                .is_some_and(|c| c.is_incomplete(cx.db(), cx.file().file_id(cx.db()))),
            out: Vec::new(),
        };
        for (decl, start, comment) in commented(node) {
            for item in comment.items() {
                reader.item(&decl, start, &item);
            }
        }
        // javac reports one message at one position once.
        let mut seen = FxHashSet::default();
        out.extend(
            reader
                .out
                .into_iter()
                .filter(|d| enabled.contains(&d.kind) && seen.insert((d.kind.code(), d.range))),
        );
    }
}

/// Whether an import of the file doesn't resolve, which leaves what its
/// names mean unknown.
fn imports_fail(cx: &SemanticContext<'_>) -> bool {
    cx.import_map().diagnostics.iter().any(|d| {
        matches!(
            d.kind,
            DiagnosticKind::UnresolvedImport
                | DiagnosticKind::PackageDoesNotExist
                | DiagnosticKind::StaticImportNotFromClassOrInterface
        )
    })
}

/// Whether `decl` declares a method that returns a value.
fn returns_value(decl: &SyntaxNode) -> bool {
    MethodDecl::cast(decl.clone()).is_some_and(|method| !method.returns_void())
}

/// The names javac's `@param` may document on `decl`, type parameters or
/// values.
fn documentable(decl: &SyntaxNode, type_parameter: bool) -> Vec<SmolStr> {
    if type_parameter {
        return type_parameters(decl);
    }
    let owner = match decl.kind() {
        // A compact canonical constructor takes its record's components.
        SyntaxKind::CONSTRUCTOR_DECL
            if !decl.children().any(|c| c.kind() == SyntaxKind::PARAM_LIST) =>
        {
            enclosing_type(decl).filter(|a| a.kind() == SyntaxKind::RECORD_DECL)
        }
        SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL | SyntaxKind::RECORD_DECL => {
            Some(decl.clone())
        }
        _ => None,
    };
    owner
        .iter()
        .flat_map(parameters)
        .filter_map(|p| name_text(&p))
        .collect()
}

/// What `@throws` names, when it is a `Throwable`.
struct Thrown<'db> {
    /// Its class, or a type variable's leftmost bound.
    class: TypeId<'db>,
    /// The type variable it is, if one.
    variable: Option<SmolStr>,
}

struct Reader<'a, 'db> {
    cx: &'a SemanticContext<'db>,
    targets: Arc<DocReferenceTargets<'db>>,
    imports_fail: bool,
    classpath_incomplete: bool,
    out: Vec<Diagnostic>,
}

impl<'db> Reader<'_, 'db> {
    fn report(&mut self, kind: DiagnosticKind, range: TextRange) {
        self.out.push(Diagnostic::new(kind, range));
    }

    fn report_with(&mut self, kind: DiagnosticKind, range: TextRange, arg: SmolStr) {
        self.out.push(Diagnostic::with_args(kind, range, [arg]));
    }

    /// What the reference at `range` of `decl`'s comment names, `Unknown`
    /// where a failed import or an incomplete classpath could hide it.
    fn target(&self, decl: &SyntaxNode, range: TextRange) -> JavaDocTarget<'db> {
        let target = self
            .targets
            .of(&CstPtr::from_node(decl, TextSize::default()))
            .iter()
            .find(|reference| reference.range == range)
            .map_or(JavaDocTarget::Unknown, |reference| reference.target.clone());
        match target {
            _ if self.imports_fail => JavaDocTarget::Unknown,
            JavaDocTarget::NotInScope | JavaDocTarget::MissingModule(_)
                if self.classpath_incomplete =>
            {
                JavaDocTarget::Unknown
            }
            target => target,
        }
    }

    /// javac's `visitReference`: reports a reference that names nothing.
    fn unresolved(&mut self, target: &JavaDocTarget<'db>, range: TextRange) {
        match target {
            JavaDocTarget::Unresolved | JavaDocTarget::NotInScope => {
                self.report(DiagnosticKind::UnresolvedDocReference, range);
            }
            JavaDocTarget::MissingModule(module) => {
                self.report_with(DiagnosticKind::DocRefInMissingModule, range, module.clone());
            }
            _ => {}
        }
    }

    fn item(&mut self, decl: &SyntaxNode, start: TextSize, item: &DocItem<'_>) {
        let at = |tag_at: TextSize| TextRange::at(start + tag_at, TextSize::from(1));
        match item {
            DocItem::Param {
                tag_at,
                type_parameter,
                name,
                range,
            } => {
                if documentable(decl, *type_parameter).contains(*name) {
                    return;
                }
                match decl.kind() {
                    SyntaxKind::METHOD_DECL
                    | SyntaxKind::CONSTRUCTOR_DECL
                    | SyntaxKind::RECORD_DECL => {
                        self.report(DiagnosticKind::DocParamNamesNoParameter, *range + start);
                    }
                    SyntaxKind::CLASS_DECL | SyntaxKind::INTERFACE_DECL if *type_parameter => {
                        self.report(DiagnosticKind::DocParamNamesNoParameter, *range + start);
                    }
                    _ => self.report(DiagnosticKind::DocParamInvalid, at(*tag_at)),
                }
            }
            DocItem::Return { tag_at } => {
                if !returns_value(decl) {
                    self.report(DiagnosticKind::DocReturnInvalid, at(*tag_at));
                }
            }
            DocItem::Reference {
                tag,
                tag_at,
                reference,
            } => {
                let range = reference.range + start;
                let target = self.target(decl, range);
                match tag {
                    ReferenceTag::Link | ReferenceTag::See => {
                        if target == JavaDocTarget::Primitive {
                            self.report(DiagnosticKind::UnresolvedDocReference, range);
                        }
                        self.unresolved(&target, range);
                    }
                    ReferenceTag::InheritDoc | ReferenceTag::SerialField => {
                        self.unresolved(&target, range);
                    }
                    ReferenceTag::Throws => self.throws(decl, &target, at(*tag_at), range),
                    ReferenceTag::Provides | ReferenceTag::Uses => {
                        if decl.kind() != SyntaxKind::MODULE_DECL {
                            let kind = if *tag == ReferenceTag::Provides {
                                DiagnosticKind::DocProvidesInvalid
                            } else {
                                DiagnosticKind::DocUsesInvalid
                            };
                            self.report(kind, at(*tag_at));
                        }
                        if matches!(
                            target,
                            JavaDocTarget::Primitive
                                | JavaDocTarget::Unresolved
                                | JavaDocTarget::NotInScope
                                | JavaDocTarget::MissingModule(_)
                        ) {
                            self.report(DiagnosticKind::DocServiceNotFound, at(*tag_at));
                        }
                        self.unresolved(&target, range);
                    }
                }
            }
            DocItem::Value {
                tag_at,
                reference,
                format,
            } => {
                let constant = match reference {
                    None => self.declares_constant(decl),
                    Some(reference) => {
                        let range = reference.range + start;
                        let target = self.target(decl, range);
                        self.unresolved(&target, range);
                        self.is_constant(&target)
                    }
                };
                if constant == Some(false) {
                    self.report(DiagnosticKind::DocValueTagInvalid, at(*tag_at));
                }
                if let Some((range, false)) = format {
                    self.report(DiagnosticKind::DocValueTagInvalid, *range + start);
                }
            }
        }
    }

    /// Whether `target` is a constant field, or `None` when it can't be
    /// told.
    fn is_constant(&self, target: &JavaDocTarget<'db>) -> Option<bool> {
        match target {
            JavaDocTarget::Unknown
            | JavaDocTarget::Local {
                owner: None,
                field: true,
                ..
            } => None,
            JavaDocTarget::Member {
                owner,
                index,
                field: true,
            }
            | JavaDocTarget::Local {
                owner: Some(owner),
                index,
                field: true,
                ..
            } => {
                let db = self.cx.db();
                let from = self.cx.file().file_id(db);
                Some(
                    vlie_name_resolution::constant::field_constant(db, from, *owner, *index)
                        .is_some(),
                )
            }
            _ => Some(false),
        }
    }

    /// Whether the documented declaration is a constant field, for a
    /// `{@value}` with no reference.
    fn declares_constant(&self, decl: &SyntaxNode) -> Option<bool> {
        if decl.kind() != SyntaxKind::FIELD_DECL {
            return Some(false);
        }
        let scope = JavaDocScope::new(self.cx, decl);
        let names = decl
            .children()
            .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
            .filter_map(|d| name_text(&d));
        for name in names {
            match self.is_constant(&scope.own(&name)) {
                Some(true) => {}
                other => return other,
            }
        }
        Some(true)
    }

    fn class(&self, package: &[&str], name: &str) -> Option<TypeId<'db>> {
        resolve_fqn(self.cx, package, name)
    }

    /// javac's `visitThrows`.
    fn throws(
        &mut self,
        decl: &SyntaxNode,
        target: &JavaDocTarget<'db>,
        tag: TextRange,
        range: TextRange,
    ) {
        let (class, variable) = match target {
            JavaDocTarget::Unresolved
            | JavaDocTarget::NotInScope
            | JavaDocTarget::MissingModule(_) => {
                self.report(DiagnosticKind::UnresolvedDocReference, tag);
                return;
            }
            JavaDocTarget::Unknown => return,
            JavaDocTarget::Type(class) => (Some(*class), None),
            JavaDocTarget::TypeVariable { name, bound } => {
                let Some(bound) = bound else {
                    return;
                };
                (Some(*bound), Some(name.clone()))
            }
            _ => (None, None),
        };
        let Some(throwable) = self.class(&["java", "lang"], "Throwable") else {
            return;
        };
        let scope = JavaDocScope::new(self.cx, decl);
        let thrown = match class {
            Some(class) => {
                let (supertypes, complete) = scope.supertypes_of(class);
                if supertypes.contains(&throwable) {
                    Some((Thrown { class, variable }, supertypes))
                } else if complete {
                    None
                } else {
                    return;
                }
            }
            None => None,
        };
        let executable = matches!(
            decl.kind(),
            SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL
        );
        let Some((thrown, supertypes)) = thrown.filter(|_| executable) else {
            self.report(DiagnosticKind::DocThrowsInvalid, tag);
            return;
        };
        let unchecked = ["RuntimeException", "Error"].iter().any(|name| {
            self.class(&["java", "lang"], name)
                .is_some_and(|c| supertypes.contains(&c))
        });
        if unchecked || self.declares_thrown(decl, &thrown, &supertypes) != Some(false) {
            return;
        }
        let shown = thrown.variable.unwrap_or_else(|| {
            let fqn = thrown.class.fqn(self.cx.db());
            let parts: Vec<&str> = std::iter::once(fqn.package.as_str())
                .filter(|p| !p.is_empty())
                .chain(fqn.class_path.iter().map(SmolStr::as_str))
                .collect();
            SmolStr::new(parts.join("."))
        });
        self.report_with(
            DiagnosticKind::ThrowsTagForUndeclaredException,
            range,
            shown,
        );
    }

    /// Whether `thrown` is assignable to a type the `throws` clause of
    /// `decl` names, or `None` when one of them doesn't resolve.
    fn declares_thrown(
        &self,
        decl: &SyntaxNode,
        thrown: &Thrown<'db>,
        supertypes: &FxHashSet<TypeId<'db>>,
    ) -> Option<bool> {
        let declared = decl
            .children()
            .filter(|c| c.kind() == SyntaxKind::THROWS_LIST)
            .flat_map(|list| list.children())
            .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE);
        let name_node = decl.children().find(|c| c.kind() == SyntaxKind::NAME)?;
        let imports = self.cx.import_map();
        let mut unknown = false;
        for ty in declared {
            let type_ref = vlie_item_tree::java_type_ref(&ty);
            if let vlie_item_tree::TypeRef::Named {
                qualifier, name, ..
            } = type_ref.unannotated()
                && qualifier.is_empty()
                && let TypeNameAt::TypeVar(declared) =
                    type_name_at(self.cx.db(), &imports, &name_node, name.as_str())
            {
                if let Some(variable) = &thrown.variable {
                    match self.variable_assignable_to(&name_node, variable, &declared.declaration) {
                        Some(true) => return Some(true),
                        Some(false) => {}
                        None => unknown = true,
                    }
                }
                continue;
            }
            match self.cx.resolve_type_ref_at(&name_node, &type_ref) {
                Some(class) if supertypes.contains(&class) => return Some(true),
                Some(_) => {}
                None => unknown = true,
            }
        }
        (!unknown).then_some(false)
    }

    /// Whether a thrown variable names `target` or has it as a transitive
    /// upper bound. Resolve each bound at its own declaration to preserve
    /// type-parameter identity when a method shadows a class parameter.
    fn variable_assignable_to(
        &self,
        at: &SyntaxNode,
        variable: &str,
        target: &SyntaxNode,
    ) -> Option<bool> {
        let db = self.cx.db();
        let imports = self.cx.import_map();
        let TypeNameAt::TypeVar(mut current) = type_name_at(db, &imports, at, variable) else {
            return None;
        };
        let mut seen = FxHashSet::default();
        loop {
            if current.declaration == *target {
                return Some(true);
            }
            if !seen.insert(current.declaration.clone()) {
                return None;
            }
            let Some(vlie_item_tree::TypeRef::Named {
                qualifier, name, ..
            }) = current
                .bounds
                .first()
                .map(vlie_item_tree::TypeRef::unannotated)
            else {
                return Some(false);
            };
            if !qualifier.is_empty() {
                return Some(false);
            }
            let TypeNameAt::TypeVar(bound) =
                type_name_at(db, &imports, &current.declaration, name.as_str())
            else {
                return Some(false);
            };
            current = bound;
        }
    }
}
