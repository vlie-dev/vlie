// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! HIR lowering stage for the gold writer.
//!
//! Contains:
//! - `run()` — lower all functions in the primary file, collect diagnostics + sections
//! - `format_body` / `format_scopes` — the formatters of one function's sections
//! - Function collectors for Java and Kotlin

use std::fmt::{Debug, Write};
use std::sync::Arc;

use vlie_core::Language;
use vlie_diagnostics::Diagnostic;
use vlie_hir_queries::{
    Body, BodyScopes, BodySourceMap, BodyWithSourceMap, Expr, FunctionLoc, ItemLoc, Pat, Stmt,
};
use vlie_salsa::{SourceFile, TestDb};

// ── Public entry point ──────────────────────────────────────────────────────

/// Lower HIR for all functions/methods in the primary file.
///
/// Returns the collected HIR diagnostics and the formatted sections
/// (`## HIR (label)` + `## Scopes (label)` for each function).
pub fn run(db: &TestDb, sf: SourceFile, language: Language) -> (Vec<Diagnostic>, Vec<String>) {
    let functions = match language {
        Language::Java => collect_java_functions(db, sf),
        _ => collect_kotlin_functions(db, sf),
    };

    let mut diags: Vec<Diagnostic> = Vec::new();
    let mut sections: Vec<String> = Vec::new();

    // For each top-level function, lower it and any anonymous class methods it contains.
    // Anonymous class methods are emitted first, before the enclosing function.
    for (label, func) in &functions {
        let result = vlie_hir_queries::function_body(db.db(), *func);

        // Anonymous class / object-literal methods discovered in this body.
        let mut anon_results: Vec<(String, Arc<BodyWithSourceMap<'_>>, rowan::TextSize)> =
            Vec::new();
        for (anon_idx, anon_info) in result.body.anonymous_classes.iter().enumerate() {
            for (method_idx, method_info) in anon_info.methods.iter().enumerate() {
                let anon_func = func.child(
                    db.db(),
                    vlie_hir_queries::InnerStep {
                        class: vlie_hir_queries::InnerClass::Anonymous(anon_idx as u32),
                        member: vlie_hir_queries::InnerMember::Method(method_idx as u32),
                    },
                );
                let anon_label = format!("{}::anon[{}].{}", label, anon_idx, method_info.name);
                anon_results.push((
                    anon_label,
                    vlie_hir_queries::function_body(db.db(), anon_func),
                    vlie_hir_queries::body_base_offset(db.db(), anon_func),
                ));
            }
        }

        // Emit anon methods before the enclosing function.
        for (anon_label, anon_result, anon_base) in &anon_results {
            diags.extend(anon_result.source_map.diagnostics_at(*anon_base));
            sections.push(format!(
                "\n## HIR ({anon_label})\n{}",
                format_body(&anon_result.body, &anon_result.source_map, *anon_base)
            ));
            sections.push(format!(
                "\n## Scopes ({anon_label})\n{}",
                format_scopes(&anon_result.scopes)
            ));
        }

        let body_base = vlie_hir_queries::body_base_offset(db.db(), *func);
        diags.extend(result.source_map.diagnostics_at(body_base));
        sections.push(format!(
            "\n## HIR ({label})\n{}",
            format_body(&result.body, &result.source_map, body_base)
        ));
        sections.push(format!(
            "\n## Scopes ({label})\n{}",
            format_scopes(&result.scopes)
        ));
    }

    (diags, sections)
}

// ── Function collectors ─────────────────────────────────────────────────────

/// Collect all lowerable function/constructor locations from a Java file.
pub fn collect_java_functions<'a>(
    db: &'a TestDb,
    sf: SourceFile,
) -> Vec<(String, FunctionLoc<'a>)> {
    let file_id = sf.file_id(db.db());
    let item_tree = vlie_item_tree::queries::item_tree(db.db(), sf);
    let tree = item_tree.as_ref();
    let mut functions = Vec::new();
    for (top_idx, item) in tree.items.iter().enumerate() {
        if let vlie_item_tree::Item::Class(c) = item {
            let class_name = c.name.as_ref().map(|n| n.as_str().to_string());
            for (member_idx, member) in c.members.iter().enumerate() {
                let name = match member {
                    vlie_item_tree::MemberItem::Method(f) => Some(f.name.as_str().to_string()),
                    vlie_item_tree::MemberItem::Constructor(_) => class_name.clone(),
                    _ => continue,
                };
                let label = match (&class_name, &name) {
                    (Some(cn), Some(mn)) => format!("{cn}.{mn}"),
                    (None, Some(mn)) => mn.clone(),
                    _ => format!("<top {}>.<member {}>", top_idx, member_idx),
                };
                let func = FunctionLoc::of_member(
                    db.db(),
                    file_id,
                    ItemLoc::top_level(top_idx as u32),
                    member_idx as u32,
                );
                functions.push((label, func));
            }
        }
    }
    functions
}

