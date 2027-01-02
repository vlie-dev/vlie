// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Determines operand primitive types, conversion and nullability.

use vlie_hir_queries::{BinaryOp, Expr, ExprId, Pat, PatId};
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

use vlie_inference_context::context::{Expected, InferenceContext};
use vlie_inference_flow_facts::{NarrowTarget, Narrowing};
use vlie_type_relations::SubtypeChecker;

use vlie_inference_context::expression_walk::{PostStep, Step, push_post};

/// The narrowings `condition` makes when it holds and when it doesn't, each
/// type test narrowing to the type the walk resolved for it where it is
/// written.
use vlie_inference_context::utils::is_java;
use vlie_inference_context::utils::unboxed_primitive;
use vlie_inference_context::utils::unboxed_primitive_infer;

/// The context a Java value converts to its target in, which decides the
/// diagnostic a value that doesn't convert gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conversion {
    /// An assignment context of its own (JLS 5.2).
    Assignment,
    /// The result of a lambda body, an assignment context whose target is
    /// the function type's result (JLS 15.27.3), which javac reports as a bad
    /// return type in the lambda.
    LambdaReturn,
}

/// The narrowings `condition` makes when it holds and when it doesn't, each
/// type test narrowing to the type the walk resolved for it where it is
/// written.
pub type Narrowings<'db> = Vec<(NarrowTarget<'db>, Narrowing<'db>)>;

/// What an access of a name on a receiver can select, which decides the
/// extensions that can answer it on a nullable one.
pub enum NullableAccess {
    /// `a.name`, a property.
    Read,
    /// `a.name()`, a function or a property whose value can be called.
    Call,
    /// An operator or an infix call, a function only.
    Function,
}

/// As primitive.
pub fn as_primitive<'db>(ty: Type<'db>, db: &'db dyn vlie_salsa::Db) -> Option<PrimitiveType> {
    vlie_type_views::kotlin_view::primitive_of(db, ty)
}

/// Binary symbol.
pub fn binary_symbol(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::Mod => "%",
        BinaryOp::And => "&&",
        BinaryOp::Or => "||",
        BinaryOp::BitAnd => "&",
        BinaryOp::BitOr => "|",
        BinaryOp::Xor => "^",
        BinaryOp::Shl => "<<",
        BinaryOp::Shr => ">>",
        BinaryOp::UShr => ">>>",
        BinaryOp::Eq => "==",
        BinaryOp::Ne => "!=",
        BinaryOp::RefEq => "===",
        BinaryOp::RefNe => "!==",
        BinaryOp::Lt => "<",
        BinaryOp::Gt => ">",
        BinaryOp::Le => "<=",
        BinaryOp::Ge => ">=",
        _ => "?",
    }
}

/// J08007: flag a cast `(Target) operand` that has no casting conversion
/// (JLS 5.5), as the shared relation [`vlie_type_relations::castability`] decides it: two
/// unrelated classes, a final class and an interface it doesn't implement,
/// or two related class types whose type arguments are provably distinct,
/// read through a type variable's bound. The result still types as the
/// target, so downstream analysis proceeds.
pub fn check_inconvertible_cast<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    operand: &InferTy<'db>,
    target: Type<'db>,
) {
    if !matches!(ctx.fim().language, vlie_core::Language::Java) {
        return;
    }
    // A numeric literal casts as its own primitive type, so `(boolean) 1`
    // has no conversion as `(boolean) i` has none.
    let src = match operand {
        InferTy::Resolved(src) => *src,
        InferTy::Var(_) => return,
        literal => match unboxed_primitive_infer(ctx.db, literal) {
            Some(primitive) => ctx.value_type(primitive),
            None => return,
        },
    };
    if vlie_inference_context::utils::has_unprintable_type(ctx.db, src)
        || vlie_inference_context::utils::has_unprintable_type(ctx.db, target)
    {
        return;
    }
    if vlie_type_relations::castability::castability(ctx.db, ctx.view, src, target)
        != vlie_type_relations::castability::Castability::Never
    {
        return;
    }
    let printer = ctx.type_printer();
    let (ls, lt) = (printer.display_type(src), printer.display_type(target));
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::InconvertibleCast,
            ctx.expr_diagnostic_range(expr_id),
            [smol_str::SmolStr::new(&ls), smol_str::SmolStr::new(&lt)],
        ));
}

