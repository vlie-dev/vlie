// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Structural validation of HIR [`Body`] arenas and invariants (`REQ-2601`).

use crate::{Body, ClassRefTarget, Expr, Pat, Stmt};

/// Validate HIR arena consistency: every `ExprId`/`PatId`/`StmtId`/`BindingId`/`LabelId`
/// referenced from any node must resolve within the corresponding arena, and every
/// `Expr::SafeCall::call` must have one of the shapes of [`crate::SafeSelector`].
///
/// Used by corpus verification and strict CLI checks.
/// Returns a list of human-readable violation strings; empty means the body is consistent.
pub fn validate_body<'db>(body: &Body<'db>) -> Vec<String> {
    let mut violations: Vec<String> = Vec::new();

    macro_rules! check_expr {
        ($id:expr, $ctx:expr) => {
            if $id.into_raw().into_u32() as usize >= body.exprs.len() {
                violations.push(format!(
                    "{}: ExprId {:?} out of range (len={})",
                    $ctx,
                    $id,
                    body.exprs.len()
                ));
            }
        };
    }
    macro_rules! check_pat {
        ($id:expr, $ctx:expr) => {
            if $id.into_raw().into_u32() as usize >= body.pats.len() {
                violations.push(format!(
                    "{}: PatId {:?} out of range (len={})",
                    $ctx,
                    $id,
                    body.pats.len()
                ));
            }
        };
    }
    macro_rules! check_stmt {
        ($id:expr, $ctx:expr) => {
            if $id.into_raw().into_u32() as usize >= body.stmts.len() {
                violations.push(format!(
                    "{}: StmtId {:?} out of range (len={})",
                    $ctx,
                    $id,
                    body.stmts.len()
                ));
            }
        };
    }
    macro_rules! check_binding {
        ($id:expr, $ctx:expr) => {
            if $id.into_raw().into_u32() as usize >= body.bindings.len() {
                violations.push(format!(
                    "{}: BindingId {:?} out of range (len={})",
                    $ctx,
                    $id,
                    body.bindings.len()
                ));
            }
        };
    }
    macro_rules! check_label {
        ($id:expr, $ctx:expr) => {
            if $id.into_raw().into_u32() as usize >= body.labels.len() {
                violations.push(format!(
                    "{}: LabelId {:?} out of range (len={})",
                    $ctx,
                    $id,
                    body.labels.len()
                ));
            }
        };
    }

    // body_expr — None is valid (abstract / no-body function)
    if let Some(body_expr) = body.body_expr {
        check_expr!(body_expr, "body_expr");
    }

    // params
    for (i, &pat_id) in body.params.iter().enumerate() {
        check_pat!(pat_id, format!("params[{i}]"));
    }
    for (i, &(pat_id, _)) in body.context_params.iter().enumerate() {
        check_pat!(pat_id, format!("context_params[{i}]"));
    }
    for (i, &value) in body.annotation_values.iter().enumerate() {
        check_expr!(value, format!("annotation_values[{i}]"));
    }
    for (i, &(pat_id, default)) in body.param_defaults.iter().enumerate() {
        check_pat!(pat_id, format!("param_defaults[{i}]"));
        check_expr!(default, format!("param_defaults[{i}]"));
    }

    // Kotlin properties, constructor delegations, and side tables
    for (i, &binding) in body.properties.iter().enumerate() {
        check_binding!(binding, format!("properties[{i}]"));
    }
    for (i, pair) in body.properties.windows(2).enumerate() {
        let [a, b] = pair else { continue };
        let len = body.bindings.len();
        if (a.into_raw().into_u32() as usize) < len && (b.into_raw().into_u32() as usize) < len {
            let key_a = (body.bindings[*a].name.as_str(), *a);
            let key_b = (body.bindings[*b].name.as_str(), *b);
            if key_a > key_b {
                violations.push(format!(
                    "properties[{i}..={}]: not sorted by (name, binding) ({key_a:?} > {key_b:?})",
                    i + 1
                ));
            }
        }
    }
    for (i, &binding) in body.constructor_properties.iter().enumerate() {
        check_binding!(binding, format!("constructor_properties[{i}]"));
    }
    for (i, &binding) in body.lateinit_locals.iter().enumerate() {
        check_binding!(binding, format!("lateinit_locals[{i}]"));
    }
    if let Some(field) = body.backing_field {
        check_binding!(field, "backing_field");
    }
    for (i, (call, _)) in body.constructor_delegations.iter().enumerate() {
        check_expr!(*call, format!("constructor_delegations[{i}]"));
    }
    for (i, expr_id) in body.for_update_exprs.iter().enumerate() {
        check_expr!(expr_id, format!("for_update_exprs[{i}]"));
    }
    for (i, expr_id) in body.loop_condition_tests.iter().enumerate() {
        check_expr!(expr_id, format!("loop_condition_tests[{i}]"));
    }
    for (i, expr_id) in body.statement_exprs.iter().enumerate() {
        check_expr!(expr_id, format!("statement_exprs[{i}]"));
    }
    for (binding, &stmt_id) in body.local_declarations.iter() {
        check_binding!(binding, format!("local_declarations[{binding:?}]"));
        check_stmt!(stmt_id, format!("local_declarations[{binding:?}]"));
    }

    // Walk all expressions
    for (expr_id, expr) in body.exprs.iter() {
        let ctx = format!("expr[{expr_id:?}]");
        match expr {
            Expr::Missing
            | Expr::Literal(_)
            | Expr::Path(_)
            | Expr::This { .. }
            | Expr::Super { .. }
            | Expr::ClassLiteral(_)
            | Expr::ClassRef(ClassRefTarget::Type(_)) => {}
            Expr::LocalRef(b) => check_binding!(*b, ctx),
            Expr::Call {
                receiver,
                args,
                outer,
                ..
            } => {
                if let Some(o) = outer {
                    check_expr!(*o, ctx);
                }
                if let Some(r) = receiver {
                    check_expr!(*r, ctx);
                }
                for &a in args.iter() {
                    check_expr!(a, ctx);
                }
            }
            Expr::FieldAccess { receiver, .. } => check_expr!(*receiver, ctx),
            Expr::Index { base, index } => {
                check_expr!(*base, ctx);
                check_expr!(*index, ctx);
            }
            Expr::MethodRef { receiver, .. } => {
                if let Some(r) = receiver {
                    check_expr!(*r, ctx);
                }
            }
            Expr::BinaryOp { lhs, rhs, .. }
            | Expr::Assign {
                target: lhs,
                value: rhs,
            }
            | Expr::CompoundAssign {
                target: lhs,
                value: rhs,
                ..
            }
            | Expr::Elvis {
                expr: lhs,
                fallback: rhs,
            }
            | Expr::Synchronized {
                lock: lhs,
                body: rhs,
            } => {
                check_expr!(*lhs, ctx);
                check_expr!(*rhs, ctx);
            }
            Expr::SafeCall { receiver, call } => {
                check_expr!(*receiver, ctx);
                check_expr!(*call, ctx);
                if (call.into_raw().into_u32() as usize) < body.exprs.len()
                    && body.safe_selector(*receiver, *call).is_none()
                {
                    violations.push(format!(
                        "{ctx}: SafeCall target {call:?} must be Call or FieldAccess on its receiver {receiver:?}, or an invoke call that passes it first"
                    ));
                }
            }
            Expr::UnaryOp { expr: e, .. }
            | Expr::Throw(e)
            | Expr::NotNullAssert(e)
            | Expr::Spread(e)
            | Expr::Yield { value: e }
            | Expr::Cast { expr: e, .. }
            | Expr::PreIncrement { target: e }
            | Expr::PreDecrement { target: e }
            | Expr::PostIncrement { target: e }
            | Expr::PostDecrement { target: e } => {
                check_expr!(*e, ctx);
            }
            Expr::TypeCheck {
                expr: e,
                binding,
                pattern,
                ..
            } => {
                check_expr!(*e, ctx);
                if let Some(b) = binding {
                    check_binding!(*b, ctx);
                }
                if let Some(p) = pattern {
                    check_pat!(*p, ctx);
                }
            }
            Expr::If {
                condition,
                then_branch,
                else_branch,
            } => {
                check_expr!(*condition, ctx);
                check_expr!(*then_branch, ctx);
                if let Some(e) = else_branch {
                    check_expr!(*e, ctx);
                }
            }
            Expr::Loop {
                body: b,
                step,
                label,
            } => {
                check_expr!(*b, ctx);
                if let Some(s) = step {
                    check_expr!(*s, ctx);
                }
                if let Some(l) = label {
                    check_label!(*l, ctx);
                }
            }
            Expr::Break { label, value } => {
                if let Some(l) = label {
                    check_label!(*l, ctx);
                }
                if let Some(v) = value {
                    check_expr!(*v, ctx);
                }
            }
            Expr::Continue { label }
            | Expr::Return {
                target: label,
                value: None,
            } => {
                if let Some(l) = label {
                    check_label!(*l, ctx);
                }
            }
            Expr::Return {
                value: Some(v),
                target,
            } => {
                check_expr!(*v, ctx);
                if let Some(l) = target {
                    check_label!(*l, ctx);
                }
            }
            Expr::Block { stmts, tail, label } => {
                for &s in stmts.iter() {
                    check_stmt!(s, ctx);
                }
                if let Some(t) = tail {
                    check_expr!(*t, ctx);
                }
                if let Some(l) = label {
                    check_label!(*l, ctx);
                }
            }
            Expr::Match {
                scrutinee, arms, ..
            } => {
                check_expr!(*scrutinee, ctx);
                for arm in arms.iter() {
                    check_pat!(arm.pat, ctx);
                    if let Some(g) = arm.guard {
                        check_expr!(g, ctx);
                    }
                    check_expr!(arm.body, ctx);
                }
            }
            Expr::New { args, outer, .. } => {
                if let Some(o) = outer {
                    check_expr!(*o, ctx);
                }
                for &a in args.iter() {
                    check_expr!(a, ctx);
                }
            }
            Expr::ArrayNew {
                dimensions,
                initializer,
                ..
            } => {
                for &a in dimensions.iter().chain(initializer.iter()) {
                    check_expr!(a, ctx);
                }
            }
            Expr::NewAnonymous { args, outer, .. } => {
                if let Some(o) = outer {
                    check_expr!(*o, ctx);
                }
                for &a in args.iter() {
                    check_expr!(a, ctx);
                }
            }
            Expr::ArrayInit { elements: args, .. } | Expr::StringConcat(args) => {
                for &a in args.iter() {
                    check_expr!(a, ctx);
                }
            }
            Expr::WhenIn {
                subject, container, ..
            } => {
                check_expr!(*subject, ctx);
                check_expr!(*container, ctx);
            }
            Expr::Lambda {
                params,
                body: b,
                label,
                signature,
                ..
            } => {
                for &p in params.iter() {
                    check_pat!(p, ctx);
                }
                if let Some(l) = label {
                    check_label!(*l, ctx);
                }
                if let Some(sig) = signature {
                    for &(pat_id, _) in &sig.context_params {
                        check_pat!(pat_id, ctx);
                    }
                    for &(pat_id, default) in sig.param_defaults.iter() {
                        check_pat!(pat_id, ctx);
                        check_expr!(default, ctx);
                    }
                    if let Some(v) = sig.vararg {
                        check_pat!(v, ctx);
                    }
                }
                check_expr!(*b, ctx);
            }
            Expr::Assert { condition, message } => {
                check_expr!(*condition, ctx);
                if let Some(m) = message {
                    check_expr!(*m, ctx);
                }
            }
            Expr::ForEach { source, .. } => check_expr!(*source, ctx),
            Expr::Try {
                body: b,
                catches,
                finally,
                resource,
            } => {
                check_expr!(*b, ctx);
                if let Some(r) = resource {
                    check_binding!(*r, ctx);
                }
                for c in catches.iter() {
                    check_binding!(c.binding, ctx);
                    check_expr!(c.body, ctx);
                }
                if let Some(f) = finally {
                    check_expr!(*f, ctx);
                }
            }
            Expr::Annotated {
                expr: e,
                annotations,
            } => {
                check_expr!(*e, ctx);
                for ann in annotations.iter() {
                    for &arg in ann.arguments.iter() {
                        check_expr!(arg, ctx);
                    }
                }
            }
            Expr::ClassRef(ClassRefTarget::Expr(e)) => {
                check_expr!(*e, ctx);
            }
        }
    }

    // Walk all statements
    for (stmt_id, stmt) in body.stmts.iter() {
        let ctx = format!("stmt[{stmt_id:?}]");
        match stmt {
            Stmt::Let {
                pat,
                initializer,
                delegate,
                ..
            } => {
                check_pat!(*pat, ctx);
                if let Some(i) = initializer {
                    check_expr!(*i, ctx);
                }
                if let Some(d) = delegate {
                    check_expr!(*d, ctx);
                }
            }
            Stmt::Expr(e) => check_expr!(*e, ctx),
        }
    }

    // Walk all patterns
    for (pat_id, pat) in body.pats.iter() {
        let ctx = format!("pat[{pat_id:?}]");
        match pat {
            Pat::Missing | Pat::Wild => {}
            Pat::Bind { binding, subpat } => {
                check_binding!(*binding, ctx);
                if let Some(s) = subpat {
                    check_pat!(*s, ctx);
                }
            }
            Pat::Literal(e) => check_expr!(*e, ctx),
            Pat::TypeTest { binding, .. } => {
                if let Some(b) = binding {
                    check_binding!(*b, ctx);
                }
            }
            Pat::Destructure { fields, .. } => {
                for &f in fields.iter() {
                    check_pat!(f, ctx);
                }
            }
            Pat::Or(pats) => {
                for &p in pats.iter() {
                    check_pat!(p, ctx);
                }
            }
        }
    }

    // Walk all bindings for annotation argument expressions
    for (binding_id, binding) in body.bindings.iter() {
        let ctx = format!("binding[{binding_id:?}]");
        for ann in binding.annotations.iter() {
            for &arg in ann.arguments.iter() {
                check_expr!(arg, ctx);
            }
        }
    }

    violations
}

