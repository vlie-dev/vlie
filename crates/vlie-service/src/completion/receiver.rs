// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Receiver resolution for member completion (REQ-8758, REQ-8773): what
//! the expression before a `.`, `?.` or `::` stands for, on complete code
//! through inference and on incomplete code through the structural
//! fallback.

use rowan::TextRange;
use vlie_common::SyntaxKind;
use vlie_hir::FunctionLoc;
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_types::{Nullability, Type, TypeArg, TypeKind};

use super::context::dotted_name;
use super::unlowered;
use crate::implementation::class_of;

/// Whether `kind` is a Java or Kotlin expression CST node.
fn is_expression_node(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::BINARY_EXPR
            | SyntaxKind::UNARY_EXPR
            | SyntaxKind::POSTFIX_EXPR
            | SyntaxKind::CAST_EXPR
            | SyntaxKind::TERNARY_EXPR
            | SyntaxKind::ASSIGN_EXPR
            | SyntaxKind::CALL_EXPR
            | SyntaxKind::FIELD_ACCESS_EXPR
            | SyntaxKind::ARRAY_ACCESS_EXPR
            | SyntaxKind::NEW_EXPR
            | SyntaxKind::NEW_ARRAY_EXPR
            | SyntaxKind::LAMBDA_EXPR
            | SyntaxKind::METHOD_REF_EXPR
            | SyntaxKind::INSTANCEOF_EXPR
            | SyntaxKind::SWITCH_EXPR
            | SyntaxKind::LITERAL_EXPR
            | SyntaxKind::NAME_EXPR
            | SyntaxKind::PAREN_EXPR
            | SyntaxKind::THIS_EXPR
            | SyntaxKind::SUPER_EXPR
            | SyntaxKind::CLASS_LITERAL_EXPR
            | SyntaxKind::ARRAY_INIT_EXPR
            | SyntaxKind::KT_BINARY_EXPR
            | SyntaxKind::KT_UNARY_EXPR
            | SyntaxKind::KT_POSTFIX_EXPR
            | SyntaxKind::KT_AS_EXPR
            | SyntaxKind::KT_IS_EXPR
            | SyntaxKind::KT_IN_EXPR
            | SyntaxKind::KT_ELVIS_EXPR
            | SyntaxKind::KT_INFIX_EXPR
            | SyntaxKind::KT_CALL_EXPR
            | SyntaxKind::KT_DOT_EXPR
            | SyntaxKind::KT_SAFE_ACCESS_EXPR
            | SyntaxKind::KT_INDEX_EXPR
            | SyntaxKind::KT_LAMBDA_EXPR
            | SyntaxKind::KT_IF_EXPR
            | SyntaxKind::KT_WHEN_EXPR
            | SyntaxKind::KT_TRY_EXPR
            | SyntaxKind::KT_JUMP_EXPR
            | SyntaxKind::KT_OBJECT_LITERAL
            | SyntaxKind::KT_CALLABLE_REF
            | SyntaxKind::KT_PAREN_EXPR
            | SyntaxKind::KT_LITERAL_EXPR
            | SyntaxKind::KT_NAME_EXPR
            | SyntaxKind::KT_THIS_EXPR
            | SyntaxKind::KT_SUPER_EXPR
            | SyntaxKind::KT_STRING_TEMPLATE_EXPR
            | SyntaxKind::KT_LABELED_EXPR
            | SyntaxKind::KT_ANNOTATED_EXPR
            | SyntaxKind::KT_SPREAD_EXPR
            | SyntaxKind::KT_RANGE_EXPR
            | SyntaxKind::KT_COLLECTION_LITERAL_EXPR
            | SyntaxKind::KT_ANONYMOUS_FUN_EXPR
    )
}

/// The expression a `.`, `?.` or `::` follows.
pub(super) fn receiver_before(operator: &SyntaxToken) -> Option<SyntaxNode> {
    let parent = operator.parent()?;
    if let Some(child) = parent
        .children()
        .filter(|n| n.text_range().end() <= operator.text_range().start())
        .last()
    {
        return Some(child);
    }
    if parent.kind() == SyntaxKind::ERROR
        && parent
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| !t.kind().is_trivia())
            .as_ref()
            == Some(operator)
        && let Some(grandparent) = parent.parent()
    {
        let candidate = grandparent
            .children()
            .filter(|n| n.text_range().end() <= parent.text_range().start())
            .last()?;
        let prev_significant =
            std::iter::successors(operator.prev_token(), SyntaxToken::prev_token)
                .find(|t| !t.kind().is_trivia())?;
        if !candidate
            .text_range()
            .contains_range(prev_significant.text_range())
        {
            return None;
        }
        if is_expression_node(candidate.kind()) {
            return Some(candidate);
        }
        if candidate.kind() == SyntaxKind::EXPR_STMT
            && let Some(expr) = candidate.first_child()
            && is_expression_node(expr.kind())
            && expr
                .text_range()
                .contains_range(prev_significant.text_range())
        {
            return Some(expr);
        }
    }
    None
}