/// J08007 for a JEP 507 primitive `instanceof` or type pattern when either
/// side is primitive and no casting conversion exists between `operand` and
/// `target` (JLS 5.5, 14.30.3, 15.20.2).
pub fn check_primitive_inconvertible<'db>(
    ctx: &mut InferenceContext<'db>,
    range: rowan::TextRange,
    operand: &InferTy<'db>,
    target: Type<'db>,
) {
    if range.is_empty() {
        return;
    }
    let src = match operand {
        InferTy::Resolved(src) => *src,
        InferTy::Var(_) => return,
        literal => match unboxed_primitive_infer(ctx.db, literal) {
            Some(primitive) => ctx.value_type(primitive),
            None => return,
        },
    };
    let involves_primitive = matches!(src.kind(ctx.db), TypeKind::Primitive(_))
        || matches!(target.kind(ctx.db), TypeKind::Primitive(_));
    if !involves_primitive
        || vlie_inference_context::utils::has_unprintable_type(ctx.db, src)
        || vlie_inference_context::utils::has_unprintable_type(ctx.db, target)
    {
        return;
    }
    if vlie_type_relations::castability::castability(ctx.db, ctx.view, src, target)
        != vlie_type_relations::castability::Castability::Never
    {
        return;
    }
    let printer = ctx.type_printer();
    let (ls, lt) = (printer.display_type(src), printer.display_type(target));
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::InconvertibleCast,
            range,
            [smol_str::SmolStr::new(&ls), smol_str::SmolStr::new(&lt)],
        ));
}

/// The first of the two operand types that failed to resolve, if either did.
///
/// An operator whose result type is a function of both operand types cannot
/// name a result once one of them is unknown; returning that `Error` keeps the
/// unknown-ness visible to every consumer instead of replacing it with a
/// plausible-looking guess.
pub fn error_operand<'db>(
    db: &'db dyn vlie_salsa::Db,
    lhs: &InferTy<'db>,
    rhs: &InferTy<'db>,
) -> Option<InferTy<'db>> {
    [lhs, rhs]
        .into_iter()
        .find(|ty| matches!(ty, InferTy::Resolved(t) if matches!(t.kind(db), TypeKind::Error)))
        .cloned()
}

/// An `Applied` type whose declaration is an `enum class`.
pub fn is_enum_class<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
        return false;
    };
    matches!(
        ctx.type_decl(*base).kind(ctx.db),
        vlie_declaration_types::DeclKind::Enum
    )
}

/// True when `ty` is exactly `java.lang.String` — the operand shape that makes
/// Java's `+` string concatenation rather than numeric addition (JLS §15.18.1).
pub fn is_java_string<'db>(db: &'db dyn vlie_salsa::Db, ty: &InferTy<'db>) -> bool {
    let InferTy::Resolved(t) = ty else {
        return false;
    };
    let TypeKind::Applied { base, .. } = t.kind(db) else {
        return false;
    };
    base.is(db, vlie_salsa::WellKnownType::JavaLangString)
}

/// Whether `ty` is a literal's own type, which keeps a constant narrowable in
/// an assignment context no check has read the constant evaluator for yet.
pub fn is_literal_ty(ty: &InferTy<'_>) -> bool {
    matches!(
        ty,
        InferTy::IntLiteral | InferTy::LongLiteral | InferTy::FloatLiteral | InferTy::DoubleLiteral
    )
}

