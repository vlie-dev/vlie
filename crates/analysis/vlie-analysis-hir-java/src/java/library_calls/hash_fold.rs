// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J54006 `ManualHashCombination`: a `hashCode()` that folds field hashes by
//! hand.

use rowan::TextRange;
use vlie_item_tree::MemberItem;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, TypeName};
use vlie_hir_queries::{BinaryOp, DefKind, Expr, ExprId, LiteralKind, Pat, Stmt, StmtId};
use vlie_type_model::{PrimitiveType, TypeKind};

use super::tables::{OBJECT_HASH_CODE, OBJECTS_HASH_CODE, WRAPPER_HASH_CODE};
use super::{own_range, primitive_of, resolved, same_variable, text, trimmed};
use crate::HirContext;

/// The statements of the body's top block: its statements, then its tail.
enum Step<'db> {
    Stmt(StmtId<'db>),
    Tail(ExprId<'db>),
}

/// J54006: a `hashCode()` that is `int result = ...;`, one
/// `result = 31 * result + <field hash>;` per further field, and
/// `return result;`, and nothing else.
pub(super) fn manual_hash_combination(cx: &HirContext<'_, '_>) -> Option<Diagnostic> {
    let db = cx.db();
    let func = cx.func();
    if func.inner_path(db).is_some() {
        return None;
    }
    let tree = vlie_item_tree::queries::item_tree(db, cx.file());
    let Some(MemberItem::Method(method)) = func.class_member(db, tree) else {
        return None;
    };
    if method.name.as_str() != "hashCode"
        || !method.params.is_empty()
        || method.modifiers.contains(vlie_item_tree::Modifiers::STATIC)
    {
        return None;
    }
    let Expr::Block { stmts, tail, .. } = cx.expr(cx.body().body_expr?) else {
        return None;
    };
    let steps: Vec<Step<'_>> = stmts
        .iter()
        .map(|&s| Step::Stmt(s))
        .chain(tail.map(Step::Tail))
        .collect();
    let (first, rest) = steps.split_first()?;
    let (last, folds) = rest.split_last()?;

    // `int result = <literal or first field hash>;`
    let Step::Stmt(first_stmt) = first else {
        return None;
    };
    let Stmt::Let {
        pat,
        initializer: Some(initial),
        ..
    } = cx.stmt(*first_stmt)
    else {
        return None;
    };
    let Pat::Bind {
        binding,
        subpat: None,
    } = cx.body().pats[*pat]
    else {
        return None;
    };
    if cx
        .inference()
        .binding_types
        .get(binding)
        .is_none_or(|ty| !matches!(ty.kind(db), TypeKind::Primitive(PrimitiveType::Int)))
    {
        return None;
    }
    let mut fields = Vec::new();
    if !matches!(cx.expr(*initial), Expr::Literal(l) if matches!(l.kind, LiteralKind::Int(_))) {
        fields.push(field_hash(cx, *initial)?);
    }

    // `result = 31 * result + <field hash>;`
    for step in folds {
        let Step::Stmt(stmt) = step else { return None };
        let Stmt::Expr(assign) = cx.stmt(*stmt) else {
            return None;
        };
        let Expr::Assign { target, value } = cx.expr(*assign) else {
            return None;
        };
        if !is_local(cx, *target, binding) {
            return None;
        }
        fields.push(field_hash(cx, folded_term(cx, *value, binding)?)?);
    }
    if fields.len() < 2 {
        return None;
    }

    // `return result;`
    let returned = match last {
        Step::Tail(tail) => *tail,
        Step::Stmt(stmt) => match cx.stmt(*stmt) {
            Stmt::Expr(expr) => *expr,
            Stmt::Let { .. } => return None,
        },
    };
    let Expr::Return {
        value: Some(value), ..
    } = cx.expr(returned)
    else {
        return None;
    };
    if !is_local(cx, *value, binding) {
        return None;
    }

    let declarator = trimmed(cx, cx.stmt_range(*first_stmt)?)?.start();
    let end = match last {
        Step::Tail(tail) => own_range(cx, *tail)?.end(),
        Step::Stmt(stmt) => trimmed(cx, cx.stmt_range(*stmt)?)?.end(),
    };
    let reported = TextRange::new(declarator, end);
    // An annotated declaration's start isn't in the statement's range, so
    // the report carries no rewrite.
    let fix = declaration_start(cx, declarator).and_then(|start| {
        super::rewrite(
            cx,
            TextRange::new(start, end),
            format!("return Objects.hash({});", fields.join(", ")),
            "Call 'Objects.hash' (allocates an array and boxes primitive fields)",
            vec![TypeName {
                at: "return ".len() as u32,
                fqn: "java.util.Objects".into(),
                import: true,
            }],
        )
    });
    Some(super::with_fix(
        Diagnostic::with_args(
            DiagnosticKind::ManualHashCombination,
            reported,
            [fields.len().to_string().into()],
        ),
        fix,
    ))
}

/// Where the declaration whose declarator starts at `declarator` begins: the
/// range of a local variable statement holds the declarator, so its modifiers
/// and type, `final int`, lie before it.
fn declaration_start(
    cx: &HirContext<'_, '_>,
    declarator: rowan::TextSize,
) -> Option<rowan::TextSize> {
    let content = cx.file().content(cx.db());
    let mut start = usize::from(declarator);
    while let Some(before) = content.get(..start).map(str::trim_end) {
        let word_start = before
            .trim_end_matches(|c: char| c.is_alphanumeric() || c == '_' || c == '$')
            .len();
        if !matches!(&before[word_start..], "int" | "var" | "final") {
            break;
        }
        start = word_start;
    }
    // The declaration follows a statement or a block boundary; an annotation
    // or any other modifier lies before it otherwise.
    let boundary = content
        .get(..start)
        .map(str::trim_end)
        .and_then(|head| head.chars().next_back());
    matches!(boundary, Some(';' | '{' | '}')).then_some(())?;
    u32::try_from(start).ok().map(rowan::TextSize::from)
}

/// Whether `id` reads the local `binding`.
fn is_local<'db>(
    cx: &HirContext<'_, 'db>,
    id: ExprId<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
) -> bool {
    match cx.expr(id) {
        Expr::LocalRef(b) => *b == binding,
        Expr::Path(_) => matches!(
            cx.path_resolution(id),
            Some(def) if matches!(def.kind, DefKind::Local { binding: b, .. } if b == binding)
        ),
        _ => false,
    }
}

