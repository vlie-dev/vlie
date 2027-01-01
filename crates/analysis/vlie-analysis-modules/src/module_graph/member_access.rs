// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JPMS visibility of the members one Java file reaches through an
//! expression (theme `04`): `J04011` and `J04002` for a member of a class
//! the file's module can't see, and `J04012` for a class a class-path
//! signature names that the unnamed module can't find (JLS 7.7.1, 7.7.5).

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::{SmolStr, format_smolstr};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_item_tree::same_compilation;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::TypeId;
use vlie_syntax_kind::SyntaxKind;

use super::membership::{Membership, NamedOwner};
use super::ownership::{ClassModule, ModuleKind, ModuleRef, class_module};
use super::placement;
use super::visibility::{Checks, ReportedVisibility, labelled, not_exported};

/// Where a member's declaring class has its signature read.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Declarer {
    /// In the named module that declares it.
    NamedModule,
    /// As a class file in the unnamed module.
    ClassFile,
    /// As a source of the file's own compilation, whose names that file's
    /// own checks report.
    Source,
    /// Somewhere the analysis doesn't know.
    Unknown,
}

/// One body of the file with its inferred types.
struct BodyTypes<'a, 'db> {
    db: &'db dyn vlie_salsa::Db,
    bwsm: &'a vlie_hir_queries::BodyWithSourceMap<'db>,
    inference: &'a vlie_hir_queries::InferenceResult<'db>,
    /// The function the body is.
    owner: vlie_hir_queries::FunctionLoc<'db>,
    /// The initializer of each local the body declares with one.
    initializers: FxHashMap<vlie_hir_queries::BindingId<'db>, vlie_hir_queries::ExprId<'db>>,
}