/// A concrete class/enum/record type whose value set cannot overlap an unrelated
/// sibling's. Interfaces, annotations, and non-`Applied` kinds are excluded.
pub fn is_unrelatable_class<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
        return false;
    };
    matches!(
        ctx.type_decl(*base).kind(ctx.db),
        vlie_declaration_types::DeclKind::Class
            | vlie_declaration_types::DeclKind::Enum
            | vlie_declaration_types::DeclKind::Record
            | vlie_declaration_types::DeclKind::ValueClass
    )
}

/// Java binary operator.
pub fn java_binary_operator(op: BinaryOp) -> Option<vlie_type_model::constant::BinaryOperator> {
    use vlie_type_model::constant::BinaryOperator as B;
    Some(match op {
        BinaryOp::Add => B::Add,
        BinaryOp::Sub => B::Sub,
        BinaryOp::Mul => B::Mul,
        BinaryOp::Div => B::Div,
        BinaryOp::Mod => B::Rem,
        BinaryOp::And => B::CondAnd,
        BinaryOp::Or => B::CondOr,
        BinaryOp::BitAnd => B::BitAnd,
        BinaryOp::BitOr => B::BitOr,
        BinaryOp::Xor => B::BitXor,
        BinaryOp::Shl => B::Shl,
        BinaryOp::Shr => B::Shr,
        BinaryOp::UShr => B::UShr,
        BinaryOp::Eq => B::Eq,
        BinaryOp::Ne => B::Ne,
        BinaryOp::Lt => B::Lt,
        BinaryOp::Gt => B::Gt,
        BinaryOp::Le => B::Le,
        BinaryOp::Ge => B::Ge,
        _ => return None,
    })
}

/// JLS 5.6.1 unary numeric promotion: `byte`/`short`/`char` (and their boxed
/// wrappers, plus `Integer`) promote to `int`; `Long` unboxes to `long`;
/// `Float`/`Double` unbox to themselves. Numeric literals keep their literal
/// tag so constant expressions remain narrowable.
pub fn java_unary_numeric_promotion<'db>(
    ctx: &InferenceContext<'db>,
    ty: InferTy<'db>,
) -> InferTy<'db> {
    let InferTy::Resolved(t) = &ty else {
        return ty;
    };
    match unboxed_primitive(ctx.db, *t) {
        Some(
            PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char | PrimitiveType::Int,
        ) => InferTy::Resolved(ctx.value_type(PrimitiveType::Int)),
        Some(p @ (PrimitiveType::Long | PrimitiveType::Float | PrimitiveType::Double)) => {
            InferTy::Resolved(ctx.value_type(p))
        }
        _ => ty,
    }
}

/// What `op` on a Kotlin number or character returns, as the operator
/// functions of `kotlin.Int` and its siblings declare: the wider operand's
/// type and at least `Int`. A character moves by an `Int`, and the distance
/// between two is an `Int`. `None` where no such function is declared.
pub fn kotlin_arithmetic_result(
    a: PrimitiveType,
    b: PrimitiveType,
    op: BinaryOp,
) -> Option<PrimitiveType> {
    use PrimitiveType::{Boolean, Char, Int};
    match (a, b) {
        (Boolean, _) | (_, Boolean) => None,
        (Char, Char) if op == BinaryOp::Sub => Some(Int),
        (Char, Int) if matches!(op, BinaryOp::Add | BinaryOp::Sub) => Some(Char),
        (Char, _) | (_, Char) => None,
        _ => Some(vlie_type_relations::subtype_checker::primitives::binary_numeric_promotion(a, b)),
    }
}

/// The width order of a numeric literal's type, `int` < `long` < `float` <
/// `double`; `None` for any other type.
pub fn literal_rank(ty: &InferTy<'_>) -> Option<u8> {
    match ty {
        InferTy::IntLiteral => Some(0),
        InferTy::LongLiteral => Some(1),
        InferTy::FloatLiteral => Some(2),
        InferTy::DoubleLiteral => Some(3),
        _ => None,
    }
}

