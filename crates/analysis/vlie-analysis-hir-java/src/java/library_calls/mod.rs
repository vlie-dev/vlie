// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Theme 54 (SPC-1854): Java calls to the JDK that a single JDK method
//! already answers. Each rule recognizes the call by the method `vlie-inference-bodies`
//! resolved it to, through the JDK method table, and reads the boxing of its
//! operands from the inferred types, so a user class that spells the same
//! names never matches.
//!
//! - J54001 `TemporaryObjectOnStringParse`: `Integer.valueOf(s).intValue()`.
//! - J54002 `TemporaryObjectOnToString`: `Integer.valueOf(i).toString()` and
//!   `Integer.valueOf(a).compareTo(b)`.
//! - J54003 `ManualPrimitiveHashCode`: `(int) (v ^ (v >>> 32))`.
//! - J54004 `HashOfHashCode`: `Objects.hash(x.hashCode())`.
//! - J54005 `DoubleDateComparison`: `d.before(x) || d.equals(x)`.
//! - J54006 `ManualHashCombination`: a `hashCode` that folds field hashes by
//!   `result = 31 * result + ...`.
//!
//! Every code is off by default and offers a rewrite the diagnostic carries.

use rowan::TextRange;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, TextReplacement, TypeName};
use vlie_hir_queries::{BinaryOp, DefKind, Expr, ExprId, HirNode, LiteralKind};
use vlie_type_model::{PrimitiveType, TypeKind};

use self::tables::*;
use super::jdk_methods::{JdkMethod, available, declared_below, find_resolved};
use vlie_analysis_hir_context::{HirCheck, HirContext, HirVisitor};

/// Hash accumulation recognition and replacement ranges.
pub mod hash_fold;
mod tables;

const KINDS: [DiagnosticKind; 6] = [
    DiagnosticKind::TemporaryObjectOnStringParse,
    DiagnosticKind::TemporaryObjectOnToString,
    DiagnosticKind::ManualPrimitiveHashCode,
    DiagnosticKind::HashOfHashCode,
    DiagnosticKind::DoubleDateComparison,
    DiagnosticKind::ManualHashCombination,
];

/// The theme 54 library-call check.
pub(crate) struct SimplifiableLibraryCalls;

impl HirCheck for SimplifiableLibraryCalls {
    fn name(&self) -> &'static str {
        "simplifiable-library-calls"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &KINDS
    }

    fn visitor(&self) -> Box<dyn HirVisitor> {
        Box::new(LibraryCallVisitor { enabled: None })
    }
}

/// Which of the six codes the configuration enables for the file, read once
/// per body.
#[derive(Copy, Clone)]
struct Enabled([bool; 6]);

impl Enabled {
    fn of(cx: &HirContext<'_, '_>) -> Enabled {
        let id = cx.file().file_id(cx.db());
        Enabled(KINDS.map(|kind| vlie_salsa::check_enabled(cx.db(), id, kind)))
    }

    fn has(self, kind: DiagnosticKind) -> bool {
        KINDS
            .iter()
            .position(|&k| k == kind)
            .is_some_and(|i| self.0[i])
    }
}

struct LibraryCallVisitor {
    enabled: Option<Enabled>,
}

impl LibraryCallVisitor {
    fn enabled(&mut self, cx: &HirContext<'_, '_>) -> Enabled {
        *self.enabled.get_or_insert_with(|| Enabled::of(cx))
    }
}