/// Collect all lowerable function locations from a Kotlin file.
pub fn collect_kotlin_functions<'a>(
    db: &'a TestDb,
    sf: SourceFile,
) -> Vec<(String, FunctionLoc<'a>)> {
    let file_id = sf.file_id(db.db());
    let item_tree = vlie_item_tree::queries::item_tree(db.db(), sf);
    let tree = item_tree.as_ref();
    let mut functions = Vec::new();
    for (top_idx, item) in tree.items.iter().enumerate() {
        match item {
            vlie_item_tree::Item::Class(c) => {
                let class_name = c.name.as_ref().map(|n| n.as_str().to_string());
                for (member_idx, member) in c.members.iter().enumerate() {
                    if member.is_generated() {
                        continue;
                    }
                    if let vlie_item_tree::MemberItem::Method(f) = member {
                        let label = match &class_name {
                            Some(cn) => format!("{cn}.{}", f.name.as_str()),
                            None => f.name.as_str().to_string(),
                        };
                        let func = FunctionLoc::of_member(
                            db.db(),
                            file_id,
                            ItemLoc::top_level(top_idx as u32),
                            member_idx as u32,
                        );
                        functions.push((label, func));
                    }
                }
            }
            vlie_item_tree::Item::Function(f) => {
                let label = f.name.as_str().to_string();
                let func =
                    FunctionLoc::of_member(db.db(), file_id, ItemLoc::top_level(top_idx as u32), 0);
                functions.push((label, func));
            }
            _ => {}
        }
    }
    functions
}

// ── Body and scopes formatters ──────────────────────────────────────────────
// Ported from crates/vlie-hir-queries/tests/it/common/debug.rs.

fn format_source(
    ptr: Option<&Option<vlie_hir_queries::CstPtr>>,
    body_base: rowan::TextSize,
) -> String {
    match ptr {
        Some(Some(ptr)) => format!(
            " @Some(CstPtr {{ range: {:?}, kind: {:?} }})",
            ptr.file_range(body_base),
            ptr.kind()
        ),
        Some(None) => " @None".into(),
        None => String::new(),
    }
}