/// Whether `ty` names, at any depth, a type parameter of one of `rigid`.
pub fn mentions_rigid<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: Type<'db>,
    rigid: &rustc_hash::FxHashSet<vlie_salsa::TypeId<'db>>,
) -> bool {
    const MAX_VISIT: usize = 512;
    if rigid.is_empty() || !ty.has_type_param(db) {
        return false;
    }
    let mut work = vec![ty];
    let mut seen = rustc_hash::FxHashSet::default();
    let mut visited = 0usize;
    while let Some(cur) = work.pop() {
        if !cur.has_type_param(db) || !seen.insert(cur) {
            continue;
        }
        visited += 1;
        if visited > MAX_VISIT {
            return true;
        }
        match cur.kind(db) {
            TypeKind::TypeParam { owner, .. } => {
                if rigid.contains(owner) {
                    return true;
                }
            }
            TypeKind::Applied { args, outer, .. } => {
                if let Some(outer) = outer {
                    work.push(*outer);
                }
                work.extend(args.iter().filter_map(vlie_type_model::TypeArg::inner));
            }
            TypeKind::Array(elem) => work.push(*elem),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                if let Some(r) = receiver {
                    work.push(*r);
                }
                work.extend(params.iter().copied());
                work.push(*ret);
            }
            TypeKind::Intersection(parts) => work.extend(parts.iter().copied()),
            TypeKind::Flexible { lower, upper } => {
                work.push(*lower);
                work.push(*upper);
            }
            captured @ TypeKind::Captured { .. } => {
                work.extend(captured.capture_bounds());
            }
            _ => {}
        }
    }
    false
}

/// Whether the Java initializer `init`, of a literal's type, fits the narrow
/// `target`. The constant evaluator gives its value (JLS 15.29), so `1 + 2`
/// and `'a' + 1` count, and an initializer that isn't constant fits nothing
/// to report on.
pub fn narrowing_literal_fits<'db>(
    ctx: &InferenceContext<'db>,
    init: ExprId<'db>,
    target: PrimitiveType,
) -> bool {
    ctx.constant_value(init).is_none_or(|c| c.fits(target))
}

/// Whether `op` types its right operand under its left operand's narrowings.
///
/// `&&` / `||` short-circuit: the right operand is evaluated only when the
/// left has a known truth value, so the left's narrowings hold while typing
/// the right (`x is T && x.f()`, `x == null || x.f()`). The walk is staged so
/// the left is fully evaluated first, then its positive (`&&`) or negative
/// (`||`) narrowings apply for the right operand, then the two paths join.
/// This mirrors `schedule_if`'s condition handling and is what makes smart
/// casts flow into the second operand. The non-short-circuiting `&`/`|`
/// evaluate both operands unconditionally, so the left's narrowings hold for
/// the right there too — they take the same staged walk.
pub fn narrows_rhs(op: BinaryOp) -> bool {
    matches!(
        op,
        BinaryOp::And | BinaryOp::Or | BinaryOp::BitAnd | BinaryOp::BitOr
    )
}

/// The error that the initializer of the `var` local `pat` names gives it no
/// type, over the declaration's header (ADR-0531) and reported at the name,
/// where javac reports it.
pub fn no_type_to_infer<'db>(
    ctx: &InferenceContext<'db>,
    pat: PatId<'db>,
) -> vlie_diagnostics::Diagnostic {
    let diagnostic = vlie_diagnostics::Diagnostic::new(
        vlie_diagnostics::DiagnosticKind::CannotInferLocalVariableType,
        ctx.local_header_range(pat),
    );
    let name = match &ctx.bwsm.body.pats[pat] {
        vlie_hir_queries::Pat::Bind { binding, .. } => {
            ctx.bwsm.source_map.binding_name_range_in_body(*binding)
        }
        _ => None,
    };
    match name {
        Some(name) => diagnostic.with_reported_at(name.start()),
        None => diagnostic,
    }
}