/// The field hash `value` adds to `31 * result`, in
/// `31 * result + term`, `result * 31 + term` and `term + 31 * result`.
fn folded_term<'db>(
    cx: &HirContext<'_, 'db>,
    value: ExprId<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
) -> Option<ExprId<'db>> {
    let Expr::BinaryOp {
        lhs,
        rhs,
        op: BinaryOp::Add,
    } = cx.expr(value)
    else {
        return None;
    };
    let scaled = |id: ExprId<'db>| -> bool {
        let Expr::BinaryOp {
            lhs,
            rhs,
            op: BinaryOp::Mul,
        } = cx.expr(id)
        else {
            return false;
        };
        let is_31 = |id: ExprId<'db>| matches!(cx.expr(id), Expr::Literal(l) if matches!(l.kind, LiteralKind::Int(31)));
        (is_31(*lhs) && is_local(cx, *rhs, binding)) || (is_local(cx, *lhs, binding) && is_31(*rhs))
    };
    if scaled(*lhs) {
        Some(*rhs)
    } else if scaled(*rhs) {
        Some(*lhs)
    } else {
        None
    }
}

/// Whether `id` names a field of the class: alone or through `this`.
fn is_field<'db>(cx: &HirContext<'_, 'db>, id: ExprId<'db>) -> bool {
    match cx.expr(id) {
        Expr::Path(path) => {
            path.segments.len() == 1
                && matches!(cx.path_resolution(id), Some(def) if matches!(def.kind, DefKind::Field(_)))
        }
        Expr::FieldAccess { receiver, .. } => {
            matches!(cx.expr(*receiver), Expr::This { qualifier: None })
                && matches!(cx.field_resolution(id), Some(def) if matches!(def.kind, DefKind::Field(_)))
        }
        _ => false,
    }
}