impl<'a, 'db> BodyTypes<'a, 'db> {
    fn new(
        db: &'db dyn vlie_salsa::Db,
        owner: vlie_hir_queries::FunctionLoc<'db>,
        bwsm: &'a vlie_hir_queries::BodyWithSourceMap<'db>,
        inference: &'a vlie_hir_queries::InferenceResult<'db>,
    ) -> Self {
        let body = &bwsm.body;
        let initializers = body
            .stmts
            .iter()
            .filter_map(|(_, stmt)| match stmt {
                vlie_hir_queries::Stmt::Let {
                    pat,
                    initializer: Some(initializer),
                    ..
                } => match &body.pats[*pat] {
                    vlie_hir_queries::Pat::Bind { binding, .. } => Some((*binding, *initializer)),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        Self {
            db,
            bwsm,
            inference,
            owner,
            initializers,
        }
    }

    /// The expression that produced the value `id` reads: `id` itself, or,
    /// for a local, the initializer it was declared with, followed through
    /// locals initialized from locals. A local's declared or `var`-inferred
    /// type comes from its declaration, never from a later assignment, so
    /// the initializer is what gave the value its class. `None` for a local
    /// declared without an initializer, such as a parameter.
    fn producer(
        &self,
        mut id: vlie_hir_queries::ExprId<'db>,
    ) -> Option<vlie_hir_queries::ExprId<'db>> {
        let mut seen: FxHashSet<vlie_hir_queries::BindingId<'db>> = FxHashSet::default();
        while let Some(binding) = self.local(id) {
            if !seen.insert(binding) {
                return None;
            }
            id = *self.initializers.get(&binding)?;
        }
        Some(id)
    }

    /// The call or field access that selects a member of the value of
    /// expression `id`.
    fn selection_on(
        &self,
        id: vlie_hir_queries::ExprId<'db>,
    ) -> Option<vlie_hir_queries::ExprId<'db>> {
        self.bwsm
            .body
            .exprs
            .iter()
            .find_map(|(outer, expr)| match expr {
                vlie_hir_queries::Expr::Call {
                    receiver: Some(receiver),
                    ..
                }
                | vlie_hir_queries::Expr::FieldAccess { receiver, .. }
                    if *receiver == id =>
                {
                    Some(outer)
                }
                _ => None,
            })
    }

    /// The local of this body that expression `id` reads, whether lowered
    /// as a local reference or as a name inference resolves to a local.
    fn local(&self, id: vlie_hir_queries::ExprId<'db>) -> Option<vlie_hir_queries::BindingId<'db>> {
        match &self.bwsm.body.exprs[id] {
            vlie_hir_queries::Expr::LocalRef(binding) => Some(*binding),
            vlie_hir_queries::Expr::Path(_) => {
                match self.inference.path_resolutions.get(id)?.kind {
                    vlie_hir_queries::DefKind::Local {
                        body_owner,
                        binding,
                    } if body_owner == self.owner => Some(binding),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The class declaring the member a call or field access `id` resolves
    /// to.
    fn declaring_class(&self, id: vlie_hir_queries::ExprId<'db>) -> Option<TypeId<'db>> {
        let declaring = match &self.bwsm.body.exprs[id] {
            vlie_hir_queries::Expr::Call { .. } => self.inference.call_resolutions.get(id),
            vlie_hir_queries::Expr::FieldAccess { .. } => self.inference.field_resolutions.get(id),
            _ => None,
        };
        match declaring.map(|def| def.kind) {
            Some(
                vlie_hir_queries::DefKind::Function(member)
                | vlie_hir_queries::DefKind::Field(member)
                | vlie_hir_queries::DefKind::Property(member),
            ) => Some(member.owner),
            _ => None,
        }
    }

    /// The class of expression `id`'s static type.
    fn class_of(&self, id: vlie_hir_queries::ExprId<'db>) -> Option<TypeId<'db>> {
        let ty = self.inference.expr_types.get(id)?;
        match ty.capture_upper_bound(self.db).kind(self.db) {
            vlie_type_model::TypeKind::Applied { base, .. } => Some(*base),
            _ => None,
        }
    }

    /// The receiver of the resolved call or field access `id` when it is a
    /// value. A receiver that names a type (simple or package-qualified),
    /// `this`, or `super` is the type-reference checks', not an indirect
    /// expression type.
    fn value_receiver(
        &self,
        id: vlie_hir_queries::ExprId<'db>,
    ) -> Option<vlie_hir_queries::ExprId<'db>> {
        let (receiver, resolved) = match &self.bwsm.body.exprs[id] {
            vlie_hir_queries::Expr::Call {
                receiver: Some(receiver),
                ..
            } => (*receiver, self.inference.call_resolutions.get(id)),
            vlie_hir_queries::Expr::FieldAccess { receiver, .. } => {
                (*receiver, self.inference.field_resolutions.get(id))
            }
            _ => return None,
        };
        resolved?;
        if self.inference.named_type(receiver).is_some() {
            return None;
        }
        match &self.bwsm.body.exprs[receiver] {
            vlie_hir_queries::Expr::This { .. } | vlie_hir_queries::Expr::Super { .. } => None,
            vlie_hir_queries::Expr::Path(_)
                if self
                    .inference
                    .path_resolutions
                    .get(receiver)
                    .is_some_and(|d| matches!(d.kind, vlie_hir_queries::DefKind::Type(_))) =>
            {
                None
            }
            _ => Some(receiver),
        }
    }
}

/// How the file's module reads the classes its member accesses go through.
struct Reader<'a> {
    /// The named module the file compiles into; `None` for the unnamed
    /// module.
    own: Option<&'a NamedOwner>,
    /// Whether a named module's class-path class is in the unnamed module:
    /// only where the class path is set apart from a module path.
    class_path_is_unnamed: bool,
}

impl<'db> Checks<'_, 'db> {
    /// Where the class `owner`, which declares a member a call or field
    /// access uses, has its signature read: a class of a named module reads
    /// it in that module, and a class of the class path, or of the unnamed
    /// module's sources another compilation compiles, in the unnamed module.
    fn declarer(&self, owner: TypeId<'db>) -> Declarer {
        match class_module(self.db, self.file_id(), owner, self.modules) {
            ClassModule::Named(_) => Declarer::NamedModule,
            ClassModule::ClassPath => Declarer::ClassFile,
            ClassModule::UnnamedSource(source)
                if !same_compilation(self.db, self.file_id(), source) =>
            {
                Declarer::ClassFile
            }
            ClassModule::UnnamedSource(_) => Declarer::Source,
            ClassModule::Unknown => Declarer::Unknown,
        }
    }

    /// `J04011` and `J04002` for a member reached through an expression
    /// whose class the file's module can't see, and `J04012` for a call or
    /// field access of a class-path signature whose class the unnamed module
    /// can't find.
    pub(super) fn member_sites(
        &self,
        root: &SyntaxNode,
        bodies: &[vlie_hir_queries::FunctionLoc<'db>],
        reported: &ReportedVisibility<'db>,
        out: &mut Vec<Diagnostic>,
    ) {
        let db = self.db;
        let own = match &self.modules.membership {
            Membership::Named(own) => Some(own),
            Membership::Unnamed => None,
            Membership::Unknown => return,
        };
        let reader = Reader {
            own,
            class_path_is_unnamed: !self.options().module_path.is_empty()
                || matches!(
                    placement(db, self.file),
                    Some(vlie_salsa::ModulePlacement::SourcePath { .. })
                ),
        };
        let mut not_found: FxHashSet<TypeId<'db>> = FxHashSet::default();
        for &func in bodies {
            let bwsm = vlie_hir_queries::function_body(db, func);
            let inference = vlie_inference_bodies::inference(db, func);
            let body = BodyTypes::new(db, func, &bwsm, &inference);
            for (id, _) in bwsm.body.exprs.iter() {
                if own.is_none()
                    && let Some(declaring) = body.declaring_class(id)
                    && self.declarer(declaring) == Declarer::ClassFile
                    && let Some(class) = body.class_of(id)
                    && !reported.types.contains(&class)
                    && !not_found.contains(&class)
                    && let Some(diagnostic) = self.signature_class_not_found(root, &body, id, class)
                {
                    out.push(diagnostic);
                    not_found.insert(class);
                }
                out.extend(self.member_through_expression(root, &body, id, &reader, reported));
            }
        }
    }

    /// `J04011` or `J04002` for the call or field access `id` when it goes
    /// through a value whose class the file's module can't see.
    fn member_through_expression(
        &self,
        root: &SyntaxNode,
        body: &BodyTypes<'_, 'db>,
        id: vlie_hir_queries::ExprId<'db>,
        reader: &Reader<'_>,
        reported: &ReportedVisibility<'db>,
    ) -> Option<Diagnostic> {
        let receiver = body.value_receiver(id)?;
        let tid = body.class_of(receiver)?;
        let package = tid.fqn(self.db).package;
        if (reported.types.contains(&tid) || reported.star_packages.contains(&package))
            && receiver_from_reported_type(body, receiver, reported)
        {
            return None;
        }
        // From the unnamed module, javac finds a class of a package it
        // can't see only through a signature a named module declares;
        // a class-path signature's is `J04012` at the call producing it,
        // directly or through the local it initializes, whose type is then
        // erroneous.
        if reader.own.is_none()
            && body
                .producer(receiver)
                .and_then(|producer| body.declaring_class(producer))
                .is_some_and(|c| self.declarer(c) != Declarer::NamedModule)
        {
            return None;
        }
        let site = match class_module(self.db, self.file_id(), tid, self.modules) {
            ClassModule::Named(module) => Some(module),
            ClassModule::ClassPath if reader.own.is_some() && reader.class_path_is_unnamed => None,
            _ => return None,
        };
        let name = body
            .bwsm
            .source_map
            .member_name_at(&id, vlie_hir_queries::body_base_offset(self.db, body.owner))?;
        let at = vlie_parse_queries::positioning::member_selection(root, name);
        match (reader.own, site) {
            (Some(own), Some(module)) => self.member_of_named(own, module, tid, &package, at),
            (Some(own), None) => self.member_of_unnamed(own, tid, &package, at),
            (None, Some(module)) => self.member_from_unnamed(module, tid, &package, at),
            (None, None) => None,
        }
    }

    /// The class `tid`'s qualified name, as javac's diagnostics give it.
    fn class_name(&self, tid: TypeId<'db>) -> SmolStr {
        let fqn = tid.fqn(self.db);
        let nested: Vec<&str> = fqn.class_path.iter().map(|s| s.as_str()).collect();
        SmolStr::new(nested.join("."))
    }

    /// A member a file of the named module `own` reaches through a class of
    /// named module `module`.
    fn member_of_named(
        &self,
        own: &NamedOwner,
        module: ModuleRef<'_>,
        tid: TypeId<'db>,
        package: &SmolStr,
        at: rowan::TextRange,
    ) -> Option<Diagnostic> {
        if module.name == &own.name {
            return None;
        }
        let class = self.class_name(tid);
        if !self.modules.reads(own, module.name) {
            return Some(Diagnostic::with_args(
                DiagnosticKind::MemberOfUnreadModule,
                at,
                [
                    class,
                    package.clone(),
                    labelled(module.name),
                    labelled(&own.name),
                ],
            ));
        }
        (!module.exports_to(package, &own.name, self.options()))
            .then(|| not_exported(&class, module.name, package, Some(&own.name), at))
    }

    /// A member a file of the named module `own` reaches through a class of
    /// the unnamed module, which it reads only by `--add-reads ...=ALL-UNNAMED`.
    fn member_of_unnamed(
        &self,
        own: &NamedOwner,
        tid: TypeId<'db>,
        package: &SmolStr,
        at: rowan::TextRange,
    ) -> Option<Diagnostic> {
        let reads_unnamed = self.options().add_reads.iter().any(|(module, targets)| {
            *module == own.name && targets.iter().any(|t| t == "ALL-UNNAMED")
        });
        (!reads_unnamed).then(|| {
            Diagnostic::with_args(
                DiagnosticKind::MemberOfUnreadModule,
                at,
                [
                    self.class_name(tid),
                    package.clone(),
                    SmolStr::new("the unnamed module"),
                    labelled(&own.name),
                ],
            )
        })
    }

    /// A member a file of the unnamed module reaches through a class of
    /// named module `module`.
    fn member_from_unnamed(
        &self,
        module: ModuleRef<'_>,
        tid: TypeId<'db>,
        package: &SmolStr,
        at: rowan::TextRange,
    ) -> Option<Diagnostic> {
        let unnamed = SmolStr::new("the unnamed module");
        if !self.resolved(module.name) {
            // An unresolved workspace module may be on the class path.
            if module.kind == ModuleKind::Workspace {
                return None;
            }
            return Some(Diagnostic::with_args(
                DiagnosticKind::MemberOfUnreadModule,
                at,
                [
                    self.class_name(tid),
                    package.clone(),
                    labelled(module.name),
                    unnamed,
                ],
            ));
        }
        (!module.exports_to_unnamed(package, self.options()))
            .then(|| not_exported(&self.class_name(tid), module.name, package, None, at))
    }

    /// `J04012` for the call or field access `id`, whose class-path
    /// signature gives it the type of class `class`, when the unnamed module
    /// can't see `class`'s package: javac looks the class up in the unnamed
    /// module, finds no class file for it, and reports `cant.access` once
    /// it needs the class, at the call's `(` or the field access's `.`.
    fn signature_class_not_found(
        &self,
        root: &SyntaxNode,
        body: &BodyTypes<'_, 'db>,
        id: vlie_hir_queries::ExprId<'db>,
        class: TypeId<'db>,
    ) -> Option<Diagnostic> {
        let bwsm = body.bwsm;
        let ClassModule::Named(module) = class_module(self.db, self.file_id(), class, self.modules)
        else {
            return None;
        };
        if module.kind == ModuleKind::Workspace && !self.resolved(module.name) {
            // An unresolved workspace module may be on the class path.
            return None;
        }
        let package = class.fqn(self.db).package;
        if self.resolved(module.name) && module.exports_to_unnamed(&package, self.options()) {
            return None;
        }
        let at = match &bwsm.body.exprs[id] {
            vlie_hir_queries::Expr::Call { .. } => {
                let ptr = bwsm.source_map.expr_source(id)?.as_ref()?;
                let call = ptr.node_in_file(
                    root,
                    vlie_hir_queries::body_base_offset(self.db, body.owner),
                )?;
                call.children()
                    .find(|c| c.kind() == SyntaxKind::ARG_LIST)?
                    .first_token()?
                    .text_range()
            }
            // javac completes a field's type where a member selection on
            // its value first needs the class, else where the field read is
            // checked against its context: the `.` of that selection, or
            // the field read's own.
            _ => {
                let selected = body.selection_on(id).unwrap_or(id);
                let name = bwsm.source_map.member_name_at(
                    &selected,
                    vlie_hir_queries::body_base_offset(self.db, body.owner),
                )?;
                let selection = vlie_parse_queries::positioning::member_selection(root, name);
                rowan::TextRange::at(selection.start(), 1.into())
            }
        };
        Some(Diagnostic::with_args(
            DiagnosticKind::SignatureClassNotFound,
            at,
            [
                self.class_name_qualified(class),
                package,
                module.name.clone(),
            ],
        ))
    }

    /// The class `tid`'s fully qualified name.
    fn class_name_qualified(&self, tid: TypeId<'db>) -> SmolStr {
        let fqn = tid.fqn(self.db);
        let class = self.class_name(tid);
        if fqn.package.is_empty() {
            class
        } else {
            format_smolstr!("{}.{class}", fqn.package)
        }
    }
}

/// Whether `receiver` reads a local/field/static-type binding whose type
/// already received an inaccessible-package error in this file, matching
/// javac's `ErrorType` suppression of follow-on member-access diagnostics.
fn receiver_from_reported_type<'db>(
    body: &BodyTypes<'_, 'db>,
    receiver: vlie_hir_queries::ExprId<'db>,
    reported: &ReportedVisibility<'db>,
) -> bool {
    match &body.bwsm.body.exprs[receiver] {
        vlie_hir_queries::Expr::LocalRef(_) | vlie_hir_queries::Expr::Path(_) => true,
        vlie_hir_queries::Expr::FieldAccess {
            receiver: inner, ..
        } => {
            matches!(
                body.bwsm.body.exprs[*inner],
                vlie_hir_queries::Expr::This { .. }
            ) || body
                .inference
                .named_type(*inner)
                .is_some_and(|t| reported.types.contains(&t))
        }
        vlie_hir_queries::Expr::Call {
            receiver: Some(inner),
            ..
        } => body
            .inference
            .named_type(*inner)
            .is_some_and(|t| reported.types.contains(&t)),
        _ => false,
    }
}
