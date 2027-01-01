// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type inference stage for the gold writer.

use std::fmt::Write;

use vlie_core::Language;
use vlie_declaration_types::ItemLoc;
use vlie_diagnostics::Diagnostic;
use vlie_hir_queries::{Body, BodySourceMap, Expr, FunctionLoc, InferenceResult};
use vlie_inference_bodies::inference;
use vlie_item_tree::Item;
use vlie_salsa::{FileId, SourceFile, TestDb, TypeId};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

// ── Public entry point ──────────────────────────────────────────────────────

/// Run type inference for all functions/methods in the primary file.
///
/// Returns the collected inference diagnostics and the formatted sections
/// (`## Inference: label` for each function).
pub fn run(
    db: &TestDb,
    sf: SourceFile,
    file_id: FileId,
    _language: Language,
    source: &str,
) -> (Vec<Diagnostic>, Vec<String>) {
    let tree = vlie_item_tree::queries::item_tree(db.db(), sf);
    let mut diags: Vec<Diagnostic> = Vec::new();
    let mut sections: Vec<String> = Vec::new();

    for (top_idx, item) in tree.items.iter().enumerate() {
        match item {
            Item::Class(cls) => {
                let cls_name = cls
                    .name
                    .as_ref()
                    .map(|n| n.as_str().to_string())
                    .unwrap_or_else(|| "<anon>".into());
                for (member_idx, member) in cls.members.iter().enumerate() {
                    if member.is_generated() {
                        continue;
                    }
                    let Some(fn_name) = member.type_param_owner_name() else {
                        continue;
                    };
                    let func = FunctionLoc::of_member(
                        db.db(),
                        file_id,
                        ItemLoc::top_level(top_idx as u32),
                        member_idx as u32,
                    );
                    let bwsm = vlie_hir_queries::function_body(db.db(), func);
                    let result = inference(db.db(), func);
                    diags.extend(
                        result.diagnostics_at(vlie_hir_queries::body_base_offset(db.db(), func)),
                    );
                    sections.push(format_inference_section(
                        db.db(),
                        &format!("{cls_name}.{fn_name}"),
                        &result,
                        &bwsm.body,
                        &bwsm.source_map,
                        source,
                        vlie_hir_queries::body_base_offset(db.db(), func),
                    ));
                }
            }
            Item::Function(f) => {
                let func =
                    FunctionLoc::of_member(db.db(), file_id, ItemLoc::top_level(top_idx as u32), 0);
                let bwsm = vlie_hir_queries::function_body(db.db(), func);
                let result = inference(db.db(), func);
                diags.extend(
                    result.diagnostics_at(vlie_hir_queries::body_base_offset(db.db(), func)),
                );
                sections.push(format_inference_section(
                    db.db(),
                    f.name.as_str(),
                    &result,
                    &bwsm.body,
                    &bwsm.source_map,
                    source,
                    vlie_hir_queries::body_base_offset(db.db(), func),
                ));
            }
            _ => {}
        }
    }

    (diags, sections)
}

// ── Formatting helpers (ported from vlie-inference-bodies/tests/common/mod.rs) ─────────

fn format_inference_section<'db>(
    db: &'db dyn vlie_salsa::Db,
    label: &str,
    result: &InferenceResult<'db>,
    body: &Body<'db>,
    source_map: &BodySourceMap<'db>,
    source: &str,
    body_base: rowan::TextSize,
) -> String {
    let mut s = String::new();
    writeln!(s, "\n## Inference: {label}").expect("rendering gold text into a String");

    let mut rows: Vec<_> = result.expr_types.iter().collect();
    rows.sort_by_key(|(id, _)| id.into_raw().into_u32());

    if rows.is_empty() {
        writeln!(s, "  (no expressions)").expect("rendering gold text into a String");
        return s;
    }

    for (id, ty) in &rows {
        let range = source_map
            .expr_source(*id)
            .and_then(|o| o.as_ref())
            .map(|p| p.file_range(body_base));
        let (range_str, snippet) = match range {
            Some(r) => (
                format!("{}..{}", u32::from(r.start()), u32::from(r.end())),
                format!("{:?}", source_snippet(source, r)),
            ),
            None => ("<no range>".into(), "<?>".into()),
        };
        let expr_kind = expr_kind_name(&body.exprs[*id]);
        let ty_str = format_type(*ty, db);
        writeln!(
            s,
            "  {:<10}  {:<20}  {:<18}  {}",
            range_str, snippet, expr_kind, ty_str
        )
        .expect("rendering gold text into a String");
    }
    s
}