/// Display a resolved nullable Kotlin receiver.
pub fn nullable_receiver_display<'db>(
    ctx: &InferenceContext<'db>,
    recv_ty: &InferTy<'db>,
) -> Option<String> {
    if is_java(ctx) {
        return None;
    }
    let InferTy::Resolved(t) = recv_ty else {
        return None;
    };
    if t.nullability(ctx.db) != Nullability::Nullable
        || matches!(t.kind(ctx.db), TypeKind::Never)
        || vlie_inference_context::utils::has_unprintable_type(ctx.db, *t)
    {
        return None;
    }
    Some(ctx.type_printer().display_type(*t))
}

/// The source operator token, in the coordinate system of its body.
/// Operands are child nodes of the expression and the operator is its
/// own non-trivia token. Recovered or synthetic HIR can lack that site.
pub fn operator_range<'db>(ctx: &InferenceContext<'db>, outer: ExprId<'db>) -> rowan::TextRange {
    let whole = ctx.expr_diagnostic_range(outer);
    let Some(ptr) = ctx
        .bwsm
        .source_map
        .expr_source(outer)
        .and_then(Option::as_ref)
    else {
        return whole;
    };
    let Some(green) = vlie_hir_queries::body_syntax(ctx.db, ctx.func) else {
        return whole;
    };
    let root = vlie_parse_queries::SyntaxNode::new_root(green);
    let Some(node) = ptr.node_in_file(&root, rowan::TextSize::default()) else {
        return whole;
    };
    node.children_with_tokens()
        .filter_map(|element| element.into_token())
        .find(|token| !token.kind().is_trivia())
        .map_or(whole, |token| token.text_range())
}

/// Whether the K46001 platform-type coercion check runs here, counting one
/// execution when it does.
///
/// Called once the shared inference work has found a platform type forced to
/// non-null and only the report remains, so a configuration that turns K46001
/// off skips the report's type printing and counts nothing (REQ-3915).
pub fn platform_coercion_checked(ctx: &InferenceContext<'_>) -> bool {
    let kind = vlie_diagnostics::DiagnosticKind::KPlatformTypeCoercion;
    let enabled = ctx.check_enabled(kind);
    if enabled {
        vlie_runtime::counters::record_check(kind);
    }
    enabled
}

/// Primitive name.
pub fn primitive_name(p: PrimitiveType) -> &'static str {
    match p {
        PrimitiveType::Boolean => "boolean",
        PrimitiveType::Byte => "byte",
        PrimitiveType::Short => "short",
        PrimitiveType::Char => "char",
        PrimitiveType::Int => "int",
        PrimitiveType::Long => "long",
        PrimitiveType::Float => "float",
        PrimitiveType::Double => "double",
    }
}