/// The names written before a `.` that only a type can follow: the
/// qualifier of a qualified type, as in `Outer.Inner p` or `new Outer.Std()`,
/// or the type after `new` when `new Outer.` parses as a member access.
pub(super) fn type_qualifier(dot: &SyntaxToken) -> Option<Vec<SyntaxToken>> {
    let parent = dot.parent()?;
    let class_type =
        |n: &SyntaxNode| matches!(n.kind(), SyntaxKind::CLASS_TYPE | SyntaxKind::KT_USER_TYPE);
    let written = if class_type(&parent) {
        parent
    } else {
        let receiver = receiver_before(dot)?;
        if receiver.kind() != SyntaxKind::NEW_EXPR {
            return None;
        }
        // `new Outer` with no argument list ends in its type.
        receiver.last_child().filter(class_type)?
    };
    let dot_start = dot.text_range().start();
    let segments: Vec<SyntaxToken> = crate::navigation::name_segments(&written)
        .into_iter()
        .filter(|t| t.text_range().end() <= dot_start)
        .collect();
    (!segments.is_empty()).then_some(segments)
}

/// The type the qualified name `segments` names, or `None` for a package.
pub(super) fn named_type<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    segments: &[SyntaxToken],
) -> Option<TypeId<'db>> {
    let enclosing = segments
        .first()
        .map(crate::navigation::enclosing_class_path)
        .unwrap_or_default();
    crate::navigation::resolve_segments(db, file, segments, &enclosing)
}

/// What a receiver before `.` or `::` stands for.
pub(super) enum Receiver<'db> {
    /// A type, whose static members and member types follow.
    Type(TypeId<'db>),
    /// A value of the class.
    Value(TypeId<'db>),
    /// A Kotlin value whose type is no single class, such as a type
    /// parameter or a function type.
    Classless,
    /// A Java array, whose members are its own (JLS 10.7).
    Array,
    /// A package, whose types follow.
    Package,
}

/// The receiver as the value an extension is called on.
#[derive(Copy, Clone)]
pub(super) struct Value<'db> {
    /// The body the receiver is in, which extensions are checked from.
    pub(super) func: Option<FunctionLoc<'db>>,
    /// The expression of that body it is, where inference gave it `ty`.
    pub(super) expr: Option<vlie_hir::ExprId<'db>>,
    /// The type at the cursor, a smart cast's where one is in force.
    pub(super) ty: Type<'db>,
    /// Whether it is `super`, which no extension is called on.
    pub(super) is_super: bool,
}

impl<'db> Value<'db> {
    /// A value of `class` whose type arguments nothing tells.
    pub(super) fn of_class(
        db: &'db dyn Db,
        view: vlie_def::ClassViewKey<'db>,
        func: Option<FunctionLoc<'db>>,
        class: TypeId<'db>,
    ) -> Self {
        let args = vlie_hir::class_type_params(db, view, class)
            .iter()
            .map(|_| TypeArg::Star)
            .collect();
        let kind = TypeKind::Applied {
            base: class,
            args,
            outer: None,
        };
        Value {
            func,
            expr: None,
            ty: Type::new(db, kind, Nullability::NotNull),
            is_super: false,
        }
    }
}