impl HirVisitor for LibraryCallVisitor {
    fn enter<'db>(
        &mut self,
        node: HirNode<'db>,
        cx: &HirContext<'_, 'db>,
        out: &mut Vec<Diagnostic>,
    ) {
        let HirNode::Expr(id) = node else {
            return;
        };
        let enabled = self.enabled(cx);
        let found = match cx.expr(id) {
            Expr::Call {
                receiver,
                method_name,
                args,
                ..
            } => match method_name.as_str() {
                "intValue" | "longValue" | "shortValue" | "byteValue" | "doubleValue"
                | "floatValue" | "booleanValue" => {
                    let Some(receiver) = receiver else { return };
                    enabled
                        .has(DiagnosticKind::TemporaryObjectOnStringParse)
                        .then(|| string_parse(cx, id, *receiver))
                        .flatten()
                }
                "toString" | "compareTo" => {
                    let Some(receiver) = receiver else { return };
                    enabled
                        .has(DiagnosticKind::TemporaryObjectOnToString)
                        .then(|| boxed_for_call(cx, id, *receiver, args))
                        .flatten()
                }
                "hash" => enabled
                    .has(DiagnosticKind::HashOfHashCode)
                    .then(|| hash_of_hash_code(cx, id, args))
                    .flatten(),
                _ => None,
            },
            Expr::BinaryOp {
                lhs,
                rhs,
                op: BinaryOp::Or,
            } => enabled
                .has(DiagnosticKind::DoubleDateComparison)
                .then(|| double_date_comparison(cx, id, *lhs, *rhs))
                .flatten(),
            Expr::Cast { expr, .. } => enabled
                .has(DiagnosticKind::ManualPrimitiveHashCode)
                .then(|| manual_long_hash(cx, id, *expr))
                .flatten(),
            _ => None,
        };
        out.extend(found);
    }

    fn finish(&mut self, cx: &HirContext<'_, '_>, out: &mut Vec<Diagnostic>) {
        let enabled = self.enabled(cx);
        // One run of each enabled check per body (REQ-3915).
        for kind in KINDS {
            if enabled.has(kind) {
                vlie_runtime::counters::record_check(kind);
            }
        }
        if enabled.has(DiagnosticKind::ManualHashCombination) {
            out.extend(hash_fold::manual_hash_combination(cx));
        }
    }
}

/// The table entry the call or creation `id` resolved to.
pub(super) fn resolved<'t, 'db>(
    cx: &HirContext<'_, 'db>,
    id: ExprId<'db>,
    table: &'t [JdkMethod],
) -> Option<&'t JdkMethod> {
    let def = cx
        .call_resolution(id)
        .or_else(|| cx.inference().constructor_resolution(id).copied())?;
    find_resolved(cx.db(), cx.file(), table, &def)
}

/// `range` without the whitespace around it, which the range of a node
/// holds as its trivia; `None` when a comment is part of the trivia, which a
/// rewrite of the node would not keep in place.
pub(super) fn trimmed<'db>(cx: &HirContext<'_, 'db>, range: TextRange) -> Option<TextRange> {
    let content = cx.file().content(cx.db());
    let slice = content.get(usize::from(range.start())..usize::from(range.end()))?;
    let code = slice.trim();
    if code.is_empty() || code.starts_with("//") || code.starts_with("/*") {
        return None;
    }
    let start = usize::from(range.start()) + (slice.len() - slice.trim_start().len());
    let end = start + code.len();
    Some(TextRange::new(
        u32::try_from(start).ok()?.into(),
        u32::try_from(end).ok()?.into(),
    ))
}

/// The range of the source `id` spells, with the parentheses it is written
/// in and without the trivia around it.
pub(super) fn source_range<'db>(cx: &HirContext<'_, 'db>, id: ExprId<'db>) -> Option<TextRange> {
    let range = match cx
        .source_map()
        .parenthesized_range_at(&id, vlie_hir_queries::body_base_offset(cx.db(), cx.func()))
    {
        Some(range) => range,
        None => cx.expr_diagnostic_range(id),
    };
    trimmed(cx, range)
}

/// The source text of `id`, with the parentheses it is written in.
pub(super) fn text<'db>(cx: &HirContext<'_, 'db>, id: ExprId<'db>) -> Option<String> {
    let range = source_range(cx, id)?;
    let content = cx.file().content(cx.db());
    content
        .get(usize::from(range.start())..usize::from(range.end()))
        .map(str::to_owned)
}

/// The source text of each of `args`, joined by `, `.
pub(super) fn texts<'db>(cx: &HirContext<'_, 'db>, args: &[ExprId<'db>]) -> Option<String> {
    let parts: Option<Vec<String>> = args.iter().map(|&arg| text(cx, arg)).collect();
    Some(parts?.join(", "))
}

/// The range of the expression `id` itself, which no parenthesis around it
/// widens: the text a rewrite replaces, leaving the parentheses where they
/// are.
pub(super) fn own_range<'db>(cx: &HirContext<'_, 'db>, id: ExprId<'db>) -> Option<TextRange> {
    trimmed(cx, cx.expr_diagnostic_range(id))
}

/// Whether the inferred type of `id` is a primitive.
pub(super) fn is_primitive<'db>(cx: &HirContext<'_, 'db>, id: ExprId<'db>) -> bool {
    primitive_of(cx, id).is_some()
}