/// JLS 18.5.5: whether the type arguments of the raw generic record pattern
/// infer from `matched`, the type the pattern matches. The
/// record's supertype of `matched`'s class equates each type parameter it
/// names bare as an argument with `matched`'s argument there; an argument
/// equated twice alike, or with a type outside the parameter's bounds,
/// fails. `None` where this can't tell: a parameterized or non-generic
/// pattern type, a `matched` with no class of the record's supertypes, or
/// bounds that can't be read. `record` is the record type resolved in the
/// body's scope.
pub fn record_pattern_infers<'db>(
    ctx: &InferenceContext<'db>,
    record: Type<'db>,
    matched: &InferTy<'db>,
) -> Option<bool> {
    let TypeKind::Applied { base, args, .. } = record.kind(ctx.db) else {
        return None;
    };
    let count = vlie_hir_queries::class_type_params(ctx.db, ctx.view, *base).len();
    if !args.is_empty() || count == 0 {
        return None;
    }
    let InferTy::Resolved(matched) = matched else {
        return None;
    };
    let TypeKind::Applied {
        base: matched_base,
        args: matched_args,
        ..
    } = matched.kind(ctx.db)
    else {
        return None;
    };
    if matched_base == base {
        return None;
    }
    let type_param_args: Box<[_]> = (0..count)
        .map(|i| {
            let index = u16::try_from(i).ok()?;
            Some(vlie_type_model::TypeArg::Invariant(Type::new(
                ctx.db,
                TypeKind::TypeParam {
                    owner: *base,
                    index,
                },
                Nullability::NotNull,
            )))
        })
        .collect::<Option<Vec<_>>>()?
        .into_boxed_slice();
    let generic = Type::new(
        ctx.db,
        TypeKind::Applied {
            base: *base,
            args: type_param_args,
            outer: None,
        },
        Nullability::NotNull,
    );
    let supertype = vlie_type_hierarchy::supertypes::parameterized_supertypes(
        ctx.db, ctx.view, generic,
    )
    .iter()
    .copied()
    .find(|s| matches!(s.kind(ctx.db), TypeKind::Applied { base, .. } if base == matched_base))?;
    let TypeKind::Applied {
        args: super_args, ..
    } = supertype.kind(ctx.db)
    else {
        return None;
    };
    let mut equated: Vec<Option<Type<'db>>> = vec![None; count];
    for (super_arg, matched_arg) in super_args.iter().zip(matched_args.iter()) {
        let (
            vlie_type_model::TypeArg::Invariant(param),
            vlie_type_model::TypeArg::Invariant(actual),
        ) = (super_arg, matched_arg)
        else {
            continue;
        };
        let TypeKind::TypeParam { owner, index } = param.kind(ctx.db) else {
            continue;
        };
        // A capture in the matched type is an inference variable of its own
        // here (javac's `Infer.instantiatePatternType`), which constrains
        // nothing this check reads.
        if owner != base
            || actual.has_error(ctx.db)
            || matches!(actual.kind(ctx.db), TypeKind::Captured { .. })
        {
            continue;
        }
        let slot = equated.get_mut(usize::from(*index))?;
        match slot {
            Some(earlier)
                if earlier.with_nullability_stripped(ctx.db)
                    != actual.with_nullability_stripped(ctx.db) =>
            {
                return Some(false);
            }
            Some(_) => {}
            None => *slot = Some(*actual),
        }
    }
    let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
    for (index, actual) in equated.iter().enumerate() {
        let Some(actual) = actual else { continue };
        let param_index = u16::try_from(index).ok()?;
        let bounds = vlie_type_hierarchy::declared_bounds::declared_bound_types(
            ctx.db,
            ctx.view,
            *base,
            param_index,
        )?;
        for bound in bounds {
            if bound.has_error(ctx.db) || bound.has_type_param(ctx.db) {
                return None;
            }
            if !checker.is_subtype(*actual, bound) {
                return Some(false);
            }
        }
    }
    Some(true)
}

/// K12002 when `value` is the literal `null` and `expected` has no null.
/// Nothing is reported against a type an unresolved name leaves unknown.
/// Returns whether it reported.
pub fn report_null_for_non_null<'db>(
    ctx: &mut InferenceContext<'db>,
    value: ExprId<'db>,
    expected: Type<'db>,
) -> bool {
    let is_null = matches!(
        ctx.bwsm.body.exprs[value],
        Expr::Literal(vlie_hir_queries::Literal {
            kind: vlie_hir_queries::LiteralKind::Null
        })
    );
    if !is_null
        || expected.nullability(ctx.db) != Nullability::NotNull
        || expected.has_error(ctx.db)
    {
        return false;
    }
    let range = ctx.expr_diagnostic_range(value);
    let want = ctx.type_printer().display_type(expected);
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::KNullForNonNullType,
            range,
            [smol_str::SmolStr::new(&want)],
        ));
    true
}