fn expr_kind_name<'db>(expr: &Expr<'db>) -> &'static str {
    match expr {
        Expr::Missing => "Missing",
        Expr::Literal(_) => "Literal",
        Expr::LocalRef(_) => "LocalRef",
        Expr::Path(_) => "Path",
        Expr::This { .. } => "This",
        Expr::Super { .. } => "Super",
        Expr::ClassLiteral(_) => "ClassLiteral",
        Expr::ClassRef(_) => "ClassRef",
        Expr::Call { .. } => "Call",
        Expr::FieldAccess { .. } => "FieldAccess",
        Expr::Index { .. } => "Index",
        Expr::MethodRef { .. } => "MethodRef",
        Expr::BinaryOp { .. } => "BinaryOp",
        Expr::UnaryOp { .. } => "UnaryOp",
        Expr::Assign { .. } => "Assign",
        Expr::CompoundAssign { .. } => "CompoundAssign",
        Expr::PreIncrement { .. } => "PreIncrement",
        Expr::PreDecrement { .. } => "PreDecrement",
        Expr::PostIncrement { .. } => "PostIncrement",
        Expr::PostDecrement { .. } => "PostDecrement",
        Expr::If { .. } => "If",
        Expr::Loop { .. } => "Loop",
        Expr::Assert { .. } => "Assert",
        Expr::ForEach { .. } => "ForEach",
        Expr::Break { .. } => "Break",
        Expr::Continue { .. } => "Continue",
        Expr::Return { .. } => "Return",
        Expr::Yield { .. } => "Yield",
        Expr::Throw(_) => "Throw",
        Expr::Block { .. } => "Block",
        Expr::Match { .. } => "Match",
        Expr::WhenIn { .. } => "WhenIn",
        Expr::Cast { .. } => "Cast",
        Expr::TypeCheck { .. } => "TypeCheck",
        Expr::New { .. } => "New",
        Expr::NewAnonymous { .. } => "NewAnonymous",
        Expr::ArrayNew { .. } => "ArrayNew",
        Expr::ArrayInit { .. } => "ArrayInit",
        Expr::Lambda { .. } => "Lambda",
        Expr::SafeCall { .. } => "SafeCall",
        Expr::Elvis { .. } => "Elvis",
        Expr::NotNullAssert(_) => "NotNullAssert",
        Expr::Try { .. } => "Try",
        Expr::Synchronized { .. } => "Synchronized",
        Expr::StringConcat(_) => "StringConcat",
        Expr::Spread(_) => "Spread",
        Expr::Annotated { .. } => "Annotated",
    }
}

fn source_snippet(source: &str, range: rowan::TextRange) -> &str {
    let start = u32::from(range.start()) as usize;
    let end = u32::from(range.end()) as usize;
    let bytes = source.as_bytes();
    if start >= bytes.len() || end > bytes.len() || start > end {
        return "";
    }
    let text = &source[start..end];
    if let Some(nl) = text.find('\n') {
        &text[..nl]
    } else {
        text
    }
}

pub fn format_type<'db>(ty: Type<'db>, db: &'db dyn vlie_salsa::Db) -> String {
    format_within(ty, db, &[])
}