pub(super) fn primitive_of<'db>(
    cx: &HirContext<'_, 'db>,
    id: ExprId<'db>,
) -> Option<PrimitiveType> {
    match cx.type_of(id)?.kind(cx.db()) {
        TypeKind::Primitive(p) => Some(*p),
        _ => None,
    }
}

/// The factory call or creation `id` is, with its arguments.
pub(super) fn factory<'t, 'a, 'db>(
    cx: &'a HirContext<'_, 'db>,
    id: ExprId<'db>,
    table: &'t [JdkMethod],
) -> Option<(&'t JdkMethod, &'a [ExprId<'db>])> {
    let (Expr::Call { args, .. } | Expr::New { args, .. }) = cx.expr(id) else {
        return None;
    };
    Some((resolved(cx, id, table)?, args))
}

/// The rewrite of `range` to `text`, or `None` when a comment lies in the
/// range, which the new text would drop.
pub(super) fn rewrite(
    cx: &HirContext<'_, '_>,
    range: TextRange,
    text: String,
    title: impl Into<smol_str::SmolStr>,
    names: Vec<TypeName>,
) -> Option<TextReplacement> {
    let content = cx.file().content(cx.db());
    let old = content.get(usize::from(range.start())..usize::from(range.end()))?;
    if old.contains("//") || old.contains("/*") {
        return None;
    }
    Some(TextReplacement {
        range,
        text: text.into(),
        title: title.into(),
        names: names.into(),
    })
}

/// `diagnostic` with `fix` attached when there is one.
pub(super) fn with_fix(diagnostic: Diagnostic, fix: Option<TextReplacement>) -> Diagnostic {
    match fix {
        Some(fix) => diagnostic.with_replacement(fix),
        None => diagnostic,
    }
}

/// A type of `java.lang` the text spells by its simple name from `at`.
pub(super) fn java_lang(at: u32, fqn: &str) -> TypeName {
    TypeName {
        at,
        fqn: fqn.into(),
        import: false,
    }
}

/// J54001: `Integer.valueOf(s).intValue()` and `new Integer(s).intValue()`
/// of any primitive wrapper.
pub(super) fn string_parse<'db>(
    cx: &HirContext<'_, 'db>,
    call: ExprId<'db>,
    receiver: ExprId<'db>,
) -> Option<Diagnostic> {
    let unboxing = resolved(cx, call, UNBOXING)?;
    let (made, args) = factory(cx, receiver, STRING_FACTORIES)?;
    // The wrapper that is built is the wrapper that is unboxed.
    if made.owner != unboxing.owner {
        return None;
    }
    let wrapper = wrapper(made.owner)?;
    let parse = wrapper.parse?;
    let range = own_range(cx, call)?;
    let fixed = format!("{}.{parse}({})", wrapper.simple, texts(cx, args)?);
    let title = format!("Call '{}.{parse}'", wrapper.simple);
    let fix = rewrite(cx, range, fixed, title, vec![java_lang(0, made.owner)]);
    Some(with_fix(
        Diagnostic::with_args(
            DiagnosticKind::TemporaryObjectOnStringParse,
            cx.expr_diagnostic_range(call),
            [wrapper.simple.into(), unboxing.name.into()],
        ),
        fix,
    ))
}

/// J54002: a primitive boxed only to call `toString()` or `compareTo`.
pub(super) fn boxed_for_call<'db>(
    cx: &HirContext<'_, 'db>,
    call: ExprId<'db>,
    receiver: ExprId<'db>,
    args: &[ExprId<'db>],
) -> Option<Diagnostic> {
    let (made, made_args) = factory(cx, receiver, PRIMITIVE_FACTORIES)?;
    let [value] = made_args else { return None };
    // A boxed argument is no primitive that is boxed only for the call.
    if !is_primitive(cx, *value) {
        return None;
    }
    let wrapper = wrapper(made.owner)?;
    let range = own_range(cx, call)?;
    let value_text = text(cx, *value)?;
    let (fixed, title, method) = if let Some(entry) = resolved(cx, call, BOXED_TO_STRING) {
        if entry.owner != made.owner || !args.is_empty() {
            return None;
        }
        (
            format!("{}.toString({value_text})", wrapper.simple),
            "Call the wrapper's static toString".to_owned(),
            "toString",
        )
    } else {
        let entry = resolved(cx, call, BOXED_COMPARE_TO)?;
        let [other] = args else { return None };
        if entry.owner != made.owner
            || matches!(
                cx.expr(*other),
                Expr::Literal(literal) if literal.kind == LiteralKind::Null
            )
        {
            return None;
        }
        (
            format!(
                "{}.compare({value_text}, {})",
                wrapper.simple,
                text(cx, *other)?
            ),
            "Call the wrapper's static compare".to_owned(),
            "compareTo",
        )
    };
    let fix = rewrite(cx, range, fixed, title, vec![java_lang(0, made.owner)]);
    Some(with_fix(
        Diagnostic::with_args(
            DiagnosticKind::TemporaryObjectOnToString,
            cx.expr_diagnostic_range(call),
            [wrapper.simple.into(), method.into()],
        ),
        fix,
    ))
}