/// J08008 at `range`, the operator: `symbol` has no rule for `operands`.
pub fn report_operator_not_applicable<'db>(
    ctx: &mut InferenceContext<'db>,
    range: rowan::TextRange,
    symbol: &str,
    operands: &[&InferTy<'db>],
) {
    if operands.iter().any(|t| match t {
        InferTy::Resolved(t) => vlie_inference_context::utils::has_unprintable_type(ctx.db, *t),
        InferTy::Var(_) => true,
        _ => false,
    }) {
        return;
    }
    let printer = ctx.type_printer();
    let shown: Vec<String> = operands
        .iter()
        .map(|t| match t {
            InferTy::Resolved(t) => format!("'{}'", printer.display_type(*t)),
            InferTy::IntLiteral => "'int'".to_string(),
            InferTy::LongLiteral => "'long'".to_string(),
            InferTy::FloatLiteral => "'float'".to_string(),
            InferTy::DoubleLiteral => "'double'".to_string(),
            InferTy::Var(_) => "'?'".to_string(),
        })
        .collect();
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::OperatorNotApplicable,
            range,
            [
                smol_str::SmolStr::new(symbol),
                smol_str::SmolStr::new(shown.join(" and ")),
            ],
        ));
}

/// Report unsafe receiver.
pub fn report_unsafe_receiver(
    ctx: &mut InferenceContext<'_>,
    range: rowan::TextRange,
    display: &str,
) {
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::KUnsafeCall,
            range,
            [smol_str::SmolStr::new(display)],
        ));
}

/// Report `J01072` when `expr`, of type `ty`, is a `void` method invocation
/// where Java needs a value (JLS 14.8, 15.1), and return whether it is.
pub fn reports_void_value<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    ty: &InferTy<'db>,
) -> bool {
    let is_void = matches!(ty, InferTy::Resolved(t) if vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, *t));
    if is_void {
        let range = ctx.expr_diagnostic_range(expr);
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::new(
                vlie_diagnostics::DiagnosticKind::JVoidNotAllowedHere,
                range,
            ));
    }
    is_void
}

/// The wrapper type both operands of a conditional name, when they are the same
/// wrapper class (JLS 15.25 Tables A and B: `Boolean`/`Boolean`,
/// `Integer`/`Integer`, ... have that wrapper type, with no unboxing).
///
/// The operands are compared by wrapper class, not by `InferTy` identity: types
/// are interned on kind and nullability, so a `Boolean` narrowed non-null by
/// `b == null` and an unannotated `Boolean.FALSE` are the same class but
/// distinct values. The result keeps the wrapper class and joins the operands'
/// nullability the way reference `lub` does (`Nullable` if either is).
pub fn same_wrapper_class<'db>(
    db: &'db dyn vlie_salsa::Db,
    a: &InferTy<'db>,
    b: &InferTy<'db>,
) -> Option<InferTy<'db>> {
    let wrapper = |ty: &InferTy<'db>| match ty {
        InferTy::Resolved(t) => match t.kind(db) {
            TypeKind::Applied { base, .. } => {
                vlie_type_relations::castability::boxed_primitive_of(db, *base).map(|p| (p, *t))
            }
            _ => None,
        },
        _ => None,
    };
    let (pa, ta) = wrapper(a)?;
    let (pb, tb) = wrapper(b)?;
    if pa != pb {
        return None;
    }
    let nullability = if [ta, tb]
        .iter()
        .any(|t| t.nullability(db) == Nullability::Nullable)
    {
        Nullability::Nullable
    } else {
        Nullability::NotNull
    };
    Some(InferTy::Resolved(Type::new(
        db,
        ta.kind(db).clone(),
        nullability,
    )))
}

