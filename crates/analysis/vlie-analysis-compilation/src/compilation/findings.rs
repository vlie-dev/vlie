// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How the findings of several compilations become those of their module.

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_salsa::Db;

use super::CompilationDiagnostic;

/// Whether `a` and `b` are one finding, at whatever level each compilation
/// that found it gives it.
fn same_finding(a: &CompilationDiagnostic, b: &CompilationDiagnostic) -> bool {
    a.module == b.module && a.diagnostic == b.diagnostic
}

/// Adds `finding` to `reported`, or the level it has to the same finding
/// there: a module reports what several of its compilations find once, at the
/// most severe level one of them gives it.
pub fn add_finding(reported: &mut Vec<CompilationDiagnostic>, finding: CompilationDiagnostic) {
    match reported.iter_mut().find(|r| same_finding(r, &finding)) {
        Some(known) if finding.severity < known.severity => *known = finding,
        Some(_) => {}
        None => reported.push(finding),
    }
}

/// Positions of live, positionless findings, by code and message arguments.
pub type FindingCounts = FxHashMap<&'static str, FxHashMap<Box<[SmolStr]>, Vec<usize>>>;

/// Merge each group's findings by multiplicity and discovery order. A
/// diagnostic two option groups both find is reported once, at the most
/// severe level either gives it, and one a single group finds twice keeps
/// both. The occurrence index avoids scanning earlier findings for each
/// new diagnostic.
pub fn merge_findings(
    reported: &mut Vec<CompilationDiagnostic>,
    totals: &mut FindingCounts,
    found: Vec<CompilationDiagnostic>,
) {
    let mut group_counts = FxHashMap::<(&str, &[SmolStr]), usize>::default();
    let mut next = reported.len();
    let excess: Vec<_> = found
        .iter()
        .map(|finding| {
            let code = finding.diagnostic.code();
            let args = finding.diagnostic.args.as_ref();
            let count = group_counts.entry((code, args)).or_default();
            let slot = *count;
            *count += 1;
            let indices = totals
                .entry(code)
                .or_default()
                .entry(args.into())
                .or_default();
            if let Some(&known) = indices.get(slot) {
                reported[known].severity = reported[known].severity.min(finding.severity);
                false
            } else {
                indices.push(next);
                next += 1;
                true
            }
        })
        .collect();
    drop(group_counts);
    reported.extend(
        found
            .into_iter()
            .zip(excess)
            .filter_map(|(finding, keep)| keep.then_some(finding)),
    );
}

/// A processing answer the live checks decided: the compilation's module,
/// the code, and the processor it is about, `None` for the compilation.
pub type Decided = (Option<SmolStr>, &'static str, Option<SmolStr>);

/// The compilation-level diagnostics the build's javac reported in the last
/// sync, by the module whose compilation reported them (ADR-0592), but for
/// one a live check decided, which is current where the capture may be
/// stale (ADR-0591).
pub fn push_captured(
    db: &dyn Db,
    decided: &FxHashSet<Decided>,
    out: &mut Vec<CompilationDiagnostic>,
) {
    out.extend(
        crate::external::compilation_entries(db)
            .into_iter()
            .filter(|entry| {
                let code = entry.diagnostic.kind.code();
                !decided.contains(&(entry.module.clone(), code, None))
                    && !entry.processor.as_ref().is_some_and(|processor| {
                        decided.contains(&(entry.module.clone(), code, Some(processor.clone())))
                    })
            })
            .map(|entry| {
                CompilationDiagnostic::new(entry.module, entry.diagnostic, entry.severity)
            }),
    );
}
