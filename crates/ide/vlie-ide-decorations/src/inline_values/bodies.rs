// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Select executable declarations before lowering any of their bodies.

use rowan::TextRange;
use rustc_hash::FxHashSet;
use vlie_hir_queries::{FunctionLoc, InnerClass, InnerStep};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, SourceFile};

/// Only descend into local and anonymous classes in a selected body.
/// The item tree omits these classes. Enumerating all file functions
/// including those classes would lower even unrelated Java methods.
pub(crate) fn executable_bodies<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    focus: Option<TextRange>,
) -> Vec<FunctionLoc<'db>> {
    let wanted = |range: TextRange| {
        focus.is_none_or(|f| {
            f.intersect(range)
                .is_some_and(|r| !r.is_empty() || f.is_empty())
        })
    };
    let mut out: Vec<FunctionLoc<'db>> = vlie_hir_queries::declared_bodies(db, file, root)
        .into_iter()
        .filter(|(_, node)| wanted(crate::structure::declaration_range(node)))
        .map(|(func, _)| func)
        .collect();
    // The parts of a Kotlin class's initialization are one body.
    let mut seen = FxHashSet::default();
    out.retain(|func| seen.insert(*func));

    let mut index = 0;
    while let Some(&func) = out.get(index) {
        index += 1;
        let body = vlie_hir_queries::function_body(db, func);
        let mut visit = |class,
                         methods: &[vlie_hir_queries::AnonMethodInfo],
                         bodies: &vlie_hir_queries::InnerBodies| {
            let members = bodies
                .sites_at(methods, vlie_hir_queries::body_base_offset(db, func))
                .filter(|&(_, range)| wanted(range))
                .map(|(member, _)| member);
            out.extend(
                members
                    .map(|member| func.child(db, InnerStep { class, member }))
                    .filter(|func| seen.insert(*func)),
            );
        };
        for (i, c) in body.body.local_classes.iter().enumerate() {
            visit(InnerClass::Local(i as u32), &c.methods, &c.bodies);
        }
        for (i, c) in body.body.anonymous_classes.iter().enumerate() {
            visit(InnerClass::Anonymous(i as u32), &c.methods, &c.bodies);
        }
    }
    out
}
