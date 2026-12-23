// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! HIR body/scope formatting for snapshot comparison.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap fails the test"
)]

use std::fmt::{Debug, Write};

use vlie_hir::{Body, BodySourceMap, Expr, Pat, Stmt};

pub fn format_body<'db>(body: &Body<'db>, source_map: &BodySourceMap<'db>) -> String {
    let mut s = String::new();

    writeln!(s, "Body {{").unwrap();
    writeln!(s, "  params: {:?}", body.params).unwrap();

    if !body.bindings.is_empty() {
        writeln!(s, "  bindings: [").unwrap();
        for (id, binding) in body.bindings.iter() {
            let ptr = source_map.binding_map_back.get(id);
            let ptr_str = ptr.map(|p| format!(" @{:?}", p)).unwrap_or_default();
            writeln!(s, "    {:?} = {:?}{}", id, binding.name, ptr_str).unwrap();
        }
        writeln!(s, "  ]").unwrap();
    }

    if !body.labels.is_empty() {
        writeln!(s, "  labels: [").unwrap();
        for (id, label) in body.labels.iter() {
            writeln!(s, "    {:?} = {:?}", id, label.name).unwrap();
        }
        writeln!(s, "  ]").unwrap();
    }

    if !body.pats.is_empty() {
        writeln!(s, "  pats: [").unwrap();
        for (id, pat) in body.pats.iter() {
            let ptr = source_map.pat_map_back.get(id);
            let ptr_str = ptr.map(|p| format!(" @{:?}", p)).unwrap_or_default();
            writeln!(s, "    {:?} = {:?}{}", id, PatDebug(pat), ptr_str).unwrap();
        }
        writeln!(s, "  ]").unwrap();
    }

    if !body.stmts.is_empty() {
        writeln!(s, "  stmts: [").unwrap();
        for (id, stmt) in body.stmts.iter() {
            let ptr = source_map.stmt_map_back.get(id);
            let ptr_str = ptr.map(|p| format!(" @{:?}", p)).unwrap_or_default();
            writeln!(s, "    {:?} = {:?}{}", id, StmtDebug(stmt), ptr_str).unwrap();
        }
        writeln!(s, "  ]").unwrap();
    }

    if !body.exprs.is_empty() {
        writeln!(s, "  exprs: [").unwrap();
        for (id, expr) in body.exprs.iter() {
            let ptr = source_map.expr_map_back.get(id);
            let ptr_str = ptr.map(|p| format!(" @{:?}", p)).unwrap_or_default();
            writeln!(s, "    {:?} = {:?}{}", id, ExprDebug(expr), ptr_str).unwrap();
        }
        writeln!(s, "  ]").unwrap();
    }

    writeln!(s, "  body_expr: {:?}", body.body_expr).unwrap();

    if !body.local_classes.is_empty() {
        writeln!(s, "  local_classes: [").unwrap();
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
            .unwrap();
        }
        writeln!(s, "  ]").unwrap();
    }

    writeln!(s, "}}").unwrap();

    s
}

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
            Pat::Path(p) => write!(f, "Pat::Path({:?})", p),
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
                ..
            } => {
                write!(f, "Expr::Call(")?;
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
                ..
            } => {
                write!(
                    f,
                    "Expr::TypeCheck({:?}, {:?}, negated: {}, binding: {:?})",
                    expr, target_type, negated, binding
                )
            }
            Expr::New {
                type_ref,
                args,
                type_args,
                outer,
                diamond,
            } => {
                write!(f, "Expr::New({:?}, {:?}, {:?}", type_ref, args, type_args)?;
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
            Expr::SuspendPoint(id) => write!(f, "Expr::SuspendPoint({:?})", id),
            Expr::Dynamic(id) => write!(f, "Expr::Dynamic({:?})", id),
            Expr::Opaque { expr, repr } => {
                write!(f, "Expr::Opaque({:?}, {:?})", expr, repr)
            }
            Expr::Foreign(ptr) => write!(f, "Expr::Foreign({:?})", ptr),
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