/// [`format_type`] of a type in the bounds of the captures `within`, one of
/// which met again is a bare `capture`.
fn format_within<'db>(ty: Type<'db>, db: &'db dyn vlie_salsa::Db, within: &[Type<'db>]) -> String {
    let suffix = match ty.nullability(db) {
        Nullability::NotNull => "",
        Nullability::Nullable => "?",
        Nullability::Unknown => "!",
    };
    let kind = match ty.kind(db) {
        TypeKind::Error => "<error>".into(),
        TypeKind::Never => "Nothing".into(),
        TypeKind::IntegerLiteral(c) if c.unsigned => "UInt".into(),
        TypeKind::IntegerLiteral(_) => "Int".into(),
        TypeKind::Unit => "Unit".into(),
        TypeKind::Primitive(p) => format_primitive(*p).into(),
        TypeKind::Applied { base, args, .. } => {
            let name = format_type_id(*base, db);
            if args.is_empty() {
                name
            } else {
                let args_str: Vec<_> = args
                    .iter()
                    .map(|a| format_type_arg(a, db, within))
                    .collect();
                format!("{name}<{}>", args_str.join(", "))
            }
        }
        TypeKind::Array(elem) => format!("Array<{}>", format_within(*elem, db, within)),
        TypeKind::Function {
            params,
            ret,
            suspend,
            ..
        } => {
            let ps: Vec<_> = params
                .iter()
                .map(|p| format_within(*p, db, within))
                .collect();
            let prefix = if *suspend { "suspend " } else { "" };
            format!(
                "{prefix}({}) -> {}",
                ps.join(", "),
                format_within(*ret, db, within)
            )
        }
        TypeKind::Intersection(parts) => {
            let ps: Vec<_> = parts
                .iter()
                .map(|p| format_within(*p, db, within))
                .collect();
            ps.join(" & ")
        }
        TypeKind::Flexible { lower, .. } => format!("{}!", format_within(*lower, db, within)),
        TypeKind::TypeParam { index, .. } => format!("T{index}"),
        TypeKind::InferVar { .. } => "<postponed>".into(),
        TypeKind::Captured { .. } if within.contains(&ty) => "capture".into(),
        TypeKind::Captured { upper, .. } => {
            let upper = ty.captured_upper(db).unwrap_or(*upper);
            let within = [within, &[ty]].concat();
            format!("capture of {}", format_within(upper, db, &within))
        }
    };
    format!("{kind}{suffix}")
}

fn format_type_arg<'db>(
    arg: &TypeArg<'db>,
    db: &'db dyn vlie_salsa::Db,
    within: &[Type<'db>],
) -> String {
    match arg {
        TypeArg::Invariant(t) => format_within(*t, db, within),
        TypeArg::Covariant(t) => format!("out {}", format_within(*t, db, within)),
        TypeArg::Contravariant(t) => format!("in {}", format_within(*t, db, within)),
        TypeArg::Star => "*".into(),
    }
}

fn format_type_id<'db>(tid: TypeId<'db>, db: &'db dyn vlie_salsa::Db) -> String {
    let fqn = tid.fqn(db);
    fqn.class_path
        .last()
        .map(|s| s.to_string())
        .unwrap_or_else(|| "<empty>".into())
}

fn format_primitive(p: PrimitiveType) -> &'static str {
    match p {
        PrimitiveType::Boolean => "Boolean",
        PrimitiveType::Byte => "Byte",
        PrimitiveType::Short => "Short",
        PrimitiveType::Int => "Int",
        PrimitiveType::Long => "Long",
        PrimitiveType::Float => "Float",
        PrimitiveType::Double => "Double",
        PrimitiveType::Char => "Char",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn later_body_gold_uses_file_offsets() {
        for (language, source) in [
            (
                Language::Java,
                "class C { int first() { return 1; } int later() { return 42; } }",
            ),
            (Language::Kotlin, "fun first() = 1\nfun later() = 42"),
        ] {
            let mut db = TestDb::new();
            let (file, id) = db.add_file_lang(source, language);
            db.seal_workspace();
            let (_, sections) = run(&db, file, id, language, source);
            let section = sections
                .iter()
                .find(|section| section.contains("later"))
                .expect("later inference");
            let end = source.find("42").unwrap() + 2;
            assert!(
                section.lines().any(|line| {
                    line.contains(&format!("..{end}"))
                        && line.contains("42")
                        && line.contains("Literal")
                }),
                "{section}"
            );
            let (_, hir) = crate::hir::run(&db, file, language);
            let section = hir
                .iter()
                .find(|section| section.contains("## HIR") && section.contains("later"))
                .expect("later HIR");
            assert!(section.contains(&format!("..{end}, kind:")), "{section}");
        }
    }
}