fn format_body<'db>(
    body: &Body<'db>,
    source_map: &BodySourceMap<'db>,
    body_base: rowan::TextSize,
) -> String {
    let mut s = String::new();

    writeln!(s, "Body {{").expect("rendering gold text into a String");
    writeln!(s, "  params: {:?}", body.params).expect("rendering gold text into a String");
    if !body.context_params.is_empty() {
        writeln!(s, "  context_params: {:?}", body.context_params)
            .expect("rendering gold text into a String");
    }

    if !body.bindings.is_empty() {
        writeln!(s, "  bindings: [").expect("rendering gold text into a String");
        for (id, binding) in body.bindings.iter() {
            let ptr = source_map.binding_source(id);
            let ptr_str = format_source(ptr, body_base);
            writeln!(s, "    {:?} = {:?}{}", id, binding.name, ptr_str)
                .expect("rendering gold text into a String");
        }
        writeln!(s, "  ]").expect("rendering gold text into a String");
    }

    if !body.labels.is_empty() {
        writeln!(s, "  labels: [").expect("rendering gold text into a String");
        for (id, label) in body.labels.iter() {
            writeln!(s, "    {:?} = {:?}", id, label.name)
                .expect("rendering gold text into a String");
        }
        writeln!(s, "  ]").expect("rendering gold text into a String");
    }

    if !body.pats.is_empty() {
        writeln!(s, "  pats: [").expect("rendering gold text into a String");
        for (id, pat) in body.pats.iter() {
            let ptr = source_map.pat_source(id);
            let ptr_str = format_source(ptr, body_base);
            writeln!(s, "    {:?} = {:?}{}", id, PatDebug(pat), ptr_str)
                .expect("rendering gold text into a String");
        }
        writeln!(s, "  ]").expect("rendering gold text into a String");
    }

    if !body.stmts.is_empty() {
        writeln!(s, "  stmts: [").expect("rendering gold text into a String");
        for (id, stmt) in body.stmts.iter() {
            let ptr = source_map.stmt_source(id);
            let ptr_str = format_source(ptr, body_base);
            writeln!(s, "    {:?} = {:?}{}", id, StmtDebug(stmt), ptr_str)
                .expect("rendering gold text into a String");
        }
        writeln!(s, "  ]").expect("rendering gold text into a String");
    }

    if !body.exprs.is_empty() {
        writeln!(s, "  exprs: [").expect("rendering gold text into a String");
        for (id, expr) in body.exprs.iter() {
            let ptr = source_map.expr_source(id);
            let ptr_str = format_source(ptr, body_base);
            writeln!(s, "    {:?} = {:?}{}", id, ExprDebug(expr), ptr_str)
                .expect("rendering gold text into a String");
        }
        writeln!(s, "  ]").expect("rendering gold text into a String");
    }

    writeln!(s, "  body_expr: {:?}", body.body_expr).expect("rendering gold text into a String");

    if !body.local_classes.is_empty() {
        writeln!(s, "  local_classes: [").expect("rendering gold text into a String");
        for (i, lc) in body.local_classes.iter().enumerate() {
            writeln!(
                s,
                "    [{}] {:?} methods: [{}]",
                i,
                lc.name,
                lc.methods
                    .iter()
                    .map(|m| m.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
            .expect("rendering gold text into a String");
        }
        writeln!(s, "  ]").expect("rendering gold text into a String");
    }

    writeln!(s, "}}").expect("rendering gold text into a String");

    s
}

fn format_scopes<'db>(scopes: &BodyScopes<'db>) -> String {
    let mut s = String::new();
    writeln!(s, "Scopes {{").expect("rendering gold text into a String");
    writeln!(s, "  root: {:?}", scopes.root).expect("rendering gold text into a String");
    for (id, data) in scopes.iter() {
        let parent_str = data
            .parent()
            .map(|p| format!("{:?}", p))
            .unwrap_or_else(|| "none".to_string());
        let bindings_str = data
            .bindings
            .iter()
            .map(|b| format!("{:?}", b))
            .collect::<Vec<_>>()
            .join(", ");
        let introduced_str = data
            .introduced_by
            .as_ref()
            .map(|i| format!(", introduced by: {:?} labeled {:?}", i.rule, i.labeled))
            .unwrap_or_default();
        writeln!(
            s,
            "  {:?} = {:?} (parent: {}, bindings: [{}]{})",
            id, data.kind, parent_str, bindings_str, introduced_str
        )
        .expect("rendering gold text into a String");
    }
    writeln!(s, "}}").expect("rendering gold text into a String");
    s
}

// ── Debug wrappers (ported from debug.rs) ───────────────────────────────────

struct PatDebug<'a, 'db>(&'a Pat<'db>);

impl<'a, 'db> Debug for PatDebug<'a, 'db> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            Pat::Missing => write!(f, "Pat::Missing"),
            Pat::Wild => write!(f, "Pat::Wild"),
            Pat::Bind { binding, subpat } => {
                write!(f, "Pat::Bind({:?}", binding)?;
                if let Some(sp) = subpat {
                    write!(f, ", subpat: {:?}", sp)?;
                }
                write!(f, ")")
            }
            Pat::Literal(id) => write!(f, "Pat::Literal({:?})", id),
            Pat::TypeTest {
                type_ref,
                binding,
                negated,
            } => {
                let not = if *negated { "!" } else { "" };
                write!(f, "Pat::TypeTest({not}{:?}", type_ref)?;
                if let Some(b) = binding {
                    write!(f, ", binding: {:?}", b)?;
                }
                write!(f, ")")
            }
            Pat::Destructure { type_ref, fields } => {
                write!(f, "Pat::Destructure(")?;
                if let Some(tr) = type_ref {
                    write!(f, "{:?}", tr)?;
                }
                write!(f, ", fields: {:?})", fields)
            }
            Pat::Or(ids) => write!(f, "Pat::Or({:?})", ids),
        }
    }
}

