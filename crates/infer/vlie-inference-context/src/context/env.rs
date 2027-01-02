// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the body under inference reads of its environment, its expected types
//! and the types recorded so far.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use vlie_hir_queries::{BindingId, ExprId, FunctionLoc, InferenceResult};
use vlie_name_resolution::FileImportMap;
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

use super::{Expected, InferenceContext};
use crate::state::InferenceStage;
use crate::utils::is_java;

impl<'db> InferenceContext<'db> {
    /// The declaration of `tid` as this body's compilation reads it: a
    /// library class from the copy its classpath gives first (ADR-0571).
    pub fn type_decl(&self, tid: TypeId<'_>) -> Arc<vlie_declaration_index::TypeDecl> {
        vlie_declaration_index::type_decl_in(self.db, self.view, tid)
    }

    /// The direct supertypes of `tid` as this body's file reads them.
    pub fn supertypes_of(&self, tid: TypeId<'db>) -> vlie_declaration_index::DirectSupertypes<'db> {
        vlie_name_resolution::direct_supertypes_in(self.db, self.view, tid)
    }

    /// The rule deciding which interfaces a lambda or method reference of
    /// this body converts to: that of the language the body is written in.
    pub fn sam_rule(&self) -> vlie_type_relations::functional::SamRule {
        vlie_type_relations::functional::SamRule::of(
            self.file_import_map.language,
            &vlie_salsa::resolve_target_versions(self.db, self.file),
        )
    }

    /// Whether the kotlinc that builds this body's file has `change`.
    pub fn kotlinc_has(&self, change: vlie_core::KotlincChange) -> bool {
        vlie_salsa::resolve_target_versions(self.db, self.file).kotlinc_has(change)
    }

    /// The modifiers of the method at `member_index` of `owner`, read from
    /// the body that declares it for a local or anonymous class, whose
    /// members no class declaration lists. `None` when that member is no
    /// method.
    pub fn method_modifiers(
        &self,
        owner: TypeId<'db>,
        member_index: u32,
    ) -> Option<vlie_item_tree::Modifiers> {
        match owner.origin(self.db) {
            vlie_salsa::DeclOrigin::Local { .. } | vlie_salsa::DeclOrigin::Anonymous { .. } => {
                match vlie_hir_queries::local_or_anon_members(self.db, owner)?
                    .get(member_index as usize)?
                {
                    vlie_item_tree::MemberItem::Method(m) => Some(m.modifiers),
                    _ => None,
                }
            }
            _ => self
                .type_decl(owner)
                .member(self.db, member_index)
                .filter(|m| {
                    matches!(
                        m.kind,
                        vlie_declaration_types::MemberDeclKind::Method { .. }
                    )
                })
                .map(|m| m.modifiers),
        }
    }

    /// Whether a lookup in progress leaves out the member at `index` of
    /// `owner` (see `hidden_members`).
    pub fn is_hidden(&self, owner: vlie_salsa::TypeId<'db>, index: u32) -> bool {
        !self.hidden_members.is_empty() && self.hidden_members.contains(&(owner, index))
    }

    /// The declarations of `file` as this body's language reads them: a
    /// Kotlin file's JVM projection from a Java body (ADR-0679).
    pub fn declarations(&self, file: vlie_salsa::SourceFile) -> &'db Arc<vlie_item_tree::ItemTree> {
        vlie_declaration_index::declarations_in(self.db, self.view, file)
    }

