// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! HIR source map for bidirectional CST <-> HIR mapping.

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use text_size::{TextRange, TextSize};
use vlie_diagnostics::Diagnostic;
use vlie_item_tree::Annotation;
use vlie_syntax_kind::SyntaxKind;

use crate::{BindingId, ExprId, PatId, StmtId};

// Coordinates stored in a body are relative to its declaring syntax.
pub fn to_file_range(range: TextRange, body_base: TextSize) -> TextRange {
    range + body_base
}

pub fn to_file_offset(offset: TextSize, body_base: TextSize) -> TextSize {
    offset + body_base
}

/// The position within a body of a range in its file.
pub fn range_in_body(range: TextRange, body_base: TextSize) -> Option<TextRange> {
    (range.start() >= body_base).then(|| range - body_base)
}

/// Materialize a body diagnostic in the file of the body. Related locations
/// already have their own file anchors.
pub fn diagnostic_at(mut diagnostic: Diagnostic, body_base: TextSize) -> Diagnostic {
    diagnostic.range = to_file_range(diagnostic.range, body_base);
    if let Some(context) = diagnostic.context.as_mut() {
        context.reported_at = context.reported_at.map(|at| to_file_offset(at, body_base));
        context.suppression_at = context
            .suppression_at
            .map(|at| to_file_offset(at, body_base));
        context.checked_at = context.checked_at.map(|at| to_file_offset(at, body_base));
        if let Some(replacement) = context.replacement.as_mut() {
            replacement.range = to_file_range(replacement.range, body_base);
        }
    }
    diagnostic
}

/// Source that calls a Kotlin convention function without writing its name:
/// the `by` of a delegated property, the iterable of a `for` loop, the entry
/// of a destructuring declaration, or the callee of a call of a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConventionSite<'db> {
    /// The expression inference resolves to the function.
    pub expr: ExprId<'db>,
    /// The source that calls it.
    pub range: TextRange,
    /// Which of the functions inference records for [`Self::expr`] the
    /// source stands for.
    pub kind: ConventionSiteKind,
}

impl ConventionSite<'_> {
    /// The convention source relative to its owning body.
    pub fn range_in_body(&self) -> TextRange {
        self.range
    }

    /// The range of this convention site in the current file.
    pub fn file_range(&self, body_base: TextSize) -> TextRange {
        to_file_range(self.range, body_base)
    }
}

/// A positional `_` in a Kotlin destructuring declaration. Its type can be
/// observed even though the declaration evaluates no component function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgnoredComponentSite<'db> {
    /// The already evaluated destructured value in this lexical scope.
    pub receiver: ExprId<'db>,
    /// The component function that would give this position's type.
    pub name: SmolStr,
    pub range: TextRange,
}

impl IgnoredComponentSite<'_> {
    /// The written underscore in the current file.
    pub fn file_range(&self, body_base: TextSize) -> TextRange {
        to_file_range(self.range, body_base)
    }
}

/// Which of the functions its expression calls a [`ConventionSite`] stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConventionSiteKind {
    /// The delegate accessor operators of a delegate expression.
    Delegate,
    /// The `invoke` of a call whose callee name is a value's.
    ValueCall,
    /// The function of a call source writes no name for, which lowering
    /// names.
    Unnamed,
}

/// Owned identity of a source node in a lowered body.
#[derive(Debug, Clone, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub struct CstPtr {
    pub range: TextRange,
    pub kind: SyntaxKind,
}

impl CstPtr {
    /// Construct a pointer from a range in the lowering coordinate system.
    pub fn new(range: TextRange, kind: SyntaxKind) -> Self {
        Self { range, kind }
    }

    /// The syntax kind, independent of the source position.
    pub fn kind(&self) -> SyntaxKind {
        self.kind
    }

    /// The pointer's range in the source map's coordinate system, for
    /// operations among sites within a body.
    pub fn range_in_body(&self) -> TextRange {
        self.range
    }

    pub fn make_relative(&mut self, body_base: TextSize) {
        self.range -= body_base;
    }

    /// Whether this pointer covers a source range in the same body.
    pub fn contains_range_in_body(&self, range: TextRange) -> bool {
        self.range.contains_range(range)
    }

    /// Whether this syntax pointer contains another pointer in the same body.
    pub fn contains_pointer_in_body(&self, other: &Self) -> bool {
        self.range.contains_range(other.range)
    }

    /// Whether this pointer is contained by a range in the same body.
    pub fn is_within_range_in_body(&self, range: TextRange) -> bool {
        range.contains_range(self.range)
    }

    /// The position of this pointer relative to the owning declaration.
    pub fn start_in_body(&self) -> TextSize {
        self.range.start()
    }

