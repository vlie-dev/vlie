// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JPMS visibility of the members one Java file reaches through an
//! expression (theme `04`): `J04011` and `J04002` for a member of a class
//! the file's module can't see, and `J04012` for a class a class-path
//! signature names that the unnamed module can't find (JLS 7.7.1, 7.7.5).

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::{SmolStr, format_smolstr};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::MemberId;
use vlie_item_tree::{TypeRef, same_compilation};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Type, TypeArg, TypeKind};

use super::membership::{Membership, NamedOwner};
use super::ownership::{ClassModule, ModuleKind, ModuleRef, class_module};
use super::placement;
use super::services::source_member_type;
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
    initializers: FxHashMap<vlie_hir_queries::BindingId<'db>, Initializer<'db>>,
}

/// What a local is initialized with.
#[derive(Copy, Clone)]
struct Initializer<'db> {
    value: vlie_hir_queries::ExprId<'db>,
    /// Whether the local's type is the value's, as `var` makes it.
    gives_type: bool,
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
                    type_ref,
                    initializer: Some(value),
                    ..
                } => match &body.pats[*pat] {
                    vlie_hir_queries::Pat::Bind { binding, .. } => Some((
                        *binding,
                        Initializer {
                            value: *value,
                            gives_type: match type_ref {
                                Some(TypeRef::Named {
                                    qualifier, name, ..
                                }) => qualifier.is_empty() && name.as_str() == "var",
                                Some(_) => false,
                                None => true,
                            },
                        },
                    )),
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
            id = self.initializers.get(&binding)?.value;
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
        match &self.bwsm.body.exprs[id] {
            vlie_hir_queries::Expr::Path(_) => None,
            _ => self.member(id).map(|member| member.owner),
        }
    }

    /// The member whose declaration gives expression `id` its type.
    fn member(&self, id: vlie_hir_queries::ExprId<'db>) -> Option<MemberId<'db>> {
        let resolved = match &self.bwsm.body.exprs[id] {
            vlie_hir_queries::Expr::Call { .. } => self.inference.call_resolutions.get(id),
            vlie_hir_queries::Expr::FieldAccess { .. } => self.inference.field_resolutions.get(id),
            vlie_hir_queries::Expr::Path(_) => self.inference.path_resolutions.get(id),
            _ => None,
        };
        match resolved?.kind {
            vlie_hir_queries::DefKind::Function(member)
            | vlie_hir_queries::DefKind::Field(member)
            | vlie_hir_queries::DefKind::Property(member) => Some(member),
            _ => None,
        }
    }

    /// Whether the static type of expression `id` is `class` or holds it, as
    /// `List<T>` and `T[]` hold `T`.
    fn type_holds(&self, id: vlie_hir_queries::ExprId<'db>, class: TypeId<'db>) -> bool {
        let mut parts: Vec<Type<'db>> = self.inference.expr_types.get(id).into_iter().collect();
        // A capture's bound can name the capture.
        let mut seen: FxHashSet<Type<'db>> = FxHashSet::default();
        while let Some(part) = parts.pop() {
            if !seen.insert(part) {
                continue;
            }
            match part.capture_upper_bound(self.db).kind(self.db) {
                TypeKind::Applied { base, args, outer } => {
                    if *base == class {
                        return true;
                    }
                    parts.extend(args.iter().filter_map(TypeArg::inner));
                    parts.extend(outer);
                }
                TypeKind::Array(element) => parts.push(*element),
                TypeKind::Intersection(bounds) => parts.extend(bounds),
                _ => {}
            }
        }
        false
    }

    /// The class of expression `id`'s static type.
    fn class_of(&self, id: vlie_hir_queries::ExprId<'db>) -> Option<TypeId<'db>> {
        let ty = self.inference.expr_types.get(id)?;
        match ty.capture_upper_bound(self.db).kind(self.db) {
            TypeKind::Applied { base, .. } => Some(*base),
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
        if self.has_erroneous_type(body, receiver, tid, reported) {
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
        let selection = || {
            let name = body
                .bwsm
                .source_map
                .member_name_at(&id, vlie_hir_queries::body_base_offset(self.db, body.owner))?;
            Some(vlie_parse_queries::positioning::member_selection(
                root, name,
            ))
        };
        match (
            class_module(self.db, self.file_id(), tid, self.modules),
            reader.own,
        ) {
            (ClassModule::Named(module), Some(own)) => {
                self.member_of_named(own, module, tid, &package, selection()?)
            }
            (ClassModule::Named(module), None) => {
                self.member_from_unnamed(module, tid, &package, selection()?)
            }
            (ClassModule::ClassPath, Some(own)) if reader.class_path_is_unnamed => {
                self.member_of_unnamed(own, tid, &package, selection()?)
            }
            _ => None,
        }
    }

    /// Whether javac gives `value`, of class `class`, an erroneous type,
    /// whose members it says nothing about: a declaration of the file's own
    /// module names a class it can't see, which is the error there, and the
    /// value is what that declaration holds, or comes out of it, as an
    /// element of a `List<T>` does. The same class is no error in a
    /// signature of another module, so the value is followed to where it
    /// comes from.
    fn has_erroneous_type(
        &self,
        body: &BodyTypes<'_, 'db>,
        value: vlie_hir_queries::ExprId<'db>,
        class: TypeId<'db>,
        reported: &ReportedVisibility<'db>,
    ) -> bool {
        let named_here = reported.types.contains(&class)
            || reported.star_packages.contains(&class.fqn(self.db).package);
        let mut seen: FxHashSet<vlie_hir_queries::ExprId<'db>> = FxHashSet::default();
        let mut at = value;
        while body.type_holds(at, class) && seen.insert(at) {
            if let Some(local) = body.local(at) {
                match body.initializers.get(&local) {
                    Some(from) if from.gives_type && body.type_holds(from.value, class) => {
                        at = from.value;
                        continue;
                    }
                    _ => return named_here,
                }
            }
            at = match &body.bwsm.body.exprs[at] {
                vlie_hir_queries::Expr::Call { receiver, .. } => {
                    if self.declared_with(body.member(at), class) {
                        return true;
                    }
                    match receiver {
                        Some(receiver) => *receiver,
                        None => return false,
                    }
                }
                vlie_hir_queries::Expr::FieldAccess { receiver, .. } => {
                    if self.declared_with(body.member(at), class) {
                        return true;
                    }
                    *receiver
                }
                vlie_hir_queries::Expr::Path(_) => {
                    let member = body.member(at);
                    // No member is a local of a body around this one.
                    return match member {
                        Some(_) => self.declared_with(member, class),
                        None => named_here,
                    };
                }
                vlie_hir_queries::Expr::Index { base, .. } => *base,
                vlie_hir_queries::Expr::ForEach { source, .. } => *source,
                vlie_hir_queries::Expr::New { .. } | vlie_hir_queries::Expr::Cast { .. } => {
                    return named_here;
                }
                _ => return false,
            };
            // A static member of a class the file can't name.
            if let Some(named) = body.inference.named_type(at) {
                return reported.types.contains(&named);
            }
        }
        false
    }

    /// Whether `member` is a source member of the file's own module whose
    /// declared type names `class`.
    fn declared_with(&self, member: Option<MemberId<'db>>, class: TypeId<'db>) -> bool {
        let Some(member) = member else {
            return false;
        };
        let DeclOrigin::Source(source) = member.owner.origin(self.db) else {
            return false;
        };
        let owner = class_module(self.db, self.file_id(), member.owner, self.modules);
        let own_module = match (owner, &self.modules.membership) {
            (ClassModule::Named(module), Membership::Named(own)) => module.name == &own.name,
            (ClassModule::UnnamedSource(source), Membership::Unnamed) => {
                same_compilation(self.db, self.file_id(), source)
            }
            _ => false,
        };
        let (true, Some(source)) = (own_module, self.db.lookup_file(source)) else {
            return false;
        };
        let Some(declared) = source_member_type(self.db, member.owner, member.index) else {
            return false;
        };
        let imports = vlie_name_resolution::import_map::file_import_map(self.db, source);
        let mut parts = vec![&declared];
        while let Some(part) = parts.pop() {
            match part.unannotated() {
                named @ TypeRef::Named {
                    type_args,
                    qualifier_args,
                    ..
                } => {
                    let named =
                        vlie_name_resolution::resolve_type_ref_to_id(self.db, &imports, named);
                    if named == Some(class) {
                        return true;
                    }
                    parts.extend(type_args);
                    parts.extend(qualifier_args.iter().flatten());
                }
                TypeRef::Array { element, .. } => parts.push(element),
                TypeRef::Wildcard {
                    bound: Some((_, bound)),
                } => parts.push(bound),
                _ => {}
            }
        }
        false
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