/// Whether `a` and `b` read the same variable: the same local, or the same
/// field named alone or through `this`. No other expression is compared, so
/// the two reads cannot differ by a side effect.
pub(super) fn same_variable<'db>(cx: &HirContext<'_, 'db>, a: ExprId<'db>, b: ExprId<'db>) -> bool {
    let Some(left) = variable_identity(cx, a) else {
        return false;
    };
    variable_identity(cx, b) == Some(left)
}

/// The identity of a non-`volatile` read through the current instance or of a
/// local. A qualified path through any other receiver cannot establish the same
/// value merely because the member declaration is the same, and collapsing two
/// reads of a `volatile` field alters Java Memory Model synchronization (JLS
/// 17.4).
fn variable_identity<'db>(cx: &HirContext<'_, 'db>, expr: ExprId<'db>) -> Option<DefKind<'db>> {
    match cx.expr(expr) {
        Expr::LocalRef(binding) => Some(DefKind::Local {
            body_owner: cx.func(),
            binding: *binding,
        }),
        Expr::Path(path) if path.segments.len() == 1 => {
            let kind = cx.path_resolution(expr)?.kind;
            match kind {
                DefKind::Local { .. } => Some(kind),
                DefKind::Field(field) if !is_volatile_field(cx, field) => Some(kind),
                _ => None,
            }
        }
        Expr::FieldAccess { receiver, .. }
            if matches!(cx.expr(*receiver), Expr::This { qualifier: None }) =>
        {
            let kind = cx.field_resolution(expr)?.kind;
            match kind {
                DefKind::Field(field) if !is_volatile_field(cx, field) => Some(kind),
                _ => None,
            }
        }
        _ => None,
    }
}

fn is_volatile_field<'db>(
    cx: &HirContext<'_, 'db>,
    field: vlie_hir_queries::MemberId<'db>,
) -> bool {
    let db = cx.db();
    if let Some(members) = vlie_hir_queries::local_or_anon_members(db, field.owner) {
        return matches!(
            members.get(field.index as usize),
            Some(vlie_item_tree::MemberItem::Field(item))
                if item.modifiers.contains(vlie_item_tree::Modifiers::VOLATILE)
        );
    }
    let view = vlie_declaration_index::ClassViewKey::of_file(db, cx.file().file_id(db));
    vlie_declaration_index::type_decl_in(db, view, field.owner)
        .member(db, field.index)
        .is_some_and(|member| {
            member
                .modifiers
                .contains(vlie_item_tree::Modifiers::VOLATILE)
        })
}

/// J54003: `(int) (v ^ (v >>> 32))` of a `long` variable `v`.
pub(super) fn manual_long_hash<'db>(
    cx: &HirContext<'_, 'db>,
    cast: ExprId<'db>,
    inner: ExprId<'db>,
) -> Option<Diagnostic> {
    if primitive_of(cx, cast) != Some(PrimitiveType::Int) {
        return None;
    }
    let Expr::BinaryOp {
        lhs,
        rhs,
        op: BinaryOp::Xor,
    } = cx.expr(inner)
    else {
        return None;
    };
    let (value, shifted) = [(*lhs, *rhs), (*rhs, *lhs)]
        .into_iter()
        .find(|&(_, shifted)| is_shift_by_32(cx, shifted))?;
    let Expr::BinaryOp {
        lhs: shifted_value, ..
    } = cx.expr(shifted)
    else {
        return None;
    };
    if !same_variable(cx, value, *shifted_value)
        || primitive_of(cx, value) != Some(PrimitiveType::Long)
        || !available(cx.db(), cx.file(), LONG_HASH_CODE_SINCE)
    {
        return None;
    }
    let range = own_range(cx, cast)?;
    let fixed = format!("Long.hashCode({})", text(cx, value)?);
    let fix = rewrite(
        cx,
        range,
        fixed,
        "Call 'Long.hashCode'",
        vec![java_lang(0, "java.lang.Long")],
    );
    Some(with_fix(
        Diagnostic::new(
            DiagnosticKind::ManualPrimitiveHashCode,
            cx.expr_diagnostic_range(cast),
        ),
        fix,
    ))
}