    /// The range in the file, using the base of the body that owns this pointer.
    pub fn file_range(&self, body_base: TextSize) -> TextRange {
        to_file_range(self.range, body_base)
    }

    /// Construct a pointer for `node` in the body at `body_base`.
    pub fn from_node(node: &vlie_parse_queries::SyntaxNode, body_base: TextSize) -> Self {
        Self::from_file_range(node.text_range(), node.kind(), body_base)
    }

    /// Construct a pointer from file coordinates against the owning body.
    /// The range must start at or after the body base.
    pub fn from_file_range(range: TextRange, kind: SyntaxKind, body_base: TextSize) -> Self {
        Self::new(range - body_base, kind)
    }

    /// Resolve this body's pointer in the current file tree.
    pub fn node_in_file(
        &self,
        root: &vlie_parse_queries::SyntaxNode,
        body_base: TextSize,
    ) -> Option<vlie_parse_queries::SyntaxNode> {
        let range = self.file_range(body_base);
        if !root.text_range().contains_range(range) {
            return None;
        }
        std::iter::successors(Some(root.clone()), |node| {
            node.child_or_token_at_range(range)?.into_node()
        })
        .find(|node| node.text_range() == range && node.kind() == self.kind)
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BodySourceMap<'db> {
    pub expr_map: FxHashMap<CstPtr, ExprId<'db>>,
    pub expr_map_back: la_arena::ArenaMap<ExprId<'db>, Option<CstPtr>>,
    pub pat_map: FxHashMap<CstPtr, PatId<'db>>,
    pub pat_map_back: la_arena::ArenaMap<PatId<'db>, Option<CstPtr>>,
    pub stmt_map: FxHashMap<CstPtr, StmtId<'db>>,
    pub stmt_map_back: la_arena::ArenaMap<StmtId<'db>, Option<CstPtr>>,
    pub binding_map: FxHashMap<CstPtr, BindingId<'db>>,
    pub binding_map_back: la_arena::ArenaMap<BindingId<'db>, Option<CstPtr>>,
    /// The identifier naming each binding written in source, which
    /// [`Self::binding_name_range_in_body`] reads. A binding's pointer in
    /// `binding_map_back` designates whatever node declares it, a declarator,
    /// a parameter, a pattern or the name itself, so it doesn't locate the
    /// name.
    pub binding_names: la_arena::ArenaMap<BindingId<'db>, TextRange>,
    /// Name of the untyped property whose initializer or getter this body types.
    pub implicit_property_name: Option<TextRange>,
    /// Where the return type of the Kotlin function this body is would be
    /// written, the end of its parameter list, when it has an expression body
    /// and writes none.
    pub implicit_return_anchor: Option<rowan::TextSize>,
    /// Diagnostics emitted during body lowering, using the unified diagnostic type.
    pub diagnostics: Vec<Diagnostic>,
    /// Unresolved jump labels from Kotlin non-local returns / labeled jumps where the
    /// label name refers to an enclosing inline call site (`return@forEach`) rather than
    /// an explicit `label@ { }` marker in scope.
    ///
    /// Keyed by the `ExprId` of the `Return`/`Break`/`Continue` expression; value is the
    /// label name. Type inference / name resolution reads this map to resolve these against
    /// the inline function boundary. HIR consumers that process jump expressions should
    /// check this map when `target`/`label` is `None` to see if a resolution is pending.
    pub unresolved_jump_labels: FxHashMap<ExprId<'db>, SmolStr>,
    /// Kotlin `Expr::Call` nodes whose last argument was written as a trailing lambda
    /// outside parentheses (`f { ... }`, `f(a) { ... }`).
    pub trailing_lambda_calls: FxHashSet<ExprId<'db>>,
    /// Kotlin `Expr::Lambda` nodes that a `fun` in a body lowers to, whose
    /// result is a value, unlike the last statement of a lambda literal.
    pub local_funs: FxHashSet<ExprId<'db>>,
    /// Kotlin `Expr::Lambda` nodes of a `fun` written with an expression body
    /// and no return type, whose type the body gives it, each with the end of
    /// its parameter list, where that type would be written.
    pub implicit_return_funs: FxHashMap<ExprId<'db>, Option<rowan::TextSize>>,
    /// Where the `{` of each Kotlin block written with braces stands, keyed by
    /// its `Expr::Block`, whose own range starts at the node's leading trivia.
    /// A lambda literal's body is written without a block of its own.
    pub block_braces: FxHashMap<ExprId<'db>, rowan::TextSize>,
    /// Where a diagnostic on a synthetic expression is reported, for one that
    /// stands for source text another expression owns: an enhanced `for`'s
    /// `next()` call reports at the iterable, and the call or access inside
    /// an `Expr::SafeCall` at the whole safe call. The expression stays
    /// synthetic in `expr_map_back`.
    pub report_sites: FxHashMap<ExprId<'db>, CstPtr>,
    /// Where source calls a Kotlin convention function without writing its
    /// name, in lowering order.
    pub convention_sites: Vec<ConventionSite<'db>>,
    /// Positional destructuring wildcards, which call no convention.
    pub ignored_component_sites: Vec<IgnoredComponentSite<'db>>,
    /// The `catch` keyword of each Java catch clause, keyed by the clause's
    /// parameter, where javac reports a diagnostic about the whole clause.
    pub catch_keywords: FxHashMap<BindingId<'db>, TextRange>,
    /// The keyword that opens a Java statement a diagnostic is reported at,
    /// such as `synchronized`, keyed by the statement's expression, and the
    /// `case` or `default` that opens a colon-form switch group, keyed by the
    /// group's body. Also the `when` of each Kotlin `when`, keyed by its
    /// `Expr::Match`, whose node starts at its leading trivia.
    pub statement_keywords: FxHashMap<ExprId<'db>, TextRange>,
    /// The first label of the case that holds a Java colon-form group's
    /// statements, keyed by the group's body, when that label is a pattern
    /// and it or the case's guard declares a pattern variable, with whether
    /// the case directly follows a case that has no statements. javac
    /// reports a pattern control falls into there (JLS 14.11.1).
    pub binding_pattern_heads: FxHashMap<ExprId<'db>, (TextRange, bool)>,
    /// The identifier naming the member of a Java method call or field
    /// access, or what a Kotlin call, access, or callable reference selects,
    /// keyed by the expression.
    pub member_names: FxHashMap<ExprId<'db>, TextRange>,
    /// Each name two operands of one Java `&&`, `||` or `?:` both introduce
    /// a pattern variable of where neither sees the other's, at the
    /// operator, which JLS 6.3.1 makes an error. A pattern variable declared
    /// where another of its name is in scope is read from the scopes instead.
    pub conflicting_pattern_variables: Vec<(TextRange, SmolStr)>,
    /// Where javac reports a diagnostic about a whole Java invocation: the
    /// `(` that opens a method call's argument list, or the `new` keyword
    /// of a class instance creation, keyed by the call or creation.
    pub invocation_sites: FxHashMap<ExprId<'db>, TextRange>,
    /// Where javac reports a diagnostic about the value of a Java selection
    /// whose first token isn't its position: the `.` before the selected
    /// name of a field access, or the `[` of an array access, keyed by the
    /// access.
    pub selection_sites: FxHashMap<ExprId<'db>, TextRange>,
    /// The `.` before the method name of a qualified Java method call, keyed
    /// by the call: javac's tree of `o.m()` selects `m` from `o` there, and
    /// reports a diagnostic about the selected method at it.
    pub method_selection_sites: FxHashMap<ExprId<'db>, TextRange>,
    /// The implicit `close()` call a Java try-with-resources makes on each
    /// of its resources, keyed by the call, with the resource it closes
    /// (ADR-0534). The call reports at the resource, through
    /// `report_sites`; nothing else tells it from a `close()` written in
    /// source.
    pub resource_closes: FxHashMap<ExprId<'db>, ResourceClose<'db>>,
    /// Each Java expression written in parentheses, which the body model
    /// lowers to the expression itself, with the range of its outermost
    /// parenthesized form: `(Integer).toString(1)` keeps the fact that
    /// `Integer` stood in parentheses, which javac's `Attr.visitParens`
    /// rejects for a type or a package.
    pub parenthesized: FxHashMap<ExprId<'db>, TextRange>,
    /// The annotations before each sized dimension of a Java array creation,
    /// `@A` in `new int @A [3]` (JLS 9.7.4), keyed by the creation, for one
    /// that writes some. The creation has an expression for such a dimension
    /// and no type to hold them. An unsized one's stay on its element type.
    pub dimension_annotations: FxHashMap<ExprId<'db>, Box<[Box<[Annotation]>]>>,
    /// The `case` or `default` that opens a colon-form switch group, keyed by
    /// the synthetic `Expr::Block` lowered for the group. Keeping the block
    /// itself synthetic (`None` in `expr_map_back`) preserves the distinction
    /// between arrow-rule blocks and colon-form groups for completion and flow
    /// diagnostics while still letting `FlowSkeleton` place local classes
    /// declared inside a switch group.
    pub switch_group_ranges: FxHashMap<ExprId<'db>, TextRange>,
    /// Names that may capture locals in code outside the body's graphs.
    /// These include anonymous and local class members, object literals,
    /// and Kotlin local function parameter defaults.
    pub unlowered_capture_names: FxHashSet<SmolStr>,
}

/// The resource an implicit try-with-resources `close()` closes.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ResourceClose<'db> {
    /// A resource that declares its variable, `try (R r = ...)`.
    Declared(BindingId<'db>),
    /// A resource that names an existing variable, `try (r)`: the
    /// expression as written, whose value a synthetic variable holds.
    Expression(ExprId<'db>),
}

impl<'db> BodySourceMap<'db> {
    pub fn make_relative(&mut self, base: TextSize) {
        if base == TextSize::default() {
            return;
        }
        fn shift_keys<T: Copy>(map: &mut FxHashMap<CstPtr, T>, base: TextSize) {
            let old = std::mem::take(map);
            map.reserve(old.len());
            map.extend(old.into_iter().map(|(mut ptr, id)| {
                ptr.make_relative(base);
                (ptr, id)
            }));
        }
        shift_keys(&mut self.expr_map, base);
        shift_keys(&mut self.pat_map, base);
        shift_keys(&mut self.stmt_map, base);
        shift_keys(&mut self.binding_map, base);
        for ptr in self.expr_map_back.values_mut().flatten() {
            ptr.make_relative(base);
        }
        for ptr in self.pat_map_back.values_mut().flatten() {
            ptr.make_relative(base);
        }
        for ptr in self.stmt_map_back.values_mut().flatten() {
            ptr.make_relative(base);
        }
        for ptr in self.binding_map_back.values_mut().flatten() {
            ptr.make_relative(base);
        }
        for range in self.binding_names.values_mut() {
            *range -= base;
        }
        if let Some(range) = &mut self.implicit_property_name {
            *range -= base;
        }
        if let Some(at) = &mut self.implicit_return_anchor {
            *at -= base;
        }
        for at in self.implicit_return_funs.values_mut().flatten() {
            *at -= base;
        }
        for at in self.block_braces.values_mut() {
            *at -= base;
        }
        for ptr in self.report_sites.values_mut() {
            ptr.make_relative(base);
        }
        for site in &mut self.convention_sites {
            site.range -= base;
        }
        for site in &mut self.ignored_component_sites {
            site.range -= base;
        }
        for range in self.catch_keywords.values_mut() {
            *range -= base;
        }
        for map in [
            &mut self.statement_keywords,
            &mut self.switch_group_ranges,
            &mut self.member_names,
            &mut self.invocation_sites,
            &mut self.selection_sites,
            &mut self.method_selection_sites,
            &mut self.parenthesized,
        ] {
            for range in map.values_mut() {
                *range -= base;
            }
        }
        for (range, _) in self.binding_pattern_heads.values_mut() {
            *range -= base;
        }
        for (range, _) in &mut self.conflicting_pattern_variables {
            *range -= base;
        }
        for diagnostic in &mut self.diagnostics {
            diagnostic.range -= base;
            if let Some(context) = diagnostic.context.as_mut() {
                if let Some(at) = context.reported_at.as_mut() {
                    *at -= base;
                }
                if let Some(at) = context.suppression_at.as_mut() {
                    *at -= base;
                }
                if let Some(at) = context.checked_at.as_mut() {
                    *at -= base;
                }
                if let Some(replacement) = context.replacement.as_mut() {
                    replacement.range -= base;
                }
            }
        }
    }

    /// The start of a declared name for ordering bindings within a body.
    pub fn binding_name_start_in_body(&self, binding: BindingId<'db>) -> Option<TextSize> {
        self.binding_name_range_in_body(binding)
            .map(|range| range.start())
    }

    /// The range of a binding name in the current file.
    pub fn binding_name_range_at(
        &self,
        binding: BindingId<'db>,
        body_base: TextSize,
    ) -> Option<TextRange> {
        self.binding_name_range_in_body(binding)
            .map(|range| to_file_range(range, body_base))
    }

    /// The file ranges of source-declared binding names, in arena order.
    pub fn binding_name_ranges_at(
        &self,
        body_base: TextSize,
    ) -> impl Iterator<Item = (BindingId<'db>, TextRange)> + '_ {
        self.binding_names
            .iter()
            .map(move |(binding, &range)| (binding, to_file_range(range, body_base)))
    }

    /// The property name, if this body types one, in the current file.
    pub fn implicit_property_name_at(&self, body_base: TextSize) -> Option<TextRange> {
        self.implicit_property_name
            .map(|range| to_file_range(range, body_base))
    }

    /// The offset of an omitted function return type in the current file.
    pub fn implicit_return_anchor_at(&self, body_base: TextSize) -> Option<TextSize> {
        self.implicit_return_anchor
            .map(|at| to_file_offset(at, body_base))
    }

    /// Local functions with implicit return types, and their optional file anchors.
    pub fn implicit_return_functions_at(
        &self,
        body_base: TextSize,
    ) -> impl Iterator<Item = (ExprId<'db>, Option<TextSize>)> {
        self.implicit_return_funs
            .iter()
            .map(move |(&id, &at)| (id, at.map(|at| to_file_offset(at, body_base))))
    }

    /// The expression's range in the current file, or an empty range for synthetic HIR.
    pub fn expr_range_at(&self, expr: ExprId<'db>, body_base: TextSize) -> TextRange {
        self.expr_source(expr)
            .and_then(Option::as_ref)
            .map(|ptr| ptr.file_range(body_base))
            .unwrap_or_default()
    }

    /// The range where a diagnostic about this expression is reported in the file.
    pub fn expr_diagnostic_range_at(
        &self,
        body: &crate::Body<'db>,
        expr: ExprId<'db>,
        body_base: TextSize,
    ) -> TextRange {
        let range = self.expr_diagnostic_range_in_body(body, expr);
        if range == TextRange::default() {
            range
        } else {
            to_file_range(range, body_base)
        }
    }

    /// The pattern's range in the current file, or an empty range for synthetic HIR.
    pub fn pat_range_at(&self, pat: PatId<'db>, body_base: TextSize) -> TextRange {
        self.pat_source(pat)
            .and_then(Option::as_ref)
            .map(|ptr| ptr.file_range(body_base))
            .unwrap_or_default()
    }

    /// The binding's declaration range in the current file, or an empty range for synthetic HIR.
    pub fn binding_range_at(&self, binding: BindingId<'db>, body_base: TextSize) -> TextRange {
        self.binding_source(binding)
            .and_then(Option::as_ref)
            .map(|ptr| ptr.file_range(body_base))
            .unwrap_or_default()
    }

    /// The report pointer of a synthetic expression.
    pub fn report_site(&self, id: &ExprId<'db>) -> Option<&CstPtr> {
        self.report_sites.get(id)
    }

    /// The catch keyword of the clause that declares the binding.
    pub fn catch_keyword_in_body(&self, id: &BindingId<'db>) -> Option<&TextRange> {
        self.catch_keywords.get(id)
    }

    /// This source site in the file containing the body.
    pub fn catch_keyword_at(&self, id: &BindingId<'db>, body_base: TextSize) -> Option<TextRange> {
        self.catch_keywords
            .get(id)
            .map(|&range| to_file_range(range, body_base))
    }

    /// The keyword that opens the statement.
    pub fn statement_keyword_in_body(&self, id: &ExprId<'db>) -> Option<&TextRange> {
        self.statement_keywords.get(id)
    }

    /// This source site in the file containing the body.
    pub fn statement_keyword_at(&self, id: &ExprId<'db>, body_base: TextSize) -> Option<TextRange> {
        self.statement_keywords
            .get(id)
            .map(|&range| to_file_range(range, body_base))
    }

    /// The first label of a binding-pattern switch group, and whether it falls through.
    pub fn binding_pattern_head_in_body(&self, id: &ExprId<'db>) -> Option<&(TextRange, bool)> {
        self.binding_pattern_heads.get(id)
    }

    /// The range of the selected member name.
    pub fn member_name_in_body(&self, id: &ExprId<'db>) -> Option<&TextRange> {
        self.member_names.get(id)
    }

    /// This source site in the file containing the body.
    pub fn member_name_at(&self, id: &ExprId<'db>, body_base: TextSize) -> Option<TextRange> {
        self.member_names
            .get(id)
            .map(|&range| to_file_range(range, body_base))
    }

    /// The diagnostic site of the invocation.
    pub fn invocation_site_in_body(&self, id: &ExprId<'db>) -> Option<&TextRange> {
        self.invocation_sites.get(id)
    }

    /// This source site in the file containing the body.
    pub fn invocation_site_at(&self, id: &ExprId<'db>, body_base: TextSize) -> Option<TextRange> {
        self.invocation_sites
            .get(id)
            .map(|&range| to_file_range(range, body_base))
    }

    /// The diagnostic site of the value selection.
    pub fn selection_site_in_body(&self, id: &ExprId<'db>) -> Option<&TextRange> {
        self.selection_sites.get(id)
    }

    /// The dot of the selected call.
    pub fn method_selection_site_in_body(&self, id: &ExprId<'db>) -> Option<&TextRange> {
        self.method_selection_sites.get(id)
    }

    /// The range of the outermost parentheses around the expression.
    pub fn parenthesized_range_in_body(&self, id: &ExprId<'db>) -> Option<&TextRange> {
        self.parenthesized.get(id)
    }

    /// This source site in the file containing the body.
    pub fn parenthesized_range_at(
        &self,
        id: &ExprId<'db>,
        body_base: TextSize,
    ) -> Option<TextRange> {
        self.parenthesized
            .get(id)
            .map(|&range| to_file_range(range, body_base))
    }

    /// The opening brace of a block written with braces.
    pub fn block_brace_in_body(&self, id: &ExprId<'db>) -> Option<&TextSize> {
        self.block_braces.get(id)
    }

    /// The resource the synthetic close call closes.
    pub fn resource_close(&self, id: &ExprId<'db>) -> Option<&ResourceClose<'db>> {
        self.resource_closes.get(id)
    }

    /// The name of an unresolved jump label.
    pub fn unresolved_jump_label(&self, id: &ExprId<'db>) -> Option<&SmolStr> {
        self.unresolved_jump_labels.get(id)
    }

    /// The resource targets of the body's implicit close calls.
    pub fn resource_close_targets(&self) -> impl Iterator<Item = &ResourceClose<'db>> {
        self.resource_closes.values()
    }

    /// The source sites of implicit convention calls, in lowering order.
    pub fn convention_sites(&self) -> &[ConventionSite<'db>] {
        &self.convention_sites
    }

    /// The positional destructuring wildcards in lowering order.
    pub fn ignored_component_sites(&self) -> &[IgnoredComponentSite<'db>] {
        &self.ignored_component_sites
    }

    /// Conflicting pattern declarations with their file ranges.
    pub fn conflicting_pattern_variables_at(
        &self,
        body_base: TextSize,
    ) -> impl Iterator<Item = (TextRange, &SmolStr)> {
        self.conflicting_pattern_variables
            .iter()
            .map(move |(range, name)| (to_file_range(*range, body_base), name))
    }

    /// The diagnostics recorded by lowering.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Lowering diagnostics materialized against the current declaration base.
    pub fn diagnostics_at(&self, body_base: TextSize) -> impl Iterator<Item = Diagnostic> + '_ {
        self.diagnostics
            .iter()
            .cloned()
            .map(move |d| diagnostic_at(d, body_base))
    }

    /// Whether a local function has an implicit return type.
    pub fn has_implicit_return(&self, expr: &ExprId<'db>) -> bool {
        self.implicit_return_funs.contains_key(expr)
    }

    /// Whether the call writes its final argument as a trailing lambda.
    pub fn has_trailing_lambda(&self, expr: &ExprId<'db>) -> bool {
        self.trailing_lambda_calls.contains(expr)
    }

    /// Whether this lambda models a local function declaration.
    pub fn is_local_fun(&self, expr: &ExprId<'db>) -> bool {
        self.local_funs.contains(expr)
    }

    /// The annotations on the sized dimensions of a Java array creation.
    pub fn dimension_annotations(&self, id: ExprId<'db>) -> Option<&[Box<[Annotation]>]> {
        self.dimension_annotations.get(&id).map(Box::as_ref)
    }

    /// Whether code outside the lowered body can capture this local name.
    pub fn may_capture_name(&self, name: &SmolStr) -> bool {
        self.unlowered_capture_names.contains(name)
    }

    /// Find the binding that was lowered from `node` in this body.
    pub fn binding_for_node(
        &self,
        node: &vlie_parse_queries::SyntaxNode,
        body_base: TextSize,
    ) -> Option<BindingId<'db>> {
        let range = range_in_body(node.text_range(), body_base)?;
        self.binding_map
            .get(&CstPtr::new(range, node.kind()))
            .copied()
    }

    /// Locate the binding's source node in the current file tree.
    pub fn binding_node(
        &self,
        id: BindingId<'db>,
        root: &vlie_parse_queries::SyntaxNode,
        body_base: TextSize,
    ) -> Option<vlie_parse_queries::SyntaxNode> {
        self.binding_source(id)?
            .as_ref()?
            .node_in_file(root, body_base)
    }

    /// Find the statement that was lowered from `node` in this body.
    pub fn stmt_for_node(
        &self,
        node: &vlie_parse_queries::SyntaxNode,
        body_base: TextSize,
    ) -> Option<StmtId<'db>> {
        let range = range_in_body(node.text_range(), body_base)?;
        self.stmt_map.get(&CstPtr::new(range, node.kind())).copied()
    }

