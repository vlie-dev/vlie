// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use la_arena::Arena;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use text_size::TextRange;
use vlie_parse_queries::SyntaxNode;

use crate::scopes::{BodyScopes, PatternIntroduction, ScopeData, ScopeKind};
use crate::source_map::{ConventionSite, ConventionSiteKind, CstPtr};
use crate::{
    AnonMethodInfo, AnonymousClassInfo, Binding, BindingId, Body, BodySourceMap, BodyWithSourceMap,
    Expr, ExprId, FunctionLoc, Label, LabelId, LocalClassInfo, Pat, PatId, Stmt, StmtId, TypeRef,
    UnaryOp,
};

/// Mutable lowering state threaded through the entire CST walk.
pub struct LoweringCtx<'db> {
    pub db: &'db dyn vlie_salsa::Db,
    pub exprs: Arena<Expr<'db>>,
    pub pats: Arena<Pat<'db>>,
    pub stmts: Arena<Stmt<'db>>,
    pub bindings: Arena<Binding<'db>>,
    pub labels: Arena<Label>,
    pub source_map: BodySourceMap<'db>,
    /// Named label stack: (name, LabelId). Pushed when entering a labeled statement.
    pub named_labels: Vec<(SmolStr, LabelId)>,
    /// Label of an enclosing Java `LABELED_STMT` or Kotlin `label@` expression
    /// whose inner statement is about to be lowered, for the loop desugarings
    /// and a Kotlin function literal to claim.
    ///
    /// `label: while (…) …` puts the label on the *loop*: JLS §14.15 makes
    /// `break label` exit that loop, and §14.16 makes `continue label`
    /// continue it. The loop desugarings dropped it (`Expr::Loop { label:
    /// None }`), so the CFG builder's `break_frame` could not find the loop by
    /// name and sent every labeled `break` to the function exit — a `Goto`
    /// there reads as the body completing normally, so a value method whose
    /// only fall-through was a labeled `break` reported a false
    /// `MissingReturnStatement` (pmd's JavaCC-generated
    /// `label_64: while (true) { … break label_64; … }`).
    pub pending_label: Option<LabelId>,
    /// The function being lowered, which owns its anonymous classes'
    /// `DeclOrigin::Anonymous` identities.
    pub func: FunctionLoc<'db>,
    /// One entry per anonymous class encountered so far, in document order.
    /// Index into this vec is the `anon_index` stored in each entry's `TypeId`.
    pub anonymous_classes: Vec<AnonymousClassInfo>,
    /// Named local class declarations encountered inside the function body, in document order.
    pub local_classes: Vec<LocalClassInfo>,
    /// See [`BodyScopes::local_class_scopes`].
    local_class_scopes: Vec<la_arena::Idx<ScopeData<'db>>>,
    /// `ExprId`s of `ForUpdate` statement-expressions lowered so far, in document
    /// order. See `Body::for_update_exprs`.
    pub for_update_exprs: Vec<ExprId<'db>>,
    /// Synthetic loop-condition tests, in lowering order. See
    /// `Body::loop_condition_tests`.
    pub loop_condition_tests: Vec<ExprId<'db>>,
    /// Java expression statements' expressions lowered so far. See
    /// `Body::statement_exprs`.
    pub statement_exprs: Vec<ExprId<'db>>,
    /// Integer literal expressions whose source text overflowed. See
    /// `Body::overflowing_literals`.
    pub overflowing_literals: Vec<ExprId<'db>>,
    /// See `Body::context_params`.
    pub context_params: Box<[(PatId<'db>, TypeRef)]>,
    /// See `Body::param_defaults`.
    pub param_defaults: Vec<(PatId<'db>, ExprId<'db>)>,
    /// See `Body::annotation_values`.
    pub annotation_values: Vec<ExprId<'db>>,
    /// See `Body::properties`.
    pub properties: Vec<BindingId<'db>>,
    /// See `Body::constructor_properties`.
    pub constructor_properties: Vec<BindingId<'db>>,
    /// See `Body::lateinit_locals`.
    pub lateinit_locals: Vec<BindingId<'db>>,
    /// See `Body::initialized_class`.
    pub initialized_class: Option<SmolStr>,
    /// See `Body::backing_field`.
    pub backing_field: Option<BindingId<'db>>,
    /// See `Body::constructor_delegations`.
    pub constructor_delegations: Vec<(ExprId<'db>, TypeRef)>,
    /// Whether the property about to be lowered is a member of the class
    /// whose body this is, which its own scope declares.
    pub declares_members: bool,
    /// See `Body::local_declarations`.
    pub local_declarations: la_arena::ArenaMap<BindingId<'db>, StmtId<'db>>,
    /// The blank `final` fields a field-initialization body tracks as
    /// bindings, by name, so `this.x` lowers to the field's binding there.
    /// Empty for every other body.
    pub this_fields: FxHashMap<SmolStr, BindingId<'db>>,
    /// What each Java `if`, loop or labeled statement lowered so far
    /// introduces into the rest of its block (JLS 6.3.2), keyed by the
    /// statement's expression, for the enclosing block to open a scope with.
    pub statement_introductions: FxHashMap<ExprId<'db>, Vec<Introduced<'db>>>,
    // ── Scope tracking ────────────────────────────────────────────────────────
    scopes: Arena<ScopeData<'db>>,
    scope_stack: Vec<la_arena::Idx<ScopeData<'db>>>,
    pub expr_scopes: FxHashMap<ExprId<'db>, la_arena::Idx<ScopeData<'db>>>,
    pub stmt_scopes: FxHashMap<StmtId<'db>, la_arena::Idx<ScopeData<'db>>>,
}

/// Pattern variables a Java statement introduces into the rest of its block,
/// and the rule that decides whether it does (JLS 6.3.2).
#[derive(Clone, Debug)]
pub struct Introduced<'db> {
    pub bindings: smallvec::SmallVec<[BindingId<'db>; 4]>,
    pub introduction: PatternIntroduction<'db>,
}

impl<'db> LoweringCtx<'db> {
    pub fn new(db: &'db dyn vlie_salsa::Db, func: FunctionLoc<'db>) -> Self {
        // Push the root Function scope up-front so scope_stack is never empty.
        let mut scopes: Arena<ScopeData<'db>> = Arena::new();
        let root = scopes.alloc(ScopeData {
            parent: None,
            kind: ScopeKind::Function,
            bindings: smallvec::SmallVec::new(),
            introduced_by: None,
            declaration_continuation: false,
        });
        Self {
            db,
            exprs: Arena::new(),
            pats: Arena::new(),
            stmts: Arena::new(),
            bindings: Arena::new(),
            labels: Arena::new(),
            source_map: BodySourceMap::default(),
            named_labels: Vec::new(),
            pending_label: None,
            func,
            anonymous_classes: Vec::new(),
            local_classes: Vec::new(),
            local_class_scopes: Vec::new(),
            for_update_exprs: Vec::new(),
            loop_condition_tests: Vec::new(),
            statement_exprs: Vec::new(),
            overflowing_literals: Vec::new(),
            context_params: Box::default(),
            param_defaults: Vec::new(),
            annotation_values: Vec::new(),
            properties: Vec::new(),
            constructor_properties: Vec::new(),
            lateinit_locals: Vec::new(),
            initialized_class: None,
            backing_field: None,
            constructor_delegations: Vec::new(),
            declares_members: false,
            local_declarations: la_arena::ArenaMap::default(),
            this_fields: FxHashMap::default(),
            statement_introductions: FxHashMap::default(),
            scopes,
            scope_stack: vec![root],
            expr_scopes: FxHashMap::default(),
            stmt_scopes: FxHashMap::default(),
        }
    }

    /// Push a new child scope of the given kind and return its index.
    pub fn push_scope(&mut self, kind: ScopeKind) -> la_arena::Idx<ScopeData<'db>> {
        let parent = self.scope_stack.last().copied();
        let idx = self.scopes.alloc(ScopeData {
            parent,
            kind,
            bindings: smallvec::SmallVec::new(),
            introduced_by: None,
            declaration_continuation: false,
        });
        self.scope_stack.push(idx);
        idx
    }

    /// Publish a Kotlin local declaration without starting a new lexical block.
    pub fn push_kotlin_declaration_scope(&mut self) {
        let scope = self.push_scope(ScopeKind::Block);
        self.scopes[scope].declaration_continuation = true;
    }

    /// Push a `Pattern` scope holding `bindings`, already declared
    /// elsewhere, when there are any, and answer whether it pushed one.
    pub fn push_pattern_scope(&mut self, bindings: &[BindingId<'db>]) -> bool {
        if bindings.is_empty() {
            return false;
        }
        let idx = self.push_scope(ScopeKind::Pattern);
        self.scopes[idx].bindings.extend(bindings.iter().copied());
        true
    }

    /// Push the `Pattern` scope a statement's introduction opens for the
    /// rest of its block (JLS 6.3.2).
    pub fn push_introduced_scope(&mut self, introduced: Introduced<'db>) {
        let idx = self.push_scope(ScopeKind::Pattern);
        let scope = &mut self.scopes[idx];
        scope.bindings = introduced.bindings;
        scope.introduced_by = Some(introduced.introduction);
    }

    /// Pop a scope [`Self::push_pattern_scope`] pushed.
    pub fn pop_pattern_scope(&mut self, pushed: bool) {
        if pushed {
            self.pop_scope();
        }
    }

    /// Push a `Declaration` scope holding `bindings`, already declared in a
    /// scope that has closed, so the code lowered in it sees them again.
    pub fn push_declaration_scope_holding(&mut self, bindings: &[BindingId<'db>]) {
        let idx = self.push_scope(ScopeKind::Declaration);
        self.scopes[idx].bindings.extend(bindings.iter().copied());
    }

    /// Moves each scope in `scopes`, at the level just inside `outer`, under
    /// the current scope, so the names the current scope sees are in scope
    /// where those scopes' bindings are declared. A switch's case labels are
    /// lowered before its groups' statements, and a later label is in the
    /// scope of an earlier group's locals (JLS 6.3).
    pub fn nest_under_current(
        &mut self,
        scopes: &[la_arena::Idx<ScopeData<'db>>],
        outer: la_arena::Idx<ScopeData<'db>>,
    ) {
        let current = self.current_scope();
        for &(mut idx) in scopes {
            while let Some(parent) = self.scopes[idx].parent {
                if parent == outer {
                    if idx != current {
                        self.scopes[idx].parent = Some(current);
                    }
                    break;
                }
                idx = parent;
            }
        }
    }

    /// Current nesting depth of the lexical scope stack (always at least 1).
    pub fn scope_depth(&self) -> usize {
        self.scope_stack.len()
    }

    /// Pop the current scope. Panics in debug builds if the stack would go empty.
    pub fn pop_scope(&mut self) {
        debug_assert!(
            self.scope_stack.len() > 1,
            "cannot pop the root Function scope"
        );
        if self.scope_stack.len() > 1 {
            self.scope_stack.pop();
        }
        // Never pop the root Function scope.
    }

    pub fn scope_bindings(
        &self,
        idx: la_arena::Idx<ScopeData<'db>>,
    ) -> smallvec::SmallVec<[BindingId<'db>; 4]> {
        self.scopes[idx].bindings.clone()
    }

    pub fn scope_bindings_len(&self, idx: la_arena::Idx<ScopeData<'db>>) -> usize {
        self.scopes[idx].bindings.len()
    }

    pub fn scope_bindings_since(
        &self,
        idx: la_arena::Idx<ScopeData<'db>>,
        before: usize,
    ) -> smallvec::SmallVec<[BindingId<'db>; 4]> {
        self.scopes[idx].bindings[before..]
            .iter()
            .copied()
            .collect()
    }

    fn current_scope(&self) -> la_arena::Idx<ScopeData<'db>> {
        // scope_stack is never empty (root pushed in new()).
        *self.scope_stack.last().expect("scope_stack is never empty")
    }

    /// Record the enclosing scope for the given expression id.
    fn record_expr_scope(&mut self, id: ExprId<'db>) {
        let scope = self.current_scope();
        self.expr_scopes.insert(id, scope);
    }

    /// Record the enclosing scope for the given statement id.
    fn record_stmt_scope(&mut self, id: StmtId<'db>) {
        let scope = self.current_scope();
        self.stmt_scopes.insert(id, scope);
    }

    /// Add a binding to the current scope.
    fn add_binding_to_scope(&mut self, id: BindingId<'db>) {
        let scope = self.current_scope();
        self.scopes[scope].bindings.push(id);
    }

    /// The lowered body, whose parameters are `params` and whose root is
    /// `body_expr`, with its source map and its scopes, indexed by the names
    /// of the bindings lowered.
    pub fn finish(
        self,
        params: Box<[PatId<'db>]>,
        body_expr: Option<ExprId<'db>>,
    ) -> BodyWithSourceMap<'db> {
        let mut scopes = BodyScopes::new(
            self.scopes,
            self.expr_scopes,
            self.stmt_scopes,
            self.scope_stack[0],
            &self.bindings,
        );
        scopes.local_class_scopes = self.local_class_scopes.into_boxed_slice();
        scopes.local_functions = self
            .bindings
            .iter()
            .map(|(binding, _)| binding)
            .filter(|&binding| self.source_map.is_kotlin_local_function(binding))
            .collect();
        let name_of = |b: BindingId<'db>| self.bindings[b].name.as_str();
        let mut properties = self.properties;
        properties.sort_unstable_by(|&a, &b| (name_of(a), a).cmp(&(name_of(b), b)));
        BodyWithSourceMap {
            body: Body {
                exprs: self.exprs,
                pats: self.pats,
                stmts: self.stmts,
                bindings: self.bindings,
                labels: self.labels,
                params,
                context_params: self.context_params,
                param_defaults: self.param_defaults.into_boxed_slice(),
                annotation_values: self.annotation_values.into_boxed_slice(),
                properties: properties.into_boxed_slice(),
                constructor_properties: self.constructor_properties.into_boxed_slice(),
                lateinit_locals: self.lateinit_locals.into_boxed_slice(),
                initialized_class: self.initialized_class,
                backing_field: self.backing_field,
                constructor_delegations: self.constructor_delegations.into_boxed_slice(),
                body_expr,
                anonymous_classes: self.anonymous_classes.into_boxed_slice(),
                local_classes: self.local_classes.into_boxed_slice(),
                for_update_exprs: self.for_update_exprs.into(),
                loop_condition_tests: self.loop_condition_tests.into(),
                statement_exprs: self.statement_exprs.into(),
                overflowing_literals: self.overflowing_literals.into(),
                local_declarations: self.local_declarations,
            },
            source_map: self.source_map,
            scopes,
        }
    }

    /// Record possible captures in syntax without a corresponding body graph:
    /// every identifier, and every name a Kotlin `$name` template reference
    /// reads.
    pub fn record_unlowered_capture_names(&mut self, node: &SyntaxNode) {
        use vlie_parse_queries::lexer::kotlin_literal::kotlin_string_ref_name;
        use vlie_syntax_kind::SyntaxKind;

        let names = node
            .descendants_with_tokens()
            .filter_map(|element| element.into_token())
            .filter_map(|token| match token.kind() {
                SyntaxKind::IDENT => Some(SmolStr::new(vlie_parse_queries::identifier_name(
                    token.text(),
                ))),
                SyntaxKind::STRING_REF => Some(SmolStr::new(kotlin_string_ref_name(token.text()))),
                _ => None,
            });
        self.source_map.unlowered_capture_names.extend(names);
    }

    /// Allocate a unique `TypeId` for an anonymous class / object-literal
    /// expression and record its declaration site. See `DeclOrigin::Anonymous`
    /// and `project/specs/SPC-0610-hir-and-lowering.md` § Anonymous and local classes.
    pub fn alloc_anonymous_class(
        &mut self,
        base_type: TypeRef,
        other_supertypes: Box<[TypeRef]>,
        diamond: bool,
        node: &SyntaxNode,
        methods: Box<[AnonMethodInfo]>,
        bodies: crate::InnerBodies,
    ) -> vlie_salsa::TypeId<'db> {
        let anon_index = self.anonymous_classes.len() as u32;
        let declaration_site = Some(CstPtr::new(node.text_range(), node.kind()));
        self.anonymous_classes.push(AnonymousClassInfo {
            base_type,
            other_supertypes,
            diamond,
            qualified: false,
            declaration_site,
            methods,
            bodies,
        });
        crate::anonymous_class_type_id(self.db, self.func, anon_index)
    }

    /// Record the class `info` the current scope declares, or a member type
    /// of one, and return its index.
    pub fn alloc_local_class(&mut self, info: LocalClassInfo) -> u32 {
        let index = self.local_classes.len() as u32;
        self.local_classes.push(info);
        let scope = self.current_scope();
        self.local_class_scopes.push(scope);
        index
    }

    pub fn alloc_expr(&mut self, expr: Expr<'db>, ptr: Option<CstPtr>) -> ExprId<'db> {
        let id = self.exprs.alloc(expr);
        self.source_map.expr_map_back.insert(id, ptr.clone());
        if let Some(p) = ptr {
            self.source_map.expr_map.insert(p, id);
        }
        self.record_expr_scope(id);
        id
    }

    /// Record that the source at `range` calls a Kotlin convention function
    /// through `expr` without writing the function's name.
    pub fn record_convention_site(
        &mut self,
        expr: ExprId<'db>,
        range: rowan::TextRange,
        kind: ConventionSiteKind,
    ) {
        self.source_map
            .convention_sites
            .push(ConventionSite { expr, range, kind });
    }

    /// A synthetic expression lowering adds for source text another
    /// expression owns: a diagnostic on it reports at `node`, which keeps
    /// naming that other expression (see `BodySourceMap::report_sites`).
    pub fn alloc_expr_reported_at(&mut self, expr: Expr<'db>, node: &SyntaxNode) -> ExprId<'db> {
        let id = self.alloc_expr(expr, None);
        self.source_map
            .report_sites
            .insert(id, CstPtr::new(node.text_range(), node.kind()));
        id
    }

    pub fn alloc_expr_with_ptr(&mut self, expr: Expr<'db>, node: &SyntaxNode) -> ExprId<'db> {
        let ptr = CstPtr::new(node.text_range(), node.kind());
        self.alloc_expr(expr, Some(ptr))
    }

    /// An `Expr::Missing` standing in for a child `node` has none: it is
    /// recorded at `node` in `expr_map_back` only. The forward `expr_map`
    /// entry of `node` stays with whatever expression owns that node, or with
    /// none, so position lookups (completion scope, hover) never land on a
    /// stand-in.
    pub fn absent_expr(&mut self, node: &SyntaxNode) -> ExprId<'db> {
        let id = self.exprs.alloc(Expr::Missing);
        self.source_map
            .expr_map_back
            .insert(id, Some(CstPtr::new(node.text_range(), node.kind())));
        self.record_expr_scope(id);
        id
    }

    /// The pattern counterpart of [`Self::absent_expr`].
    pub fn absent_pat(&mut self, node: &SyntaxNode) -> PatId<'db> {
        let id = self.pats.alloc(Pat::Missing);
        self.source_map
            .pat_map_back
            .insert(id, Some(CstPtr::new(node.text_range(), node.kind())));
        id
    }

    pub fn alloc_pat(&mut self, pat: Pat<'db>, ptr: Option<CstPtr>) -> PatId<'db> {
        let id = self.pats.alloc(pat);
        self.source_map.pat_map_back.insert(id, ptr.clone());
        if let Some(p) = ptr {
            self.source_map.pat_map.insert(p, id);
        }
        id
    }

    pub fn alloc_pat_with_ptr(&mut self, pat: Pat<'db>, node: &SyntaxNode) -> PatId<'db> {
        let ptr = CstPtr::new(node.text_range(), node.kind());
        self.alloc_pat(pat, Some(ptr))
    }

    pub fn alloc_stmt(&mut self, stmt: Stmt<'db>, ptr: Option<CstPtr>) -> StmtId<'db> {
        let declared = match &stmt {
            Stmt::Let { pat, .. } => match &self.pats[*pat] {
                Pat::Bind { binding, .. } => Some(*binding),
                _ => None,
            },
            Stmt::Expr(_) => None,
        };
        let id = self.stmts.alloc(stmt);
        if let Some(binding) = declared {
            self.local_declarations.insert(binding, id);
        }
        self.source_map.stmt_map_back.insert(id, ptr.clone());
        if let Some(p) = ptr {
            self.source_map.stmt_map.insert(p, id);
        }
        self.record_stmt_scope(id);
        id
    }

    pub fn alloc_stmt_with_ptr(&mut self, stmt: Stmt<'db>, node: &SyntaxNode) -> StmtId<'db> {
        let ptr = CstPtr::new(node.text_range(), node.kind());
        self.alloc_stmt(stmt, Some(ptr))
    }

    /// Allocates `binding`, declared by the node `ptr` designates and named
    /// by the identifier at `name`; a synthetic binding has neither.
    pub fn alloc_binding(
        &mut self,
        binding: Binding<'db>,
        ptr: Option<CstPtr>,
        name: Option<TextRange>,
    ) -> BindingId<'db> {
        let id = self.alloc_binding_source(binding, ptr, name);
        self.add_binding_to_scope(id);
        id
    }

    fn alloc_binding_source(
        &mut self,
        binding: Binding<'db>,
        ptr: Option<CstPtr>,
        name: Option<TextRange>,
    ) -> BindingId<'db> {
        let id = self.bindings.alloc(binding);
        self.source_map.binding_map_back.insert(id, ptr.clone());
        if let Some(name) = name {
            self.source_map.binding_names.insert(id, name);
        }
        if let Some(p) = ptr {
            self.source_map.binding_map.insert(p, id);
        }
        id
    }

    /// Allocate a binding a desugaring introduces, such as a `for` loop's
    /// iterator. It has no source and no name lookup finds it, so a source
    /// identifier spelling the same name never resolves to it: only the
    /// desugaring's own [`Expr::LocalRef`] expressions use it.
    pub fn alloc_synthetic_binding(&mut self, binding: Binding<'db>) -> BindingId<'db> {
        self.alloc_binding_source(binding, None, None)
    }

    /// Allocate an unnamed binding for written syntax, such as a
    /// destructuring lambda's parameter. It retains its declaration
    /// pointer, but its synthetic name is absent from lexical lookup.
    pub fn alloc_synthetic_binding_with_ptr(
        &mut self,
        binding: Binding<'db>,
        ptr: CstPtr,
    ) -> BindingId<'db> {
        self.alloc_binding_source(binding, Some(ptr), None)
    }

    /// `let $name = initializer;` with a synthetic binding, for a value
    /// several expressions of a desugaring read.
    pub fn alloc_synthetic_let(
        &mut self,
        name: &'static str,
        initializer: ExprId<'db>,
    ) -> (BindingId<'db>, StmtId<'db>) {
        let binding = self.alloc_synthetic_binding(Binding {
            name: SmolStr::new_static(name),
            is_mutable: false,
            annotations: Box::new([]),
        });
        let pat = self.alloc_pat(
            Pat::Bind {
                binding,
                subpat: None,
            },
            None,
        );
        let stmt = self.alloc_stmt(
            Stmt::Let {
                pat,
                type_ref: None,
                initializer: Some(initializer),
                delegate: None,
                is_mutable: false,
            },
            None,
        );
        (binding, stmt)
    }

    /// The loop's own exit test `if (!cond) break`, recorded in
    /// `Body::loop_condition_tests`.
    pub fn break_unless(&mut self, cond: ExprId<'db>) -> ExprId<'db> {
        let break_expr = self.alloc_expr(
            Expr::Break {
                label: None,
                value: None,
            },
            None,
        );
        let not_cond = self.alloc_expr(
            Expr::UnaryOp {
                expr: cond,
                op: UnaryOp::Not,
            },
            None,
        );
        let if_break = self.alloc_expr(
            Expr::If {
                condition: not_cond,
                then_branch: break_expr,
                else_branch: None,
            },
            None,
        );
        self.loop_condition_tests.push(if_break);
        if_break
    }

    pub fn alloc_label(&mut self, name: SmolStr) -> LabelId {
        self.labels.alloc(Label { name })
    }

    /// Resolve a label name to its LabelId (innermost match wins).
    pub fn resolve_label(&self, name: &str) -> Option<LabelId> {
        self.named_labels
            .iter()
            .rev()
            .find(|(n, _)| n.as_str() == name)
            .map(|(_, id)| *id)
    }
}