/// Whether `id` is `x >>> 32`, the unsigned shift by 32 that brings a
/// `long`'s high half down.
pub(super) fn is_shift_by_32<'db>(cx: &HirContext<'_, 'db>, id: ExprId<'db>) -> bool {
    let Expr::BinaryOp {
        rhs,
        op: BinaryOp::UShr,
        ..
    } = cx.expr(id)
    else {
        return false;
    };
    matches!(
        cx.expr(*rhs),
        Expr::Literal(literal)
            if matches!(literal.kind, LiteralKind::Int(32) | LiteralKind::Long(32))
    )
}

/// J54004: `Objects.hash(x.hashCode())`.
pub(super) fn hash_of_hash_code<'db>(
    cx: &HirContext<'_, 'db>,
    call: ExprId<'db>,
    args: &[ExprId<'db>],
) -> Option<Diagnostic> {
    resolved(cx, call, OBJECTS_HASH)?;
    let [only] = args else { return None };
    let Expr::Call {
        method_name,
        args: inner_args,
        ..
    } = cx.expr(*only)
    else {
        return None;
    };
    if method_name != "hashCode" || !inner_args.is_empty() {
        return None;
    }
    resolved(cx, *only, OBJECT_HASH_CODE)?;
    let range = own_range(cx, call)?;
    let fix = rewrite(
        cx,
        range,
        text(cx, *only)?,
        "Remove the redundant 'Objects.hash'",
        Vec::new(),
    );
    Some(with_fix(
        Diagnostic::new(
            DiagnosticKind::HashOfHashCode,
            cx.expr_diagnostic_range(call),
        ),
        fix,
    ))
}

/// The receiver, the argument and the method name of a one-argument call
/// of a `java.util.Date` comparison.
pub(super) fn date_comparison<'db>(
    cx: &HirContext<'_, 'db>,
    id: ExprId<'db>,
) -> Option<(ExprId<'db>, ExprId<'db>, &'static str)> {
    let Expr::Call {
        receiver: Some(receiver),
        args,
        ..
    } = cx.expr(id)
    else {
        return None;
    };
    let [argument] = args.as_ref() else {
        return None;
    };
    let entry = resolved(cx, id, DATE_COMPARISONS)?;
    Some((*receiver, *argument, entry.name))
}

/// J54005: `d.before(x) || d.equals(x)` and `d.after(x) || d.equals(x)`, in
/// either order.
pub(super) fn double_date_comparison<'db>(
    cx: &HirContext<'_, 'db>,
    or: ExprId<'db>,
    lhs: ExprId<'db>,
    rhs: ExprId<'db>,
) -> Option<Diagnostic> {
    let (left_receiver, left_argument, left) = date_comparison(cx, lhs)?;
    let (right_receiver, right_argument, right) = date_comparison(cx, rhs)?;
    let (order, receiver, argument) = match (left, right) {
        ("before" | "after", "equals") => (left, left_receiver, left_argument),
        ("equals", "before" | "after") => (right, right_receiver, right_argument),
        _ => return None,
    };
    if !same_variable(cx, left_receiver, right_receiver)
        || !same_variable(cx, left_argument, right_argument)
    {
        return None;
    }
    let complement = if order == "before" { "after" } else { "before" };
    // The rewrite calls the complement, which a subclass of `Date` may
    // override; the receiver's own class decides.
    let TypeKind::Applied {
        base: receiver_class,
        ..
    } = cx.type_of(receiver)?.kind(cx.db())
    else {
        return None;
    };
    if declared_below(cx.db(), cx.file(), *receiver_class, DATE, complement) {
        return None;
    }
    let range = own_range(cx, or)?;
    let (receiver_text, argument_text) = (text(cx, receiver)?, text(cx, argument)?);
    let fixed = format!("!{receiver_text}.{complement}({argument_text})");
    let title = format!("Call '!{complement}'");
    let fix = rewrite(cx, range, fixed, title, Vec::new());
    Some(with_fix(
        Diagnostic::with_args(
            DiagnosticKind::DoubleDateComparison,
            cx.expr_diagnostic_range(or),
            [order.into(), complement.into()],
        ),
        fix,
    ))
}