    /// Locate the statement's source node in the current file tree.
    pub fn stmt_node(
        &self,
        id: StmtId<'db>,
        root: &vlie_parse_queries::SyntaxNode,
        body_base: TextSize,
    ) -> Option<vlie_parse_queries::SyntaxNode> {
        self.stmt_source(id)?
            .as_ref()?
            .node_in_file(root, body_base)
    }

    /// Find the pattern that was lowered from `node` in this body.
    pub fn pat_for_node(
        &self,
        node: &vlie_parse_queries::SyntaxNode,
        body_base: TextSize,
    ) -> Option<PatId<'db>> {
        let range = range_in_body(node.text_range(), body_base)?;
        self.pat_map.get(&CstPtr::new(range, node.kind())).copied()
    }

    /// Locate the pattern's source node in the current file tree.
    pub fn pat_node(
        &self,
        id: PatId<'db>,
        root: &vlie_parse_queries::SyntaxNode,
        body_base: TextSize,
    ) -> Option<vlie_parse_queries::SyntaxNode> {
        self.pat_source(id)?.as_ref()?.node_in_file(root, body_base)
    }

    /// Find an expression by a file range and syntax kind in the body at `body_base`.
    pub fn expr_for_file_range(
        &self,
        range: TextRange,
        kind: SyntaxKind,
        body_base: TextSize,
    ) -> Option<ExprId<'db>> {
        let range = range_in_body(range, body_base)?;
        self.expr_map.get(&CstPtr::new(range, kind)).copied()
    }

    /// Find the expression that was lowered from `node` in this body.
    pub fn expr_for_node(
        &self,
        node: &vlie_parse_queries::SyntaxNode,
        body_base: TextSize,
    ) -> Option<ExprId<'db>> {
        let range = range_in_body(node.text_range(), body_base)?;
        self.expr_map.get(&CstPtr::new(range, node.kind())).copied()
    }

    /// Locate the expression's source node in the current file tree.
    pub fn expr_node(
        &self,
        id: ExprId<'db>,
        root: &vlie_parse_queries::SyntaxNode,
        body_base: TextSize,
    ) -> Option<vlie_parse_queries::SyntaxNode> {
        self.expr_source(id)?
            .as_ref()?
            .node_in_file(root, body_base)
    }

    /// The source entry of a binding, if an entry was recorded. An entry
    /// containing `None` represents synthetic HIR.
    pub fn binding_source(&self, id: BindingId<'db>) -> Option<&Option<CstPtr>> {
        self.binding_map_back.get(id)
    }

    /// Source entries in binding arena order, including synthetic entries.
    pub fn binding_source_entries(
        &self,
    ) -> impl Iterator<Item = (BindingId<'db>, &Option<CstPtr>)> {
        self.binding_map_back.iter()
    }

    /// The source entry of a statement, if an entry was recorded. An entry
    /// containing `None` represents synthetic HIR.
    pub fn stmt_source(&self, id: StmtId<'db>) -> Option<&Option<CstPtr>> {
        self.stmt_map_back.get(id)
    }

    /// The statement assigned to a pointer from this body's source map.
    pub fn stmt_for_source(&self, ptr: &CstPtr) -> Option<&StmtId<'db>> {
        self.stmt_map.get(ptr)
    }

    /// Source-backed statements in the forward map.
    pub fn stmt_sources(&self) -> impl Iterator<Item = (&CstPtr, &StmtId<'db>)> {
        self.stmt_map.iter()
    }

    /// Source entries in statement arena order, including synthetic entries.
    pub fn stmt_source_entries(&self) -> impl Iterator<Item = (StmtId<'db>, &Option<CstPtr>)> {
        self.stmt_map_back.iter()
    }

    /// The source entry of a pattern, if an entry was recorded. An entry
    /// containing `None` represents synthetic HIR.
    pub fn pat_source(&self, id: PatId<'db>) -> Option<&Option<CstPtr>> {
        self.pat_map_back.get(id)
    }

    /// The pattern assigned to a pointer from this body's source map.
    pub fn pat_for_source(&self, ptr: &CstPtr) -> Option<&PatId<'db>> {
        self.pat_map.get(ptr)
    }

    /// Source entries in pattern arena order, including synthetic entries.
    pub fn pat_source_entries(&self) -> impl Iterator<Item = (PatId<'db>, &Option<CstPtr>)> {
        self.pat_map_back.iter()
    }

    /// The source entry of a expression, if an entry was recorded. An entry
    /// containing `None` represents synthetic HIR.
    pub fn expr_source(&self, id: ExprId<'db>) -> Option<&Option<CstPtr>> {
        self.expr_map_back.get(id)
    }

    /// The expression assigned to a pointer from this body's source map.
    pub fn expr_for_source(&self, ptr: &CstPtr) -> Option<&ExprId<'db>> {
        self.expr_map.get(ptr)
    }

    /// Source-backed expressions in the forward map.
    pub fn expr_sources(&self) -> impl Iterator<Item = (&CstPtr, &ExprId<'db>)> {
        self.expr_map.iter()
    }

    /// Source entries in expression arena order, including synthetic entries.
    pub fn expr_source_entries(&self) -> impl Iterator<Item = (ExprId<'db>, &Option<CstPtr>)> {
        self.expr_map_back.iter()
    }

    /// The range within the body of the identifier that names `binding`,
    /// or `None` for a synthetic binding, which no identifier names.
    pub fn binding_name_range_in_body(&self, binding: BindingId<'db>) -> Option<TextRange> {
        self.binding_names.get(binding).copied()
    }

    /// Whether `binding` is the name of a Kotlin local function.
    pub fn is_kotlin_local_function(&self, binding: BindingId<'db>) -> bool {
        self.binding_map_back
            .get(binding)
            .and_then(|ptr| ptr.as_ref())
            .is_some_and(|ptr| ptr.kind == vlie_syntax_kind::SyntaxKind::KT_FUN_DECL)
    }

    /// Whether `binding` is a parameter a record's compact constructor takes
    /// from the record's header (JLS 8.10.4.2).
    pub fn is_record_component(&self, binding: BindingId<'db>) -> bool {
        self.binding_map_back
            .get(binding)
            .and_then(|ptr| ptr.as_ref())
            .is_some_and(|ptr| ptr.kind == vlie_syntax_kind::SyntaxKind::RECORD_COMPONENT)
    }

    /// Expressions written in parentheses and their outermost ranges.
    pub fn parenthesized_expressions_in_body(
        &self,
    ) -> impl Iterator<Item = (&ExprId<'db>, &TextRange)> {
        self.parenthesized.iter()
    }

    /// Within the body, the range `expr` was lowered from, or an empty range for a synthetic
    /// expression, which has no syntax of its own. Callers read that
    /// emptiness as the sign of a synthetic expression, so a diagnostic about
    /// one reads [`Self::expr_diagnostic_range_in_body`] instead.
    pub fn expr_range_in_body(&self, expr: ExprId<'db>) -> TextRange {
        self.expr_map_back
            .get(expr)
            .and_then(|ptr| ptr.as_ref())
            .map(|ptr| ptr.range)
            .unwrap_or_default()
    }

    /// Within the body, the range used to place local classes inside a block
    /// expression, falling back to `switch_group_ranges` for synthetic Java
    /// colon-form switch group blocks.
    pub fn block_scope_range_in_body(&self, id: ExprId<'db>) -> TextRange {
        let range = self.expr_range_in_body(id);
        if !range.is_empty() {
            range
        } else {
            self.switch_group_ranges
                .get(&id)
                .copied()
                .unwrap_or_default()
        }
    }

    /// Within the body, the range of the node `pat` was lowered from, or an empty range for a
    /// synthetic pattern.
    pub fn pat_range_in_body(&self, pat: PatId<'db>) -> TextRange {
        self.pat_map_back
            .get(pat)
            .and_then(|ptr| ptr.as_ref())
            .map(|ptr| ptr.range)
            .unwrap_or_default()
    }

    /// Within the body, the range of the node that declares `binding`, or an empty range for
    /// a synthetic binding.
    fn binding_range_in_body(&self, binding: BindingId<'db>) -> TextRange {
        self.binding_map_back
            .get(binding)
            .and_then(|ptr| ptr.as_ref())
            .map(|ptr| ptr.range)
            .unwrap_or_default()
    }

    /// The range within the body a diagnostic about `expr` is reported at.
    ///
    /// A desugared `for` loop's operations on what it iterates over, a
    /// destructuring `componentN()` call or field access and a
    /// try-with-resources `close()` call have no syntax of their own, and
    /// every diagnostic must point at source text, so this walks toward the
    /// nearest expression that has some: a recorded report site, a call's or
    /// a field access's receiver, what a `for` operation applies to, or the declaration a local reference names.
    pub fn expr_diagnostic_range_in_body(
        &self,
        body: &crate::Body<'db>,
        mut expr: ExprId<'db>,
    ) -> TextRange {
        for _ in 0..=body.exprs.len() {
            let range = self.expr_range_in_body(expr);
            if !range.is_empty() {
                return range;
            }
            if let Some(site) = self.report_sites.get(&expr) {
                return site.range;
            }
            if (expr.into_raw().into_u32() as usize) >= body.exprs.len() {
                return range;
            }
            match &body.exprs[expr] {
                crate::Expr::Call {
                    receiver: Some(r), ..
                } => expr = *r,
                crate::Expr::FieldAccess { receiver, .. } => expr = *receiver,
                crate::Expr::ForEach { source, .. } => expr = *source,
                crate::Expr::LocalRef(binding) => return self.binding_range_in_body(*binding),
                _ => return range,
            }
        }
        TextRange::default()
    }
}