/// The value `receiver`, whose class is `owner` where it has one, stands for:
/// with its inferred type, or where a part of that is unknown a value of
/// `owner`, null where the inferred type is.
pub(super) fn receiver_value<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    receiver: &SyntaxNode,
    owner: Option<TypeId<'db>>,
) -> Option<Value<'db>> {
    let receiver = &unparenthesized(receiver);
    let core = core_range(receiver);
    let bodies = crate::cursor_scope::bodies_at(db, file, receiver);
    let is_super = matches!(
        receiver.kind(),
        SyntaxKind::SUPER_EXPR | SyntaxKind::KT_SUPER_EXPR
    );
    let inferred = bodies.iter().find_map(|&func| {
        let expr = lowered_expr(db, func, core)?;
        let inference = vlie_infer::inference(db, func);
        if inference.named_type(expr).is_some() {
            return None;
        }
        Some(Value {
            func: Some(func),
            expr: Some(expr),
            ty: inference.expr_types.get(expr)?,
            is_super,
        })
    });
    if let Some(value) = inferred.filter(|value| !value.ty.has_error(db)) {
        return Some(value);
    }
    let view = crate::navigation::view_of(db, file);
    let of_class = Value::of_class(db, view, bodies.first().copied(), owner?);
    Some(match inferred {
        Some(value) => {
            let kind = of_class.ty.kind(db).clone();
            Value {
                ty: Type::new(db, kind, value.ty.nullability(db)),
                ..value
            }
        }
        None => Value {
            is_super,
            ..of_class
        },
    })
}

/// The classes of the types a smart cast intersects in `ty`, none for any
/// other type.
fn intersected_classes<'db>(db: &'db dyn Db, ty: Type<'db>) -> Vec<TypeId<'db>> {
    match ty.kind(db) {
        TypeKind::Intersection(parts) => parts
            .iter()
            .filter_map(|&part| class_of(db, part))
            .collect(),
        _ => Vec::new(),
    }
}

/// Whether a value of type `ty` has members and extensions though its type is
/// no class.
fn is_classless<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    matches!(
        ty.capture_upper_bound(db).kind(db),
        TypeKind::TypeParam { .. }
            | TypeKind::Primitive(_)
            | TypeKind::IntegerLiteral(_)
            | TypeKind::Unit
            | TypeKind::Function { .. }
            | TypeKind::Intersection(_)
            | TypeKind::Flexible { .. }
            | TypeKind::Alias { .. }
    )
}

/// How many bounds, aliases and intersections [`member_classes`] follows, so
/// a type parameter that names itself ends.
const MAX_TYPE_DEPTH: usize = 8;

/// The classes whose members a value of type `ty` has: its own class, each
/// class a smart cast intersects, the classes that bound a type parameter,
/// `Any` for an unbounded one, and the class Kotlin gives a type that names
/// none.
pub(crate) fn member_classes<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Vec<TypeId<'db>> {
    let mut classes = Vec::new();
    let mut pending = vec![(ty, 0)];
    while let Some((ty, depth)) = pending.pop() {
        if depth > MAX_TYPE_DEPTH {
            continue;
        }
        let builtin = |name: &str| vlie_def::kotlin_builtin_type_id_in_view(db, view, name);
        let found = match ty.capture_upper_bound(db).kind(db) {
            TypeKind::Applied { base, .. } => Some(*base),
            TypeKind::Primitive(primitive) => builtin(primitive.kotlin_name()),
            TypeKind::IntegerLiteral(constant) => {
                builtin(if constant.unsigned { "UInt" } else { "Int" })
            }
            TypeKind::Unit => builtin("Unit"),
            TypeKind::Function { .. } => builtin("Any"),
            TypeKind::TypeParam { owner, index } => {
                let bounds: Vec<_> =
                    vlie_infer::declared_bounds_as_written(db, view, *owner, *index)
                        .into_iter()
                        .flatten()
                        .collect();
                if bounds.is_empty() {
                    builtin("Any")
                } else {
                    pending.extend(bounds.into_iter().rev().map(|bound| (bound, depth + 1)));
                    None
                }
            }
            TypeKind::Intersection(parts) => {
                pending.extend(parts.iter().rev().map(|&part| (part, depth + 1)));
                None
            }
            TypeKind::Flexible { lower, .. } => {
                pending.push((*lower, depth + 1));
                None
            }
            TypeKind::Alias { expansion, .. } => {
                pending.push((*expansion, depth + 1));
                None
            }
            TypeKind::Array(_)
            | TypeKind::Error
            | TypeKind::Never
            | TypeKind::InferVar { .. }
            | TypeKind::Captured { .. } => None,
        };
        if let Some(class) = found
            && !classes.contains(&class)
        {
            classes.push(class);
        }
    }
    classes
}