struct StmtDebug<'a, 'db>(&'a Stmt<'db>);

impl<'a, 'db> Debug for StmtDebug<'a, 'db> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            Stmt::Let {
                pat,
                type_ref,
                initializer,
                delegate,
                is_mutable,
            } => {
                write!(f, "Stmt::Let(")?;
                write!(f, "pat: {:?}, ", pat)?;
                if let Some(tr) = type_ref {
                    write!(f, "type_ref: {:?}, ", tr)?;
                }
                write!(f, "init: {:?}, ", initializer)?;
                if let Some(d) = delegate {
                    write!(f, "delegate: {:?}, ", d)?;
                }
                write!(f, "mut: {})", is_mutable)
            }
            Stmt::Expr(id) => write!(f, "Stmt::Expr({:?})", id),
        }
    }
}

struct ExprDebug<'a, 'db>(&'a Expr<'db>);

impl<'a, 'db> Debug for ExprDebug<'a, 'db> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            Expr::Missing => write!(f, "Expr::Missing"),
            Expr::Literal(l) => write!(f, "Expr::Literal({:?})", l),
            Expr::LocalRef(id) => write!(f, "Expr::LocalRef({:?})", id),
            Expr::Path(p) => write!(f, "Expr::Path({:?})", p),
            Expr::This { qualifier } => {
                write!(f, "Expr::This(")?;
                if let Some(q) = qualifier {
                    write!(f, "{:?}", q)?;
                }
                write!(f, ")")
            }
            Expr::Super {
                qualifier,
                supertype,
            } => {
                write!(f, "Expr::Super(")?;
                if let Some(ty) = supertype {
                    write!(f, "<{:?}>", ty)?;
                }
                if let Some(q) = qualifier {
                    write!(f, "{:?}", q)?;
                }
                write!(f, ")")
            }
            Expr::ClassLiteral(tr) => write!(f, "Expr::ClassLiteral({:?})", tr),
            Expr::ClassRef(target) => write!(f, "Expr::ClassRef({:?})", target),
            Expr::Call {
                receiver,
                method_name,
                args,
                type_args,
                outer,
                ..
            } => {
                write!(f, "Expr::Call(")?;
                if let Some(o) = outer {
                    write!(f, "outer: {:?}, ", o)?;
                }
                if let Some(r) = receiver {
                    write!(f, "recv: {:?}, ", r)?;
                }
                write!(
                    f,
                    "method: {:?}, args: {:?}, type_args: {:?})",
                    method_name, args, type_args
                )
            }
            Expr::FieldAccess { receiver, name } => {
                write!(f, "Expr::FieldAccess({:?}, {:?})", receiver, name)
            }
            Expr::Index { base, index } => write!(f, "Expr::Index({:?}, {:?})", base, index),
            Expr::MethodRef {
                receiver,
                type_ref,
                method_name,
                type_args,
            } => {
                write!(f, "Expr::MethodRef(")?;
                if let Some(r) = receiver {
                    write!(f, "recv: {:?}, ", r)?;
                }
                write!(f, "type_ref: {:?}, method: {:?}", type_ref, method_name)?;
                if !type_args.is_empty() {
                    write!(f, ", type_args: {:?}", type_args)?;
                }
                write!(f, ")")
            }
            Expr::BinaryOp { lhs, rhs, op } => {
                write!(f, "Expr::BinaryOp({:?}, {:?}, {:?})", lhs, op, rhs)
            }
            Expr::UnaryOp { expr, op } => write!(f, "Expr::UnaryOp({:?}, {:?})", op, expr),
            Expr::Assign { target, value } => {
                write!(f, "Expr::Assign({:?}, {:?})", target, value)
            }
            Expr::CompoundAssign { target, value, op } => {
                write!(
                    f,
                    "Expr::CompoundAssign({:?}, {:?}, {:?})",
                    target, op, value
                )
            }
            Expr::If {
                condition,
                then_branch,
                else_branch,
            } => {
                write!(
                    f,
                    "Expr::If({:?}, {:?}, {:?})",
                    condition, then_branch, else_branch
                )
            }
            Expr::Loop { body, step, label } => {
                write!(f, "Expr::Loop(")?;
                write!(f, "body: {:?}, ", body)?;
                if let Some(s) = step {
                    write!(f, "step: {:?}, ", s)?;
                }
                if let Some(l) = label {
                    write!(f, "label: {:?}", l)?;
                }
                write!(f, ")")
            }
            Expr::Break { label, value } => {
                write!(f, "Expr::Break(")?;
                if let Some(l) = label {
                    write!(f, "label: {:?}", l)?;
                }
                write!(f, ", value: {:?})", value)
            }
            Expr::Continue { label } => {
                write!(f, "Expr::Continue(")?;
                if let Some(l) = label {
                    write!(f, "{:?}", l)?;
                }
                write!(f, ")")
            }
            Expr::Return { value, target } => {
                write!(f, "Expr::Return(")?;
                if let Some(v) = value {
                    write!(f, "value: {:?}, ", v)?;
                }
                write!(f, "target: {:?})", target)
            }
            Expr::Yield { value } => write!(f, "Expr::Yield({:?})", value),
            Expr::Throw(id) => write!(f, "Expr::Throw({:?})", id),
            Expr::Block { stmts, tail, label } => {
                write!(f, "Expr::Block(")?;
                write!(f, "stmts: {:?}, ", stmts)?;
                write!(f, "tail: {:?}, ", tail)?;
                if let Some(l) = label {
                    write!(f, "label: {:?}", l)?;
                }
                write!(f, ")")
            }
            Expr::Match {
                scrutinee, arms, ..
            } => {
                write!(f, "Expr::Match({:?}, {:?})", scrutinee, arms)
            }
            Expr::Cast {
                expr,
                target_type,
                safe,
            } => {
                write!(
                    f,
                    "Expr::Cast({:?}, {:?}, safe: {})",
                    expr, target_type, safe
                )
            }
            Expr::TypeCheck {
                expr,
                target_type,
                negated,
                binding,
                pattern,
            } => match pattern {
                // Printed only for a record pattern, so a type pattern's dump
                // reads as it always has.
                Some(pattern) => write!(
                    f,
                    "Expr::TypeCheck({:?}, {:?}, negated: {}, pattern: {:?})",
                    expr, target_type, negated, pattern
                ),
                None => write!(
                    f,
                    "Expr::TypeCheck({:?}, {:?}, negated: {}, binding: {:?})",
                    expr, target_type, negated, binding
                ),
            },
            Expr::New {
                type_ref,
                args,
                type_args,
                outer,
                diamond,
            } => {
                write!(f, "Expr::New({:?}, {:?}, {:?}", type_ref, args, type_args)?;
                // Printed only for a qualified creation (`outer.new Inner()`)
                // and a diamond, so the ordinary form's output is unchanged.
                if let Some(outer) = outer {
                    write!(f, ", outer: {:?}", outer)?;
                }
                if *diamond {
                    write!(f, ", diamond")?;
                }
                write!(f, ")")
            }
            Expr::NewAnonymous {
                base_type,
                args,
                type_args,
                anonymous_type_id: _,
                outer: _,
            } => {
                write!(f, "Expr::NewAnonymous({:?}, {:?}", base_type, args)?;
                // Printed only when written, so the ordinary form's output
                // is unchanged.
                if !type_args.is_empty() {
                    write!(f, ", type_args: {:?}", type_args)?;
                }
                write!(f, ")")
            }
            Expr::ArrayNew {
                element_type,
                dimensions,
                initializer,
            } => {
                write!(
                    f,
                    "Expr::ArrayNew({:?}, {:?}, {:?})",
                    element_type, dimensions, initializer
                )
            }
            Expr::ArrayInit {
                element_type,
                elements,
            } => {
                write!(f, "Expr::ArrayInit({:?}, {:?})", element_type, elements)
            }
            Expr::Lambda {
                params,
                param_types,
                return_type,
                body,
                label,
                signature,
            } => {
                write!(f, "Expr::Lambda(")?;
                write!(f, "params: {:?}, ", params)?;
                write!(f, "param_types: {:?}, ", param_types)?;
                write!(f, "return_type: {:?}, ", return_type)?;
                if let Some(label) = label {
                    write!(f, "label: {:?}, ", label)?;
                }
                if let Some(signature) = signature {
                    write!(f, "receiver_type: {:?}, ", signature.receiver_type)?;
                    if !signature.context_params.is_empty() {
                        write!(f, "context_params: {:?}, ", signature.context_params)?;
                    }
                    write!(f, "type_params: {:?}, ", signature.type_params)?;
                    if let Some(vararg) = signature.vararg {
                        write!(f, "vararg: {:?}, ", vararg)?;
                    }
                }
                write!(f, "body: {:?})", body)
            }
            Expr::WhenIn {
                subject,
                container,
                negated,
            } => {
                let op = if *negated { "!in" } else { "in" };
                write!(f, "Expr::WhenIn({:?}, {}, {:?})", subject, op, container)
            }
            Expr::SafeCall { receiver, call } => {
                write!(f, "Expr::SafeCall({:?}, {:?})", receiver, call)
            }
            Expr::Elvis { expr, fallback } => {
                write!(f, "Expr::Elvis({:?}, {:?})", expr, fallback)
            }
            Expr::NotNullAssert(id) => write!(f, "Expr::NotNullAssert({:?})", id),
            Expr::Try {
                body,
                catches,
                finally,
                resource,
            } => {
                write!(f, "Expr::Try({:?}, {:?}, {:?}", body, catches, finally)?;
                if let Some(r) = resource {
                    write!(f, ", resource: {:?}", r)?;
                }
                write!(f, ")")
            }
            Expr::Assert { condition, message } => {
                write!(f, "Expr::Assert({:?}, {:?})", condition, message)
            }
            Expr::ForEach { source, op } => write!(f, "Expr::ForEach({:?}, {:?})", source, op),
            Expr::Synchronized { lock, body } => {
                write!(f, "Expr::Synchronized({:?}, {:?})", lock, body)
            }
            Expr::StringConcat(ids) => write!(f, "Expr::StringConcat({:?})", ids),
            Expr::Spread(id) => write!(f, "Expr::Spread({:?})", id),
            Expr::Annotated { expr, annotations } => {
                write!(f, "Expr::Annotated({:?}, {:?})", expr, annotations)
            }
            Expr::PreIncrement { target } => write!(f, "Expr::PreIncrement({:?})", target),
            Expr::PreDecrement { target } => write!(f, "Expr::PreDecrement({:?})", target),
            Expr::PostIncrement { target } => write!(f, "Expr::PostIncrement({:?})", target),
            Expr::PostDecrement { target } => write!(f, "Expr::PostDecrement({:?})", target),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GoldWriter;

    #[test]
    fn every_constructor_of_a_java_class_is_rendered() {
        let source = "class C { C() {} C(int a) {} C(int a, int b) {} }";
        let writer = GoldWriter::new(source, "C.java", Language::Java);
        let functions = collect_java_functions(writer.test_db(), writer.primary_file());
        assert_eq!(functions.len(), 3);
    }
}