/// Schedule an `if`/`when`-with-subject expression, threading smart-cast
/// narrowings across the branches exactly as the recursive path did, but without
/// call recursion. Three stages: (A) after the condition, apply positive
/// narrowings and evaluate the then-branch; (B) after the then-branch, save
/// its narrowing layer, apply negative narrowings and evaluate the else-branch;
/// (C) after the else-branch, pick the surviving narrowings and take the least
/// upper bound of the two branch types.
pub fn schedule_if<'db>(
    ctx: &InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    expr_id: ExprId<'db>,
    condition: ExprId<'db>,
) {
    push_post(stack, PostStep::Expr(expr_id));
    // A Java condition has a `boolean` inference hint so generic calls
    // like `if (invocation.getArgument(4))` infer `Boolean` and, in Java,
    // unbox (javac `Attr.visitIf`, JDK-8055984).
    let bool_ty = InferTy::Resolved(ctx.value_type(PrimitiveType::Boolean));
    let expected = if vlie_inference_context::utils::is_java(ctx) {
        Expected::Hint(bool_ty)
    } else {
        Expected::Type(bool_ty)
    };
    vlie_inference_context::expression_walk::sched_child_with_expected(stack, condition, expected);
}

/// Equality can compare a nullable operand without a smart cast. Keep the
/// declared type of an unstable property read so the comparison's transfer
/// cannot use a narrowing the read never needed or established.
pub fn settle_unstable_comparison_operand<'db>(
    ctx: &mut InferenceContext<'db>,
    operand: ExprId<'db>,
) {
    if let Some(settled) = ctx.in_progress.unstable_smartcasts.remove(&operand) {
        ctx.in_progress
            .record_expr(operand, InferTy::Resolved(settled.declared));
    }
}

/// `ty` with null left out, what the left operand of a `?:` gives.
pub fn strip_nullable_infer<'db>(ctx: &InferenceContext<'db>, ty: InferTy<'db>) -> InferTy<'db> {
    match ty {
        InferTy::Resolved(t) => InferTy::Resolved(
            vlie_type_hierarchy::kotlin_nullability::non_null(ctx.db, ctx.view, t),
        ),
        other => other,
    }
}

/// Whether `init` is an initializer that leaves a Java `var` declaration with
/// no denotable type to infer, per JLS §14.4.1.
///
/// These are the standalone/poly expressions that require a target type
/// (`null`, a lambda, a method reference, an array initializer) plus a `void`
/// result. Each is a distinct javac `cant.infer.local.var.type` trigger.
pub fn var_initializer_is_non_denotable<'db>(
    ctx: &InferenceContext<'db>,
    init: ExprId<'db>,
    init_ty: &InferTy<'db>,
) -> bool {
    match &ctx.bwsm.body.exprs[init] {
        Expr::Literal(lit) => matches!(lit.kind, vlie_hir_queries::LiteralKind::Null),
        Expr::Lambda { .. } | Expr::MethodRef { .. } | Expr::ArrayInit { .. } => true,
        // A `void`-returning call (`var x = sysoutPrintln();`) has no value type.
        _ => matches!(
            init_ty,
            InferTy::Resolved(t) if vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, *t)
        ),
    }
}

/// Whether the initializer `init` of the Java `var` local `pat` declares
/// names that local, outside any lambda or class body in it.
pub fn var_initializer_reads_itself<'db>(
    ctx: &InferenceContext<'db>,
    pat: PatId<'db>,
    init: ExprId<'db>,
) -> bool {
    use vlie_hir_queries::{HirNode, each_child};
    if !is_java(ctx) {
        return false;
    }
    let Pat::Bind { binding, .. } = ctx.bwsm.body.pats[pat] else {
        return false;
    };
    let mut work = vec![HirNode::Expr(init)];
    while let Some(node) = work.pop() {
        if let HirNode::Expr(e) = node {
            if matches!(
                ctx.bwsm.body.exprs[e],
                Expr::Lambda { .. } | Expr::NewAnonymous { .. }
            ) {
                continue;
            }
            if ctx.resolve_local(e) == Some(binding) {
                return true;
            }
        }
        each_child(&ctx.bwsm.body, node, |c| work.push(c));
    }
    false
}