    /// The function the member at `member_index` of the class at `loc` in
    /// `file`, as [`Self::declarations`] lists it, is declared as.
    pub fn declared_member_function(
        &self,
        file: vlie_salsa::SourceFile,
        loc: &vlie_declaration_types::ItemLoc,
        member_index: u32,
    ) -> FunctionLoc<'db> {
        vlie_inference_interface::body_inference_hooks::declared_member_function(
            self.db,
            self.view,
            file,
            loc,
            member_index,
        )
    }

    /// The omitted return type of the Kotlin function `callee` of `file`, as
    /// a reader through this body's view sees it, without recording the
    /// read: a caller that only might use the type, as the construction of
    /// an overload candidate that may never be chosen, records it with
    /// [`Self::record_implicit_return`] once the type is used.
    pub fn viewed_implicit_return_type(
        &self,
        file: vlie_salsa::SourceFile,
        callee: FunctionLoc<'db>,
    ) -> Option<vlie_type_model::Type<'db>> {
        let ty = vlie_inference_interface::body_inference_hooks::fn_inferred_return_type(
            self.db, callee,
        )?;
        Some(vlie_inference_interface::body_inference_hooks::as_viewed(
            self.db, self.view, file, ty,
        ))
    }

    /// The omitted return type of the Kotlin function `callee`, as
    /// [`vlie_inference_interface::body_inference_hooks::fn_inferred_return_type`]
    /// infers it, recorded as read by this body.
    pub fn implicit_return_type(
        &self,
        callee: FunctionLoc<'db>,
    ) -> Option<vlie_type_model::Type<'db>> {
        self.record_implicit_return(callee);
        vlie_inference_interface::body_inference_hooks::fn_inferred_return_type(self.db, callee)
    }

    /// Record that this body's types use the omitted return type of the
    /// Kotlin function `callee`. Only a type that determines the body's
    /// types is recorded, because which bodies use which implicit return
    /// types is what decides whether one depends on itself (K10001): a
    /// candidate read and then not chosen adds no dependency.
    pub fn record_implicit_return(&self, callee: FunctionLoc<'db>) {
        self.implicit_returns_read.borrow_mut().insert(callee);
    }

    /// The implicit-return dependencies recorded so far, for rollback tests.
    #[cfg(feature = "test-utils")]
    pub fn implicit_returns_read_snapshot(&self) -> FxHashSet<FunctionLoc<'db>> {
        self.implicit_returns_read.borrow().clone()
    }

    /// Whether `accepts` takes a candidate. What it reads of implicit return
    /// types to decide counts as read by this body only when it does.
    pub fn reads_if(&self, accepts: impl FnOnce() -> bool) -> bool {
        // Collected apart, so a candidate costs what it reads and never what
        // the body has read so far.
        let before = self.implicit_returns_read.take();
        let accepted = accepts();
        self.keep_reads(before, accepted);
        accepted
    }

    /// The candidate `probe` chooses. As [`Self::reads_if`], what it reads
    /// counts only when it chooses one.
    pub fn chosen<T>(&self, probe: impl FnOnce() -> Option<T>) -> Option<T> {
        let before = self.implicit_returns_read.take();
        let chosen = probe();
        self.keep_reads(before, chosen.is_some());
        chosen
    }

    /// [`Self::chosen`] for an attempt that types the body as it goes.
    pub fn typed_if_chosen<T>(
        &mut self,
        attempt: impl FnOnce(&mut Self) -> Option<T>,
    ) -> Option<T> {
        let before = self.implicit_returns_read.take();
        let typed = attempt(self);
        self.keep_reads(before, typed.is_some());
        typed
    }

    /// Restore the reads `before` a candidate, adding its own when it is
    /// `chosen`.
    fn keep_reads(&self, before: FxHashSet<FunctionLoc<'db>>, chosen: bool) {
        let read = self.implicit_returns_read.replace(before);
        if chosen {
            self.implicit_returns_read.borrow_mut().extend(read);
        }
    }

    /// Whether the check that reports `kind` runs on the body's file, as
    /// `vlie_salsa::check_enabled` decides it from the configuration and
    /// the file's compilation (ADR-0670).
    pub fn check_enabled(&self, kind: vlie_diagnostics::DiagnosticKind) -> bool {
        vlie_salsa::check_enabled(self.db, self.func.file(self.db), kind)
    }

    /// Borrow the file import map.
    pub fn fim(&self) -> &FileImportMap<'db> {
        &self.file_import_map
    }

    /// Live resolution facts for the body currently being inferred: answers
    /// `switch_is_enhanced` for `self.func` from the selector types already
    /// inferred in lexical order (without re-entering the `inference` Salsa
    /// query), and reads enclosing creating bodies through `inference_cyclic`.
    pub fn resolution_facts(&self) -> crate::resolution_facts::WalkFacts<'_, 'db> {
        crate::resolution_facts::WalkFacts::new(self)
    }

    /// Evaluate a Java compile-time constant expression under the walk's live
    /// [`Self::resolution_facts`] so pattern bindings introduced after enhanced
    /// switches shadow constant fields of the same name.
    pub fn constant_value(&self, expr: ExprId<'db>) -> Option<vlie_type_model::constant::Constant> {
        vlie_name_resolution::constant::constant_value_with(
            self.db,
            self.func,
            &self.bwsm,
            &self.file_import_map,
            expr,
            &self.resolution_facts(),
        )
    }

    /// Whether a Java switch case guard restricts the case under the walk's
    /// live [`Self::resolution_facts`].
    pub fn is_restricting_guard(&self, guard: Option<ExprId<'db>>) -> bool {
        vlie_name_resolution::constant::is_restricting_guard_with(
            self.db,
            self.func,
            &self.bwsm,
            &self.file_import_map,
            guard,
            &self.resolution_facts(),
        )
    }

    /// Resolve `expr` to the local binding it references, checking JLS 6.3.2
    /// pattern introductions against the live switches already inferred.
    pub fn resolve_local(&self, expr: ExprId<'db>) -> Option<BindingId<'db>> {
        match &self.bwsm.body.exprs[expr] {
            vlie_hir_queries::Expr::LocalRef(b) => Some(*b),
            vlie_hir_queries::Expr::Path(p) if p.segments.len() == 1 => {
                let scope = self.bwsm.scopes.scope_of(expr);
                let facts = self.resolution_facts();
                let is_enhanced = |switch| {
                    vlie_name_resolution::ResolutionFacts::switch_is_enhanced(
                        &facts, self.db, self.func, switch,
                    )
                };
                vlie_name_resolution::completion::local_named_in_force(
                    self.db,
                    &self.file_import_map,
                    self.func,
                    &self.bwsm,
                    scope,
                    &p.segments[0],
                    &is_enhanced,
                )
            }
            _ => None,
        }
    }

    /// Record the value an assignment stores, as opposed to the assignment
    /// expression's own type. An unresolved value stays in the solver until
    /// fixup. A candidate for which no value is written has no type proof.
    pub fn record_assignment_value(&mut self, expr: ExprId<'db>, value: Option<InferTy<'db>>) {
        if !self.captured_mutable_locals.contains_write(self.func, expr)
            && self.func.inner_path(self.db).is_none()
        {
            return;
        }
        let Some(value) = value else {
            self.assignment_values.remove(&expr);
            self.record_capture_value(expr, None);
            return;
        };
        if let Some(ty) = self.table.peek_resolved(&value, self.db)
            && !ty.has_solver_state(self.db)
        {
            self.record_capture_value(expr, Some(ty));
        }
        self.assignment_values.insert(expr, value);
    }

    pub(super) fn record_capture_value(&mut self, expr: ExprId<'db>, ty: Option<Type<'db>>) {
        self.captured_mutable_locals
            .record_type(self.func, expr, ty);
        if !self.enclosing_captures.is_empty() {
            self.enclosing_write_values.insert(expr, ty);
        }
    }

    /// Read a lexical ancestor in the corresponding inference stage.
    pub fn enclosing_inference(&self, owner: FunctionLoc<'db>) -> Arc<InferenceResult<'db>> {
        if let Some(environment) = self.enclosing_overrides.get(&owner) {
            return environment.result.clone();
        }
        match self.stage {
            InferenceStage::Types => {
                vlie_inference_interface::body_inference_hooks::inference_cyclic(self.db, owner)
            }
            InferenceStage::Complete | InferenceStage::Validate => {
                vlie_inference_interface::body_inference_hooks::completed_lexical_ancestor(
                    self.db, owner,
                )
            }
        }
    }

    /// Whether the local's declaring body has candidate capturing writes.
    pub fn has_capture_candidates(&self, owner: FunctionLoc<'db>, binding: BindingId<'db>) -> bool {
        if owner == self.func {
            self.captured_mutable_locals.has_captures(binding)
        } else {
            self.enclosing_captures
                .get(&owner)
                .is_some_and(|captures| captures.has_captures(binding))
        }
    }

    /// Check a local or captured read using the same ordered assignment
    /// relation. Only the current body's in-place classification can change.
    pub fn local_read_unstable(
        &self,
        owner: FunctionLoc<'db>,
        binding: BindingId<'db>,
        read: &crate::refinements::LocalRead<'db>,
        runs_in_place: impl Fn(ExprId<'db>) -> bool,
    ) -> bool {
        let captures = if owner == self.func {
            Some(&self.captured_mutable_locals)
        } else {
            self.enclosing_captures.get(&owner).map(AsRef::as_ref)
        };
        captures.is_some_and(|captures| captures.is_unstable(binding, self, read, runs_in_place))
    }

    /// The InferTy already recorded for `id` by the non-recursive walk, or the
    /// error type if the expression was not (yet) evaluated. A worklist
    /// continuation reads its children's results through this accessor instead of
    /// recursing into them.
    ///
    /// A Java expression whose value javac capture-converts carries the
    /// capture (ADR-0610): see `Self::captured_value`.
    pub fn expr_ty(&self, id: ExprId<'db>) -> InferTy<'db> {
        match self.recorded_ty(id) {
            InferTy::Resolved(ty) => {
                let value = self.captured_value(id, ty);
                InferTy::Resolved(self.pcla.substitute_fixed(self.db, value))
            }
            other => other,
        }
    }

    /// The type recorded for `id` before capture: a cast's is the type it
    /// names, which javac's cast checks compare (`Check.checkRedundantCast`
    /// reads `tree.clazz.type`).
    pub fn recorded_ty(&self, id: ExprId<'db>) -> InferTy<'db> {
        self.in_progress
            .expr_tys
            .get(id)
            .cloned()
            .unwrap_or_else(|| self.error_ty())
    }

    /// The type of `id` as the receiver of a member access: captured whatever
    /// the expression is, because javac captures a member access's site
    /// (`Attr.visitSelect`, JLS 15.11.1, 15.12.3), so `a[i].get()` on a
    /// `List<?>[]` reads `get` through a capture as `l.get()` does.
    pub fn receiver_ty(&self, id: ExprId<'db>) -> InferTy<'db> {
        match self.expr_ty(id) {
            InferTy::Resolved(t) if is_java(self) => {
                InferTy::Resolved(crate::utils::capture_at_expression(self, id, t))
            }
            InferTy::Resolved(t) => InferTy::Resolved(self.pcla.receiver_lookup_type(self.db, t)),
            other => other,
        }
    }

    /// The type of `receiver` as seen by a member access: without its null
    /// for a safe selector, which runs only on a value (`receiver?.f()` or
    /// `receiver?.field`).
    pub fn access_receiver_ty(&self, access: ExprId<'db>, receiver: ExprId<'db>) -> InferTy<'db> {
        match self.receiver_ty(receiver) {
            InferTy::Resolved(ty)
                if self.safe_call_inner.contains_key(&access)
                    && matches!(
                        ty.nullability(self.db),
                        Nullability::Nullable | Nullability::Unknown
                    )
                    && !matches!(ty.kind(self.db), TypeKind::Error | TypeKind::Never) =>
            {
                InferTy::Resolved(vlie_type_hierarchy::kotlin_nullability::non_null(
                    self.db, self.view, ty,
                ))
            }
            other => other,
        }
    }

    /// `ty`, the type recorded for `id`, as the expression's value: in Java,
    /// the capture of a variable read, an invocation's result, a cast's value
    /// and an assignment's value (JLS 6.5.6.1, 15.12.3, 15.16, 15.26; javac's
    /// `Attr.checkIdInternal`, `visitApply`, `visitTypeCast`, `visitAssign`),
    /// identified by `id` (ADR-0610). The left operand of an assignment is a
    /// variable, not a value, and keeps its declared type. Any other
    /// expression, and a Kotlin one, is its recorded type.
    pub(super) fn captured_value(&self, id: ExprId<'db>, ty: Type<'db>) -> Type<'db> {
        if !is_java(self)
            || !matches!(
                self.bwsm.body.exprs[id],
                vlie_hir_queries::Expr::LocalRef(_)
                    | vlie_hir_queries::Expr::Path(_)
                    | vlie_hir_queries::Expr::FieldAccess { .. }
                    | vlie_hir_queries::Expr::Call { .. }
                    | vlie_hir_queries::Expr::ForEach { .. }
                    | vlie_hir_queries::Expr::Cast { .. }
                    | vlie_hir_queries::Expr::Assign { .. }
            )
            || self.is_assignment_target(id)
        {
            return ty;
        }
        crate::utils::capture_at_expression(self, id, ty)
    }

    /// Whether `id` is the target of an assignment, the left operand of an
    /// `=`, which writes the variable without reading it.
    pub fn is_assignment_target(&self, id: ExprId<'db>) -> bool {
        self.assigned_variables.contains(&id)
    }

    /// A [`vlie_type_display::TypePrinter`] whose display convention matches
    /// the file's language, so Java diagnostics render `int`/`boolean`
    /// and Kotlin diagnostics render `Int`/`Boolean`.
    pub fn type_printer(&self) -> vlie_type_display::TypePrinter<'db> {
        let kotlin = self.file_import_map.language.is_kotlin();
        vlie_type_display::TypePrinter::new(self.db).with_kotlin_style(kotlin)
    }

    /// The type expected by the enclosing context (top of stack), if any.
    pub fn current_expected(&self) -> Option<&InferTy<'db>> {
        self.expected().ty()
    }

    /// What the enclosing context (top of stack) expects.
    pub fn expected(&self) -> &Expected<'db> {
        self.expected_stack.last().unwrap_or(&Expected::Nothing)
    }

    /// Records the class or interface type the lambda or method reference
    /// `expr` is typed against, when the context expects one.
    pub fn record_functional_target(&mut self, expr: ExprId<'db>) {
        if let Some(InferTy::Resolved(ty)) = self.current_expected().cloned()
            && matches!(ty.kind(self.db), TypeKind::Applied { .. })
        {
            self.functional_targets.insert(expr, ty);
        }
    }

    pub fn push_expected(&mut self, expected: Expected<'db>) {
        self.expected_stack.push(expected);
    }

    pub fn pop_expected(&mut self) {
        self.expected_stack.pop();
    }

    /// The target of a `return` in the body being walked, if any.
    pub fn return_target(&self) -> Option<InferTy<'db>> {
        self.return_targets.last().cloned().flatten()
    }

    pub fn push_return_target(&mut self, ty: Option<InferTy<'db>>) {
        self.return_targets.push(ty);
    }

    pub fn pop_return_target(&mut self) {
        self.return_targets.pop();
    }

    /// The target of a `yield` in the switch-expression arm being walked.
    pub fn yield_target(&self) -> Option<InferTy<'db>> {
        self.yield_targets.last().cloned().flatten()
    }

    pub fn push_yield_target(&mut self, ty: Option<InferTy<'db>>) {
        self.yield_targets.push(ty);
    }

    pub fn pop_yield_target(&mut self) {
        self.yield_targets.pop();
    }

    /// The type of a `primitive` value in this body's language: `int` in
    /// Java and `kotlin.Int` in Kotlin.
    pub fn value_type(&self, primitive: PrimitiveType) -> Type<'db> {
        vlie_type_views::kotlin_view::value_type(self.db, self.view, primitive)
    }

    /// The type of what yields no value in this body's language: `void` in
    /// Java and `kotlin.Unit` in Kotlin.
    pub fn unit_type(&self) -> Type<'db> {
        vlie_type_views::kotlin_view::unit_type(self.db, self.view)
    }

    /// Produce a fresh `Error` type constant.
    pub fn error_ty(&self) -> InferTy<'db> {
        InferTy::Resolved(Type::new_error(self.db))
    }

    /// The type the call `call` reads its callee at: `declared` under the
    /// smart casts of `target` in [`Self::callee_facts`].
    pub fn callee_type(
        &self,
        call: ExprId<'db>,
        target: &vlie_inference_flow_facts::NarrowTarget<'db>,
        declared: Type<'db>,
    ) -> Type<'db> {
        let facts = self
            .callee_facts
            .get(&call)
            .copied()
            .unwrap_or_else(|| self.refinements.top());
        self.refinements
            .narrowed_type_in(facts, target, declared, self.db)
    }

    /// Read-only scope for Java nullability enhancement queries.
    pub fn nullability_scope(&self) -> vlie_type_nullability_java::NullabilityScope<'_, 'db> {
        vlie_type_nullability_java::NullabilityScope {
            db: self.db,
            view: self.view,
            file: self.file,
            fim: &self.file_import_map,
        }
    }
}