/// The field a term of a hand-written `hashCode` hashes, as `Objects.hash`
/// would be given it: `f.hashCode()`, `f == null ? 0 : f.hashCode()`,
/// `Objects.hashCode(f)`, `Integer.hashCode(f)` and a bare `int` field.
/// Anything else, such as `Arrays.hashCode(a)` of an array field or a shift
/// of a `long`, returns `None`, so `Objects.hash` would not hash the same
/// way and the method stays silent.
fn field_hash<'db>(cx: &HirContext<'_, 'db>, term: ExprId<'db>) -> Option<String> {
    let field = match cx.expr(term) {
        Expr::Call {
            receiver: Some(receiver),
            method_name,
            args,
            ..
        } if method_name == "hashCode" && args.is_empty() => {
            resolved(cx, term, OBJECT_HASH_CODE)?;
            *receiver
        }
        Expr::Call { args, .. } => {
            let [field] = args.as_ref() else { return None };
            resolved(cx, term, OBJECTS_HASH_CODE)
                .or_else(|| resolved(cx, term, WRAPPER_HASH_CODE))?;
            *field
        }
        Expr::If {
            condition,
            then_branch,
            else_branch: Some(else_branch),
        } => null_guarded(cx, *condition, *then_branch, *else_branch)?,
        Expr::Path(_) | Expr::FieldAccess { .. } => {
            let narrow = matches!(
                primitive_of(cx, term)?,
                PrimitiveType::Int
                    | PrimitiveType::Short
                    | PrimitiveType::Byte
                    | PrimitiveType::Char
            );
            if !narrow {
                return None;
            }
            term
        }
        _ => return None,
    };
    is_field(cx, field).then(|| text(cx, field)).flatten()
}

/// The field `f` of `f != null ? f.hashCode() : 0` or
/// `f == null ? 0 : f.hashCode()`.
fn null_guarded<'db>(
    cx: &HirContext<'_, 'db>,
    condition: ExprId<'db>,
    then_branch: ExprId<'db>,
    else_branch: ExprId<'db>,
) -> Option<ExprId<'db>> {
    let Expr::BinaryOp { lhs, rhs, op } = cx.expr(condition) else {
        return None;
    };
    let is_null = |id| matches!(cx.expr(id), Expr::Literal(l) if l.kind == LiteralKind::Null);
    let is_zero =
        |id| matches!(cx.expr(id), Expr::Literal(l) if matches!(l.kind, LiteralKind::Int(0)));
    let checked = if is_null(*rhs) {
        *lhs
    } else if is_null(*lhs) {
        *rhs
    } else {
        return None;
    };
    let (hashed, zero) = match op {
        BinaryOp::Ne => (then_branch, else_branch),
        BinaryOp::Eq => (else_branch, then_branch),
        _ => return None,
    };
    let Expr::Call {
        receiver: Some(receiver),
        method_name,
        args,
        ..
    } = cx.expr(hashed)
    else {
        return None;
    };
    if method_name != "hashCode" || !args.is_empty() || !is_zero(zero) {
        return None;
    }
    resolved(cx, hashed, OBJECT_HASH_CODE)?;
    same_variable(cx, checked, *receiver).then_some(checked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    #[test]
    fn declaration_start_handles_multibyte_utf8_punctuation_before_int() {
        let source = "class C {\n    int a, b;\n    public int hashCode() {\n        // note —\n        int result = 1;\n        result = 31 * result + a;\n        result = 31 * result + b;\n        return result;\n    }\n}\n";
        let (mut db, file) = TestDb::single_java(source);
        db.seal_workspace();
        let hash_code = vlie_hir_queries::file_functions(db.db(), file)[0];
        let bwsm = vlie_hir_queries::function_body(db.db(), hash_code);
        let infer = vlie_inference_bodies::inference(db.db(), hash_code);
        let shared = crate::HirFileContext::new(db.db(), file);
        let cx = HirContext::new(
            db.db(),
            hash_code,
            &shared,
            &bwsm,
            &infer,
            HirContext::cached_graph,
        );
        let declarator = rowan::TextSize::try_from(source.find("result = 1").unwrap()).unwrap();
        // Multi-byte punctuation before `int` must not panic on a char boundary;
        // the comment preceding the declaration is not a `{`/`;` boundary so
        // `declaration_start` declines to rewrite.
        assert!(declaration_start(&cx, declarator).is_none());
    }
}