#[cfg(test)]
mod tests {
    use la_arena::{Idx, RawIdx};
    use smol_str::SmolStr;

    use crate::{Binding, Body};

    use super::validate_body;

    #[test]
    fn validate_body_catches_out_of_bounds_constructor_property() {
        let bad = Idx::from_raw(RawIdx::from_u32(7));
        let body: Body<'static> = Body {
            constructor_properties: Box::new([bad]),
            ..Body::default()
        };

        let violations = validate_body(&body);
        assert!(
            violations
                .iter()
                .any(|v| v.contains("constructor_properties[0]")),
            "expected constructor_properties violation, got: {violations:?}"
        );

        // Also check unsorted properties and out-of-bounds property_named safety.
        let mut prop_body: Body<'static> = Body::default();
        let b_second = prop_body.bindings.alloc(Binding {
            name: SmolStr::new_inline("zProp"),
            is_mutable: false,
            annotations: Box::new([]),
        });
        let b_first = prop_body.bindings.alloc(Binding {
            name: SmolStr::new_inline("aProp"),
            is_mutable: false,
            annotations: Box::new([]),
        });
        prop_body.properties = Box::new([b_second, b_first]);
        let prop_violations = validate_body(&prop_body);
        assert!(
            prop_violations
                .iter()
                .any(|v| v.contains("properties[0..=1]")),
            "expected unsorted properties violation, got: {prop_violations:?}"
        );

        let oob_prop_body: Body<'static> = Body {
            properties: Box::new([bad]),
            ..Body::default()
        };
        assert_eq!(oob_prop_body.property_named("anything"), None);
    }
}
