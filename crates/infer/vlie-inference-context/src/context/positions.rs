// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source ranges and positions of a body's expressions, statements and
//! patterns, and the syntax sites its diagnostics read.

use std::sync::Arc;

use vlie_hir_queries::ExprId;

use super::InferenceContext;

impl<'db> InferenceContext<'db> {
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
        self.member_selection_range(call)
            .map_or(whole, |selection| {
                rowan::TextRange::new(selection.start(), whole.end())
            })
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
                let end = c.arguments_end_in_body().unwrap_or(keyword.end());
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
            .map_or(name, |&start| rowan::TextRange::new(start, name.end()))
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
}
