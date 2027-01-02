// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Construction, environment lookup, and recording methods on [`InferenceContext`].

use super::fixup::{add_poly_operands, branch_result_expressions, lambda_result_expressions};
use super::*;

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
    /// [`vlie_inference_interface::body_inference_hooks::fn_inferred_return_type`] infers it, recorded as read by this
    /// body.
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

    /// Snapshot the implicit-return reads recorded so far, for test assertions.
    #[cfg(feature = "test-utils")]
    pub fn implicit_returns_read_snapshot(&self) -> FxHashSet<FunctionLoc<'db>> {
        self.implicit_returns_read.borrow().clone()
    }

    /// A context over the body `bwsm`, which
    /// [`vlie_hir_queries::function_body`]`(func)` lowered.
    pub fn new(
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        bwsm: Arc<BodyWithSourceMap<'db>>,
        file_import_map: Arc<FileImportMap<'db>>,
    ) -> Self {
        let view = vlie_declaration_index::ClassViewKey::of_file(db, func.file(db));
        let mut table = InferenceTable::new(view);
        let return_ty = table.fresh_var();
        let expression_count = bwsm.body.exprs.len();
        let safe_call_inner = bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(id, e)| match e {
                vlie_hir_queries::Expr::SafeCall { call, .. } => Some((*call, id)),
                _ => None,
            })
            .collect();
        let call_receivers = bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(_, e)| match e {
                vlie_hir_queries::Expr::Call {
                    receiver: Some(r), ..
                } => Some(*r),
                _ => None,
            })
            .collect();
        let assigned_variables = bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(_, e)| match e {
                vlie_hir_queries::Expr::Assign { target, .. } => Some(*target),
                _ => None,
            })
            .flat_map(|target| {
                // An annotated target, `@Suppress("UNUSED_VALUE") x = 1`, is
                // the target and so is the expression it wraps.
                let mut chain = vec![target];
                let mut current = target;
                while let vlie_hir_queries::Expr::Annotated { expr, .. } = &bwsm.body.exprs[current]
                {
                    chain.push(*expr);
                    current = *expr;
                }
                chain
            })
            .collect();
        let mut call_arguments: FxHashSet<ExprId<'db>> = bwsm
            .body
            .exprs
            .iter()
            .flat_map(|(_, e)| match e {
                vlie_hir_queries::Expr::Call { args, .. }
                | vlie_hir_queries::Expr::New { args, .. }
                | vlie_hir_queries::Expr::NewAnonymous { args, .. } => args.to_vec(),
                _ => Vec::new(),
            })
            .collect();
        let java = file_import_map.language == vlie_core::Language::Java;
        if !java {
            // Kotlin single-index (`a[i]`) and binary convention operators
            // (`a + b`, `a in b`) desugar to calls, so their argument operands
            // enter partial completion alongside `Expr::Call` arguments.
            for (_, expr) in bwsm.body.exprs.iter() {
                if let Some(arg) = crate::utils::convention_argument(expr) {
                    call_arguments.insert(arg);
                }
            }
        }
        let kotlin_resumable_arguments = if java {
            FxHashSet::default()
        } else {
            bwsm.body
                .exprs
                .iter()
                .filter_map(|(_, expr)| match expr {
                    vlie_hir_queries::Expr::Call { args, .. } => Some(args.iter().copied()),
                    _ => None,
                })
                .flatten()
                .collect()
        };
        let mut lambda_results = lambda_result_expressions(&bwsm, !java);
        add_poly_operands(&bwsm.body, !java, &mut call_arguments);
        add_poly_operands(&bwsm.body, !java, &mut lambda_results);
        let kotlin_branch_results = if java {
            FxHashSet::default()
        } else {
            branch_result_expressions(&bwsm.body)
        };
        // Captured-and-reassigned-`var` instability (K17005/K17006) is a
        // Kotlin-only concept (kotlinc's `CAPTURED_VARIABLE` stability
        // reason applies only to a local `var`; Java has no equivalent
        // notion of smart-cast stability). Skip the computation entirely for
        // non-Kotlin bodies so no Kotlin-only diagnostic can surface for
        // them, matching the language gates used throughout `vlie-inference-bodies`.
        let is_kotlin = matches!(
            file_import_map.language,
            vlie_core::Language::Kotlin | vlie_core::Language::KotlinScript
        );
        let captured_mutable_locals = if is_kotlin {
            crate::refinements::compute_captured_mutated_locals(db, func, &bwsm)
        } else {
            crate::refinements::CapturedLocals::default()
        };
        let mut implicit_lambda_labels = FxHashMap::default();
        if is_kotlin {
            // A local function's name labels its own body.
            for (_, stmt) in bwsm.body.stmts.iter() {
                if let vlie_hir_queries::Stmt::Let {
                    pat,
                    initializer: Some(function),
                    ..
                } = stmt
                    && let vlie_hir_queries::Pat::Bind { binding, .. } = bwsm.body.pats[*pat]
                    && bwsm.source_map.is_kotlin_local_function(binding)
                {
                    let name = bwsm.body.bindings[binding].name.clone();
                    implicit_lambda_labels.insert(*function, name);
                }
            }
            implicit_lambda_labels.extend(
                bwsm.body
                    .call_argument_labels()
                    .map(|(lambda, name)| (lambda, name.clone())),
            );
        }
        InferenceContext {
            db,
            file: func.file(db),
            view,
            func,
            bwsm,
            sites: OnceCell::new(),
            receivers: OnceCell::new(),
            case_constants: OnceCell::new(),
            rigid_owners: OnceCell::new(),
            file_import_map,
            table,
            in_progress: InProgressResult::new(),
            refinements: InferenceFlow::with_skeleton(
                db,
                view,
                vlie_hir_queries::flow::flow_skeleton(db, func),
            ),
            return_ty,
            expected_stack: Vec::new(),
            return_targets: Vec::new(),
            yield_targets: Vec::new(),
            deferred_lambdas: Vec::new(),
            targeted_calls: FxHashSet::default(),
            lambda_targets: FxHashMap::default(),
            lambda_value_exits: FxHashMap::default(),
            lambda_inference_sites: FxHashMap::default(),
            functional_targets: FxHashMap::default(),
            serializable_functions: FxHashSet::default(),
            compound_assign_operators: FxHashMap::default(),
            captured_results: FxHashMap::default(),
            condition_writes: FxHashMap::default(),
            ruled_out: FxHashMap::default(),
            ruled_out_locals: FxHashMap::default(),
            operator_resolutions: FxHashMap::default(),
            java_properties: FxHashMap::default(),
            java_property_calls: FxHashSet::default(),
            update_setters: FxHashMap::default(),
            final_bindings: FxHashSet::default(),
            hidden_members: FxHashSet::default(),
            implicit_returns_read: std::cell::RefCell::default(),
            implicit_return_calls: FxHashMap::default(),
            invoked_operators: FxHashMap::default(),
            delegate_operators: FxHashMap::default(),
            delegate_constraints: FxHashMap::default(),
            smart_cast_reads: FxHashSet::default(),
            smart_casts: FxHashSet::default(),
            value_callees: FxHashMap::default(),
            lone_candidate_lambdas: FxHashSet::default(),
            keep_target_captures: false,
            class_facts: FxHashMap::default(),
            class_aliases: FxHashMap::default(),
            initializer_entry: None,
            binding_types: FxHashMap::default(),
            record_component_types: FxHashMap::default(),
            fn_return: ReturnExpectation::Unknown,
            lambda_depth: 0,
            lambda_frames: Vec::new(),
            lambda_return_frames: Vec::new(),
            implicit_lambda_labels,
            safe_call_inner,
            call_receivers,
            assigned_variables,
            call_arguments,
            kotlin_resumable_arguments,
            polymorphic_cast_targets: FxHashMap::default(),
            kotlin_cast_targets: FxHashMap::default(),
            lambda_results,
            kotlin_branch_results,
            postponed_branch_results: FxHashSet::default(),
            captured_mutable_locals,
            enclosing_captures: FxHashMap::default(),
            enclosing_write_values: FxHashMap::default(),
            enclosing_overrides: FxHashMap::default(),
            changed_signatures: None,
            undecided_calls: FxHashSet::default(),
            live_pcla_ancestors: FxHashMap::default(),
            enclosing_has_captures: false,
            assignment_values: FxHashMap::default(),
            stage: InferenceStage::Types,
            pcla: Pcla::new(view, func, expression_count),
            postponed_assignability: FxHashMap::default(),
            lambda_receiver_scopes: FxHashMap::default(),
            implicit_its: FxHashMap::default(),
            enclosing_it: ImplicitParam::Unknown,
            enclosing_it_calls: Box::new([]),
            class_implicit_params: FxHashMap::default(),
            open_calls: FxHashSet::default(),
            in_place_lambdas: FxHashMap::default(),
            in_place_closures: FxHashSet::default(),
            unclassified_closures: FxHashSet::default(),
            loop_lambda_args: FxHashSet::default(),
            inline_loop_lambdas: FxHashSet::default(),
            call_contract_narrowings: FxHashMap::default(),
            callee_facts: FxHashMap::default(),
            property_receivers: FxHashMap::default(),
            postponed_consumed_args: FxHashSet::default(),
            nested_calls: FxHashMap::default(),
            kotlin_nested_no_information: FxHashMap::default(),
            kotlin_callable_refs: FxHashMap::default(),
            kotlin_suspended: FxHashMap::default(),
            kotlin_joined_lambda_results: FxHashMap::default(),
            nested_method_refs: FxHashMap::default(),
            formal_fits: std::cell::RefCell::default(),
            attributed_lambdas: FxHashMap::default(),
            receiver_selections: FxHashMap::default(),
            diamond_selections: FxHashMap::default(),
            unchecked_checked_args: FxHashMap::default(),
            unchecked_reduction_invocations: FxHashSet::default(),
            invocation_lambda_results: FxHashMap::default(),
            propagated_invocations: FxHashSet::default(),
            inferred_invocations: FxHashSet::default(),
            reference_sites: FxHashMap::default(),
            record_lowering_facts: false,
            call_arg_targets: FxHashMap::default(),
            kotlin_invocations: FxHashMap::default(),
            intrinsic_signatures: FxHashMap::default(),
            valid_conversions: FxHashMap::default(),
            operator_targets: FxHashMap::default(),
            sam_conversions: FxHashMap::default(),
            kotlin_reference_sites: FxHashMap::default(),
            smart_cast_declared_types: FxHashMap::default(),
            #[cfg(feature = "test-utils")]
            speculative_rollback_entries: 0,
        }
    }

    /// Whether the package-independent inference check reporting `kind`
    /// runs on the body's file, as `vlie_salsa::check_enabled` decides it
    /// from the configuration and the file's compilation (ADR-0670).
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
        if owner == self.func {
            self.captured_mutable_locals
                .is_unstable(binding, self, read, runs_in_place)
        } else {
            self.enclosing_captures
                .get(&owner)
                .is_some_and(|captures| captures.member_read_unstable(self, binding, read))
        }
    }

    /// The InferTy already recorded for `id` by the non-recursive walk, or the
    /// error type if the expression was not (yet) evaluated. A worklist
    /// continuation reads its children's results through this accessor instead of
    /// recursing into them.
    ///
    /// A Java expression whose value javac capture-converts carries the
    /// capture (ADR-0610): see `Self::captured_value`.
    pub fn expr_ty(&self, id: ExprId<'db>) -> InferTy<'db> {
        match self.captured_value(id, self.recorded_ty(id)) {
            InferTy::Resolved(ty) => InferTy::Resolved(self.pcla.substitute_fixed(self.db, ty)),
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
            InferTy::Resolved(t) if self.captures_java_values() => {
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
    pub(super) fn captured_value(&self, id: ExprId<'db>, ty: InferTy<'db>) -> InferTy<'db> {
        let InferTy::Resolved(t) = ty else {
            return ty;
        };
        if !self.captures_java_values()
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
            || self.assigned_variables.contains(&id)
        {
            return InferTy::Resolved(t);
        }
        InferTy::Resolved(crate::utils::capture_at_expression(self, id, t))
    }

    /// Whether `id` is the target of an assignment, the left operand of an
    /// `=`, which writes the variable without reading it.
    pub fn is_assignment_target(&self, id: ExprId<'db>) -> bool {
        self.assigned_variables.contains(&id)
    }

    /// Whether this body's expression values carry their captures: a Java
    /// body.
    pub(super) fn captures_java_values(&self) -> bool {
        matches!(self.file_import_map.language, vlie_core::Language::Java)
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

    /// Resolve an `ExprId` to its source `TextRange` via the body source map.
    /// Returns `TextRange::default()` when no CST pointer exists (synthetic
    /// or lowering-internal expressions). Several call sites deliberately read
    /// this emptiness as an "is this expression synthetic" signal (e.g.
    /// `is_synthetic_iterator_call`) — do not change this fallback to a
    /// non-empty range, or that detection breaks. Diagnostics about a
    /// synthetic expression must use [`Self::expr_diagnostic_range`] instead.
    pub fn expr_range(&self, expr: ExprId<'db>) -> rowan::TextRange {
        self.bwsm.source_map.expr_range_in_body(expr)
    }

    /// Whether the source of `outer` holds the source of `inner`. The access
    /// inside a safe call stands where the safe call around it does. Other
    /// lowered invocations stand at their source origin, such as a loop's
    /// iterable. An expression with no source origin belongs to no range.
    pub fn encloses(&self, outer: ExprId<'db>, inner: ExprId<'db>) -> bool {
        let written = |expr| {
            let expr = self.safe_call_inner.get(&expr).copied().unwrap_or(expr);
            let range = self.expr_range(expr);
            if range.is_empty() {
                self.expr_diagnostic_range(expr)
            } else {
                range
            }
        };
        let inner = written(inner);
        !inner.is_empty() && written(outer).contains_range(inner)
    }

    /// Where `expr` starts within its declaring body, the position a type
    /// it writes is read at, so a local class is in scope there only from
    /// its declaration to the end of its block (JLS 6.3). `None` for a
    /// synthetic expression, which stands nowhere in the source.
    pub fn expr_position(&self, expr: ExprId<'db>) -> Option<rowan::TextSize> {
        let range = self.expr_range(expr);
        (!range.is_empty()).then_some(range.start())
    }

    /// Where `stmt` starts within its declaring body, as
    /// [`Self::expr_position`] reads an expression's.
    pub fn stmt_position(&self, stmt: vlie_hir_queries::StmtId<'db>) -> Option<rowan::TextSize> {
        self.bwsm
            .source_map
            .stmt_source(stmt)
            .and_then(Option::as_ref)
            .map(|ptr| ptr.range_in_body())
            .filter(|range| !range.is_empty())
            .map(|range| range.start())
    }

    /// Where `pat` starts within its declaring body, as
    /// [`Self::expr_position`] reads an expression's.
    pub fn pat_position(&self, pat: vlie_hir_queries::PatId<'db>) -> Option<rowan::TextSize> {
        let range = self.pat_range(pat);
        (!range.is_empty()).then_some(range.start())
    }

    /// The selection of the member a Java call or field access `expr` names:
    /// the `.` before the member's name through the name, where javac reports
    /// a diagnostic about the selected member (ADR-0531), with any explicit
    /// type arguments between them. A name with no `.` before it, as in an
    /// unqualified call, is its own range.
    pub fn member_selection_range(&self, expr: ExprId<'db>) -> Option<rowan::TextRange> {
        let name = *self.bwsm.source_map.member_name_in_body(&expr)?;
        Some(
            self.java_sites()
                .member_selection_in_body(&expr)
                .copied()
                .unwrap_or(name),
        )
    }

    /// The name the Kotlin call or access `expr` selects, where kotlinc
    /// reports a diagnostic about the selected declaration, or the range of
    /// any other expression.
    pub fn selected_name_range(&self, expr: ExprId<'db>) -> rowan::TextRange {
        self.bwsm
            .source_map
            .member_name_in_body(&expr)
            .copied()
            .unwrap_or_else(|| self.expr_diagnostic_range(expr))
    }

    /// Where a diagnostic about access to the declaration `expr` uses is
    /// reported: the whole expression in Java and the name it selects in
    /// Kotlin.
    pub fn access_range(&self, expr: ExprId<'db>) -> rowan::TextRange {
        if self.file_import_map.language.is_kotlin() {
            self.selected_name_range(expr)
        } else {
            self.expr_diagnostic_range(expr)
        }
    }

    /// The syntax sites of the body, recorded on first use by
    /// [`vlie_hir_queries::body_sites`].
    pub fn sites(&self) -> &Arc<vlie_hir_queries::BodySites<'db>> {
        self.sites
            .get_or_init(|| vlie_hir_queries::body_sites(self.db, self.func))
    }

    /// Whether another expression of the body names a member of `id`, a
    /// field, a method or a method reference, where a type name may stand.
    pub fn is_receiver(&self, id: ExprId<'db>) -> bool {
        self.receivers
            .get_or_init(|| {
                self.bwsm
                    .body
                    .exprs
                    .iter()
                    .filter_map(|(_, expr)| match expr {
                        vlie_hir_queries::Expr::FieldAccess { receiver, .. } => Some(*receiver),
                        vlie_hir_queries::Expr::Call { receiver, .. }
                        | vlie_hir_queries::Expr::MethodRef { receiver, .. } => *receiver,
                        _ => None,
                    })
                    .collect()
            })
            .contains(&id)
    }

    /// Whether `id` is a constant of a `case` label, which names an enum
    /// constant or stands where a pattern may.
    pub fn is_case_constant(&self, id: ExprId<'db>) -> bool {
        self.case_constants
            .get_or_init(|| {
                self.bwsm
                    .body
                    .pats
                    .iter()
                    .filter_map(|(_, pat)| match pat {
                        vlie_hir_queries::Pat::Literal(constant) => Some(*constant),
                        _ => None,
                    })
                    .collect()
            })
            .contains(&id)
    }

    /// The Java syntax the body's diagnostics read.
    pub fn java_sites(&self) -> &vlie_hir_queries::JavaSites<'db> {
        self.sites().java()
    }

    /// The Kotlin syntax the body's name classification reads.
    pub fn kotlin_sites(&self) -> &vlie_hir_queries::KotlinSites<'db> {
        self.sites().kotlin()
    }

    /// A class instance creation `expr`, `outer.new T(args)` or `new T(args)`,
    /// from its start through its argument list, an anonymous class's body
    /// left out, where javac reports an error about the creation (ADR-0531).
    pub fn creation_range(&self, expr: ExprId<'db>) -> rowan::TextRange {
        let whole = self.expr_diagnostic_range(expr);
        let end = self
            .java_sites()
            .creation(&expr)
            .and_then(|c| {
                c.arguments_end_in_body()
                    .or_else(|| c.class_type.map(|t| t.range_in_body().end()))
            })
            .filter(|&end| whole.start() <= end)
            .unwrap_or(whole.end());
        rowan::TextRange::new(whole.start(), end)
    }

    /// A Java invocation `call`, from its method's selection, the `.` before
    /// a qualified call's name or an unqualified call's name, through its
    /// argument list, where javac reports an error about applying the method
    /// (ADR-0531); a call with no recorded name, such as a creation, is its
    /// whole expression.
    pub fn invocation_range(&self, call: ExprId<'db>) -> rowan::TextRange {
        let whole = self.expr_diagnostic_range(call);
        match self.member_selection_range(call) {
            Some(selection) if whole.contains_range(selection) => {
                rowan::TextRange::new(selection.start(), whole.end())
            }
            _ => whole,
        }
    }

    /// The head of the Java class instance creation `creation`, from its
    /// `new` through its argument list, where javac reports an error about
    /// the creation's constructor at the `new` (the `pos` of its tree);
    /// a qualified creation's outer instance and an anonymous class's body
    /// are left out. A creation with no such tokens is its whole expression.
    pub fn creation_head_range(&self, creation: ExprId<'db>) -> rowan::TextRange {
        self.java_sites()
            .creation(&creation)
            .and_then(|c| {
                let keyword = c.new_keyword_in_body()?;
                let end = c
                    .arguments_end_in_body()
                    .filter(|&end| keyword.start() <= end)
                    .unwrap_or(keyword.end());
                Some(rowan::TextRange::new(keyword.start(), end))
            })
            .unwrap_or_else(|| self.expr_diagnostic_range(creation))
    }

    /// The header of the Java local variable `pat` names, from its first
    /// modifier or its `var` through its name, where javac reports an error
    /// about the declaration at the name (ADR-0531). A name no such
    /// declaration encloses is its own range.
    pub fn local_header_range(&self, pat: vlie_hir_queries::PatId<'db>) -> rowan::TextRange {
        let name = self.pat_range(pat);
        self.java_sites()
            .local_header_start_in_body(&pat)
            .filter(|&&start| start <= name.end())
            .map_or(name, |&start| rowan::TextRange::new(start, name.end()))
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

    /// The range to report a diagnostic against `expr` at
    /// ([`vlie_hir_queries::BodySourceMap::expr_diagnostic_range_in_body`]).
    pub fn expr_diagnostic_range(&self, expr: ExprId<'db>) -> rowan::TextRange {
        self.bwsm
            .source_map
            .expr_diagnostic_range_in_body(&self.bwsm.body, expr)
    }

    /// Resolve a `PatId` to its source `TextRange` via the body source map.
    /// Returns `TextRange::default()` when no CST pointer exists.
    pub fn pat_range(&self, pat: vlie_hir_queries::PatId<'db>) -> rowan::TextRange {
        self.bwsm.source_map.pat_range_in_body(pat)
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