/// What the receiver expression stands for: the type it names, the class
/// of its value, an array, or a package; `None` for a value whose type is
/// unknown, after which nothing can be offered (REQ-9330).
pub(super) fn receiver_class<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    receiver: &SyntaxNode,
    kotlin: bool,
) -> Option<Receiver<'db>> {
    let receiver = &unparenthesized(receiver);
    if let Some(tid) = unlowered::labeled_this_class(db, file, receiver) {
        return Some(Receiver::Value(tid));
    }
    let core = core_range(receiver);
    let bodies = crate::cursor_scope::bodies_at(db, file, receiver);
    for &func in &bodies {
        let Some(expr) = lowered_expr(db, func, core) else {
            continue;
        };

        let inference = vlie_infer::inference(db, func);
        if let Some(tid) = inference.named_type(expr) {
            return Some(Receiver::Type(tid));
        }
        if let Some(ty) = inference.expr_types.get(expr) {
            if !kotlin && matches!(ty.capture_upper_bound(db).kind(db), TypeKind::Array(_)) {
                return Some(Receiver::Array);
            }
            let class = class_of(db, ty).or_else(|| intersected_classes(db, ty).first().copied());
            if let Some(tid) = class {
                return Some(Receiver::Value(tid));
            }
            if kotlin && is_classless(db, ty) {
                return Some(Receiver::Classless);
            }
        }
        // An incomplete initializer can lower the receiver without giving
        // it a type. The enclosing class still identifies this or super.
        if matches!(
            receiver.kind(),
            SyntaxKind::THIS_EXPR
                | SyntaxKind::KT_THIS_EXPR
                | SyntaxKind::SUPER_EXPR
                | SyntaxKind::KT_SUPER_EXPR
        ) {
            break;
        }
        return package(db, file.language(db), receiver);
    }
    unlowered::receiver_class(db, file, receiver, core, &bodies, kotlin)
}

/// The expression in the parentheses of `receiver`, or `receiver` where it has
/// none. A body lowers no expression for the parentheses.
fn unparenthesized(receiver: &SyntaxNode) -> SyntaxNode {
    let is_paren =
        |n: &SyntaxNode| matches!(n.kind(), SyntaxKind::PAREN_EXPR | SyntaxKind::KT_PAREN_EXPR);
    std::iter::successors(Some(receiver.clone()), |node| {
        node.first_child().filter(|_| is_paren(node))
    })
    .last()
    .unwrap_or_else(|| receiver.clone())
}

/// The source range of `receiver` without the trivia before it, which a
/// source map range can start at.
fn core_range(receiver: &SyntaxNode) -> TextRange {
    let start = receiver
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| !t.kind().is_trivia())
        .map_or(receiver.text_range().start(), |t| t.text_range().start());
    TextRange::new(start, receiver.text_range().end())
}

/// The lowered expression of `func` the receiver at `core` is.
fn lowered_expr<'db>(
    db: &'db dyn Db,
    func: vlie_hir::FunctionLoc<'db>,
    core: TextRange,
) -> Option<vlie_hir::ExprId<'db>> {
    let body = vlie_hir::function_body(db, func);
    let body_base = vlie_hir::body_base_offset(db, func);
    body.source_map
        .expr_sources()
        .filter(|(ptr, _)| {
            ptr.file_range(body_base).end() == core.end()
                && ptr.file_range(body_base).contains_range(core)
        })
        .min_by_key(|(ptr, _)| ptr.file_range(body_base).len())
        .map(|(_, &expr)| expr)
}

/// [`Receiver::Package`] when the dotted names of `receiver` name a
/// package, as `java.util` does in `java.util.`.
pub(super) fn package<'db>(
    db: &'db dyn Db,
    language: vlie_common::Language,
    receiver: &SyntaxNode,
) -> Option<Receiver<'db>> {
    let segments = crate::navigation::name_segments(receiver);
    (!segments.is_empty() && vlie_def::package_exists(db, language, &dotted_name(&segments)))
        .then_some(Receiver::Package)
}

pub(super) fn declared_class<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    declaration: &SyntaxNode,
) -> Option<TypeId<'db>> {
    let child = declaration.children().find(|child| {
        matches!(
            child.kind(),
            SyntaxKind::CLASS_TYPE | SyntaxKind::KT_USER_TYPE
        )
    })?;
    let segments = crate::navigation::name_segments(&child);
    let enclosing = segments
        .first()
        .map(crate::navigation::enclosing_class_path)
        .unwrap_or_default();
    let tid = crate::navigation::resolve_segments(db, file, &segments, &enclosing)?;
    (!tid.is(db, vlie_salsa::WellKnownType::KotlinBoolean)).then_some(tid)
}
