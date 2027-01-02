// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Redeclarations that involve a pattern variable (theme `EJ05`). Where one
//! is in scope follows from which statements can complete normally, which
//! reads the switches inference finds must be exhaustive, so the rule is a
//! HIR check.

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{BindingId, ScopeIdx, ScopeKind};

use vlie_analysis_hir_context::HirFileCheck;
use vlie_analysis_semantic_context::semantic::SemanticContext;

/// J05005 and J05011 for the pattern variables of each method, constructor
/// and initializer of a Java file.
pub(super) struct PatternRedeclarationCheck;

impl HirFileCheck for PatternRedeclarationCheck {
    fn name(&self) -> &'static str {
        "PatternRedeclarationCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::VariableAlreadyDefined,
            DiagnosticKind::DuplicatePatternVariable,
        ]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        let fim = cx.import_map();
        for func in cx.functions() {
            pattern_variables(cx.db(), &fim, func, out);
        }
    }
}

/// J05005 and J05011 for pattern variables, which take their scope from JLS
/// 6.3.1 to 6.3.3 rather than from the syntax around them, so it reads the
/// scopes lowering built: a pattern variable declared where a variable of its
/// name is in scope, a local, parameter or lambda parameter declared where a
/// pattern variable of its name is, a pattern declaring one name twice, and
/// the operands lowering found introducing one name together. Two variables
/// that aren't pattern variables are left to the semantic tier's
/// `MemberRedeclarationCheck`.
fn pattern_variables<'db>(
    db: &'db dyn vlie_salsa::Db,
    fim: &vlie_name_resolution::FileImportMap<'db>,
    func: vlie_hir_queries::FunctionLoc<'db>,
    out: &mut Vec<Diagnostic>,
) {
    let bwsm = vlie_hir_queries::function_body(db, func);
    let body_base = vlie_hir_queries::body_base_offset(db, func);
    let scopes = &bwsm.scopes;
    if !scopes.iter().any(|(_, s)| s.kind == ScopeKind::Pattern) {
        return;
    }
    // A binding's declaring scope is the first that lists it: a pattern's
    // own scope for a pattern variable, which the scopes that see it list
    // later.
    let mut declared_in: FxHashMap<BindingId<'db>, ScopeIdx<'db>> = FxHashMap::default();
    for (idx, data) in scopes.iter() {
        for &b in &data.bindings {
            declared_in.entry(b).or_insert(idx);
        }
    }
    let is_pattern = |b: BindingId<'db>| {
        declared_in
            .get(&b)
            .and_then(|&s| scopes.get(s))
            .is_some_and(|scope| scope.kind == ScopeKind::Pattern)
    };
    // Where each local's declaration stands. A local declared in a switch
    // group is held by the switch block's scope, so later groups see it, and
    // its name is checked from the group's scopes, where it's written.
    let mut written_in: FxHashMap<BindingId<'db>, ScopeIdx<'db>> = FxHashMap::default();
    for (stmt, data) in bwsm.body.stmts.iter() {
        if let vlie_hir_queries::Stmt::Let { pat, .. } = data
            && let vlie_hir_queries::Pat::Bind { binding, .. } = &bwsm.body.pats[*pat]
            && let Some(&scope) = scopes.stmt_scopes.get(&stmt)
        {
            written_in.insert(*binding, scope);
        }
    }
    // Source order, because lowering allocates a switch's case-label pattern
    // variables before the statements of the groups above them.
    let written_at =
        |b: BindingId<'db>| (bwsm.source_map.binding_name_start_in_body(b), b.into_raw());
    let report = |kind: Option<DiagnosticKind>,
                  binding: BindingId<'db>,
                  name: &SmolStr,
                  out: &mut Vec<Diagnostic>| {
        if let Some(kind) = kind
            && let Some(at) = bwsm.source_map.binding_name_range_at(binding, body_base)
        {
            out.push(Diagnostic::with_args(kind, at, [name.clone()]));
        }
    };
    let is_enhanced = |switch| {
        vlie_name_resolution::ResolutionFacts::switch_is_enhanced(
            &vlie_inference_bodies::InferredFacts,
            db,
            func,
            switch,
        )
    };
    let mut bindings: Vec<(BindingId<'db>, ScopeIdx<'db>)> =
        declared_in.iter().map(|(&b, &s)| (b, s)).collect();
    bindings.sort_by_key(|&(b, _)| written_at(b));
    for (binding, declaring) in bindings {
        let name = &bwsm.body.bindings[binding].name;
        // JLS 3.8 allows `$` in a written identifier. The source map, not
        // the spelling of a name, distinguishes compiler-introduced bindings.
        if name == "_"
            || bwsm
                .source_map
                .binding_name_start_in_body(binding)
                .is_none()
        {
            continue;
        }
        // Only a binding declared earlier can be in scope where this one is.
        let named_alike = |other: BindingId<'db>| {
            bwsm.source_map.binding_name_start_in_body(other).is_some()
                && written_at(other) < written_at(binding)
                && bwsm.body.bindings[other].name == *name
        };
        let Some(own) = scopes.get(declaring) else {
            continue;
        };
        // A pattern declaring the name twice, as `R(String s, String s)` does.
        let mut kind = (own.kind == ScopeKind::Pattern
            && own
                .bindings
                .iter()
                .take_while(|&&b| b != binding)
                .any(|&b| named_alike(b)))
        .then_some(DiagnosticKind::DuplicatePatternVariable);
        // javac reports a pattern variable declared where another of its name
        // is in scope through a condition's operands, a branch or loop body
        // that isn't a block, or a case label, as `match.binding.exists`,
        // and one whose other is a local, or reached through a block, a
        // lambda or a statement's introduction into the rest of a block, as
        // `already.defined`.
        //
        // Only the scopes around the binding that declare its name can hold
        // another of it, so the scope index gives those alone, nearest
        // first, and whether a block lies between the binding and one of
        // them is read from the nearest block around the binding.
        let start = match written_in.get(&binding) {
            Some(&written) if written != declaring => Some(written),
            _ => own.parent(),
        };
        let Some(start) = start else {
            report(kind, binding, name, out);
            continue;
        };
        let block = scopes.block_scope(start);
        let mut introduced = false;
        for (idx, _) in scopes.bindings_named(start, name) {
            if kind.is_some() {
                break;
            }
            let Some(data) = scopes.get(idx) else {
                continue;
            };
            // A block between the two, the scope that holds the binding's
            // statement included, makes the other one reached through it.
            let mut through_statement = !is_pattern(binding)
                || introduced
                || block.is_some_and(|block| scopes.strictly_encloses(idx, block));
            if let Some(introduction) = &data.introduced_by {
                if !vlie_name_resolution::completion::introduction_in_force(
                    db,
                    fim,
                    func,
                    &bwsm,
                    introduction,
                    &is_enhanced,
                ) {
                    continue;
                }
                if data.bindings.iter().any(|&other| named_alike(other)) {
                    introduced = true;
                    through_statement = true;
                }
            }
            if let Some(&other) = data
                .bindings
                .iter()
                .find(|&&other| named_alike(other) && (is_pattern(binding) || is_pattern(other)))
            {
                kind = Some(if through_statement || !is_pattern(other) {
                    DiagnosticKind::VariableAlreadyDefined
                } else {
                    DiagnosticKind::DuplicatePatternVariable
                });
            }
        }
        report(kind, binding, name, out);
    }
    for (at, name) in bwsm.source_map.conflicting_pattern_variables_at(body_base) {
        out.push(Diagnostic::with_args(
            DiagnosticKind::DuplicatePatternVariable,
            at,
            [name.clone()],
        ));
    }
}
