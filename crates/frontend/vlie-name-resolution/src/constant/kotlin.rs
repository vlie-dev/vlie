// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The constant evaluator for Kotlin: the values of literals, `const val`
//! properties, and the operators and members of the built-in types that
//! can be evaluated from their operands.
//!
//! Like the evaluator for Java, it reads HIR and name resolution alone.
//! A folded value serves editor features independently of the compiler's
//! rules for which expressions can initialize a `const val`.

mod applicability;
mod resolve;

use std::borrow::Cow;

use resolve::NamedIntrinsic;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_constant_evaluation::kotlin_intrinsics::{
    compare_to, floor_div, inc_dec, kotlin_equals, kotlin_mod, string_get,
};
use vlie_constant_evaluation::kotlin_literals::{
    is_of_integer_literals, is_unsigned_literal_operator_tree, unsigned_literal,
};
use vlie_core::TargetVersions;
use vlie_hir_queries::{
    BinaryOp, BodyWithSourceMap, Expr, ExprId, FunctionLoc, LiteralKind, UnaryOp,
};
use vlie_item_tree::{Item, MemberItem, Modifiers, PropertyItem, TypeRef, queries::item_tree};
use vlie_salsa::{Db, FileId, JvmString, SourceFile, TypeId};
use vlie_type_model::constant::{
    BinaryOperator, Constant, ConstantString, MAX_KEPT_UNITS, UnaryOperator, UnsignedConstant,
    UnsignedType, fold_binary, fold_unary,
};
use vlie_type_model::{Nullability, PrimitiveType};

use crate::import_map::{FileImportMap, file_import_map};
use crate::types::{PathResolution, ResolvedName};

/// The value of `expr` in the Kotlin body `func`, when it is a constant
/// expression.
pub(super) fn value<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    expr: ExprId<'db>,
) -> Option<Constant> {
    let file = db.lookup_file(func.file(db))?;
    let bwsm = vlie_hir_queries::function_body(db, func);
    let fim = file_import_map(db, file);
    Evaluator::new(db, func, &bwsm, &fim).eval(expr)
}

/// The value of `expr` in `bwsm`, a body of `func`.
pub(super) fn value_in<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    fim: &FileImportMap<'db>,
    expr: ExprId<'db>,
) -> Option<Constant> {
    Evaluator::new(db, func, bwsm, fim).eval(expr)
}

/// The value of the property at `member_index` of the Kotlin class `owner`,
/// or of its file when `owner` is the file's facade: that of the constant
/// expression which initializes a `const val`, as its declared type reads it.
pub(super) fn property<'db>(
    db: &'db dyn Db,
    file: FileId,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<Constant> {
    let source = db.lookup_file(file)?;
    let tree = item_tree(db, source);
    let (loc, index, property): (_, _, &PropertyItem) =
        if vlie_declaration_index::type_decl(db, owner).is_kotlin_file_facade(db) {
            let Item::Property(property) = tree.items.get(member_index as usize)? else {
                return None;
            };
            (
                vlie_declaration_types::ItemLoc::top_level(member_index),
                0,
                property,
            )
        } else {
            let loc = vlie_declaration_index::locate_class_path(tree, &owner.fqn(db).class_path)?;
            let MemberItem::Property(property) =
                vlie_declaration_index::class_member(tree, &loc, member_index)?
            else {
                return None;
            };
            (loc, member_index, property)
        };
    property_constant_value(db, source, loc, index, property)
}

fn property_constant_value(
    db: &dyn Db,
    source: SourceFile,
    loc: vlie_declaration_types::ItemLoc,
    index: u32,
    property: &PropertyItem,
) -> Option<Constant> {
    if !property.modifiers.contains(Modifiers::CONST) || !property.has_initializer {
        return None;
    }
    let fim = file_import_map(db, source);
    let func = FunctionLoc::of_member(db, source.file_id(db), loc, index);
    let declared = match &property.type_ref {
        Some(written) => Some(declared_type(db, &fim, func, written)?),
        None => None,
    };
    let bwsm = vlie_hir_queries::function_body(db, func);
    let init = bwsm.body.body_expr?;
    typed_value(
        Evaluator::new(db, func, &bwsm, &fim).stored(),
        init,
        declared,
    )
}

fn script_property_constant_cycle_initial(
    _db: &dyn Db,
    _id: salsa::Id,
    _previous: Option<&Option<Constant>>,
    _file: SourceFile,
    _item_index: u32,
) -> Option<Constant> {
    None
}

fn script_property_constant_cycle_recover(
    _db: &dyn Db,
    _cycle: &salsa::Cycle,
    _last: &Option<Constant>,
    _value: Option<Constant>,
    _file: SourceFile,
    _item_index: u32,
) -> Option<Constant> {
    None
}

/// The value of a Kotlin script top-level `const val` at `item_index` in
/// `file`, with Salsa cycle recovery for mutually recursive script constants.
#[salsa::tracked(
    returns(clone),
    cycle_fn = script_property_constant_cycle_recover,
    cycle_initial = script_property_constant_cycle_initial
)]
fn script_property_constant(db: &dyn Db, file: SourceFile, item_index: u32) -> Option<Constant> {
    let tree = item_tree(db, file);
    let Item::Property(property) = tree.items.get(item_index as usize)? else {
        return None;
    };
    property_constant_value(
        db,
        file,
        vlie_declaration_types::ItemLoc::top_level(item_index),
        0,
        property,
    )
}

/// Evaluate the root of a detached Kotlin default in its declaration scope.
pub(super) fn default_value<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    expected: &TypeRef,
) -> Option<Constant> {
    let file = db.lookup_file(func.file(db))?;
    let fim = file_import_map(db, file);
    let init = body.body.body_expr?;
    let expected = non_null_type_ref(expected);
    let declared = declared_type(db, &fim, func, expected.as_ref());
    typed_value(Evaluator::new(db, func, body, &fim), init, declared)
}

/// Strip outer nullability and definitely-non-null wrappers so a nullable
/// parameter type such as `Byte?` still narrows integer-literal defaults.
fn non_null_type_ref(ty: &TypeRef) -> Cow<'_, TypeRef> {
    match ty.unannotated() {
        TypeRef::DefinitelyNonNull(inner) => non_null_type_ref(inner),
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            qualifier_args,
            nullable: Nullability::Nullable,
        } => Cow::Owned(TypeRef::Named {
            qualifier: qualifier.clone(),
            name: name.clone(),
            type_args: type_args.clone(),
            qualifier_args: qualifier_args.clone(),
            nullable: Nullability::NotNull,
        }),
        other => Cow::Borrowed(other),
    }
}

fn typed_value<'db>(
    mut evaluator: Evaluator<'_, 'db>,
    init: ExprId<'db>,
    declared: Option<KotlinConstType>,
) -> Option<Constant> {
    let value = evaluator.eval(init)?;
    match declared {
        None => Some(value),
        Some(target) => evaluator.in_type(init, &value, target),
    }
}

/// The declared type of a Kotlin constant property.
#[derive(Copy, Clone, PartialEq, Eq)]
enum KotlinConstType {
    Primitive(PrimitiveType),
    Unsigned(UnsignedType),
    String,
}

impl KotlinConstType {
    fn of(value: &Constant) -> Self {
        match value {
            Constant::Unsigned(value) => Self::Unsigned(value.ty()),
            other => other.primitive().map_or(Self::String, Self::Primitive),
        }
    }
}

fn builtin_const_type(db: &dyn Db, tid: TypeId<'_>) -> Option<KotlinConstType> {
    let fqn = tid.fqn(db);
    let [name] = &fqn.class_path[..] else {
        return None;
    };
    if fqn.package.as_str() != "kotlin" {
        return None;
    }
    if name.as_str() == "String" {
        return Some(KotlinConstType::String);
    }
    PrimitiveType::from_kotlin_name(name.as_str())
        .map(KotlinConstType::Primitive)
        .or_else(|| UnsignedType::from_kotlin_name(name.as_str()).map(KotlinConstType::Unsigned))
}

/// Resolve the built-in type `written` in the scope of the class around `func`.
fn declared_type<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    written: &TypeRef,
) -> Option<KotlinConstType> {
    if matches!(
        written.unannotated(),
        TypeRef::Named {
            nullable: Nullability::Nullable,
            ..
        }
    ) {
        return None;
    }
    builtin_const_type(db, class_in_scope(db, fim, func, written)?)
}

/// The class `written` names in the scope of the class around `func`.
fn class_in_scope<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    written: &TypeRef,
) -> Option<TypeId<'db>> {
    match crate::enclosing_type_ids(db, func).first() {
        Some(innermost) => crate::resolve_type_ref_to_id_in_class_scope(
            db,
            fim,
            written,
            &innermost.fqn(db).class_path,
        ),
        None => crate::resolve_type_ref_to_id(db, fim, written),
    }
}

enum Task<'db> {
    Visit(ExprId<'db>),
    Resume {
        expr: ExprId<'db>,
        operand: ExprId<'db>,
        fold: Fold<'db>,
    },
}

const _: () = assert!(size_of::<Task<'static>>() <= 24);

enum Evaluation<'db> {
    Value(Constant),
    Operand(ExprId<'db>, Fold<'db>),
}

#[derive(Copy, Clone)]
enum Fold<'db> {
    Unary(UnaryOp),
    BinaryLeft(BinaryOp, ExprId<'db>),
    BinaryRight(BinaryOp, ExprId<'db>),
    StringConcat(u32),
    Cast(KotlinConstType),
    CharCtor,
    CallUnary,
    CallBinaryReceiver(ExprId<'db>),
    CallBinaryArg(ExprId<'db>),
    IndexBase(ExprId<'db>),
    IndexArg(ExprId<'db>),
    BoundCallableRef(ExprId<'db>),
    FieldProperty,
}

struct Evaluator<'a, 'db> {
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &'a BodyWithSourceMap<'db>,
    fim: &'a FileImportMap<'db>,
    versions: TargetVersions,
    /// Whether the value is the one kotlinc stores for a `const val`.
    stored: bool,
    /// Each visited expression. Pending and non-constant expressions hold
    /// `None` so cyclic references evaluate as non-constant.
    memo: FxHashMap<ExprId<'db>, Option<Constant>>,
    worklist: Vec<Task<'db>>,
}

impl<'a, 'db> Evaluator<'a, 'db> {
    fn new(
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        bwsm: &'a BodyWithSourceMap<'db>,
        fim: &'a FileImportMap<'db>,
    ) -> Self {
        let versions = vlie_salsa::resolve_target_versions(db, func.file(db));
        Self {
            db,
            func,
            bwsm,
            fim,
            versions,
            stored: false,
            memo: FxHashMap::default(),
            worklist: Vec::new(),
        }
    }

    /// Evaluates as kotlinc does for a value it stores in the class file. Its
    /// evaluator compares `Float` and `Double` operands by `equals` and
    /// `compareTo`, and the code it generates compares them by IEEE 754.
    fn stored(mut self) -> Self {
        self.stored = true;
        self
    }

    /// The value of `expr`, which is `value` on its own, where a `target` is
    /// expected: the type of a literal can come from there.
    fn in_type(
        &self,
        expr: ExprId<'db>,
        value: &Constant,
        target: KotlinConstType,
    ) -> Option<Constant> {
        if KotlinConstType::of(value) == target {
            return Some(value.clone());
        }
        match target {
            KotlinConstType::Unsigned(target) => {
                let Constant::Unsigned(value) = value else {
                    return None;
                };
                // Only a literal with the `u` suffix takes its width from the
                // expected type. An operation keeps the type of its overload.
                unsigned_literal(self.bwsm, expr)
                    .is_some_and(|literal| literal <= target.max_value())
                    .then(|| Constant::Unsigned(target.from_bits(value.magnitude())))
            }
            KotlinConstType::String => None,
            // Operators on integer literals compute in their own type, and a
            // declared `Long` widens the result: `2147483647 + 1` overflows.
            KotlinConstType::Primitive(PrimitiveType::Long) => (value.primitive()
                == Some(PrimitiveType::Int)
                && is_of_integer_literals(self.bwsm, expr, true))
            .then(|| value.cast(PrimitiveType::Long))
            .flatten(),
            KotlinConstType::Primitive(target) => {
                let narrows = matches!(target, PrimitiveType::Byte | PrimitiveType::Short);
                (narrows && value.fits(target) && is_of_integer_literals(self.bwsm, expr, false))
                    .then(|| value.cast(target))
                    .flatten()
            }
        }
    }

    fn intrinsic_const_eval(&self) -> bool {
        self.versions
            .kotlin_feature_enabled("IntrinsicConstEvaluation")
    }

    fn value(&self, expr: ExprId<'db>) -> Option<&Constant> {
        self.memo.get(&expr)?.as_ref()
    }

    /// Evaluates `expr` iteratively using an explicit heap worklist so deeply
    /// nested expressions never overflow the call stack (`REQ-9889`).
    fn eval(&mut self, expr: ExprId<'db>) -> Option<Constant> {
        if let Some(known) = self.memo.get(&expr) {
            return known.clone();
        }
        self.worklist.push(Task::Visit(expr));
        while let Some(task) = self.worklist.pop() {
            let (expr, next) = match task {
                Task::Visit(expr) => {
                    if self.memo.contains_key(&expr) {
                        continue;
                    }
                    self.memo.insert(expr, None);
                    (expr, self.start(expr))
                }
                Task::Resume {
                    expr,
                    operand,
                    fold,
                } => (expr, self.resume(expr, operand, fold)),
            };
            match next {
                Some(Evaluation::Operand(operand, fold)) => {
                    self.worklist.push(Task::Resume {
                        expr,
                        operand,
                        fold,
                    });
                    self.worklist.push(Task::Visit(operand));
                }
                Some(Evaluation::Value(value)) => {
                    self.memo.insert(expr, Some(value));
                }
                None => {}
            }
        }
        self.value(expr).cloned()
    }

    fn start(&self, expr: ExprId<'db>) -> Option<Evaluation<'db>> {
        use Evaluation::{Operand, Value};

        let bwsm = self.bwsm;
        Some(match &bwsm.body.exprs[expr] {
            Expr::Literal(literal) => {
                if bwsm.body.overflowing_literals.contains(&expr) {
                    return None;
                }
                Value(match literal.kind {
                    // One past `Int` is a `Long`.
                    LiteralKind::Int(v) => match i32::try_from(v) {
                        Ok(v) => Constant::Int(v),
                        Err(_) => Constant::Long(v),
                    },
                    LiteralKind::Long(v) => Constant::Long(v),
                    LiteralKind::UInt(v) => Constant::Unsigned(match u32::try_from(v) {
                        Ok(v) => UnsignedConstant::Int(v),
                        Err(_) => UnsignedConstant::Long(v),
                    }),
                    LiteralKind::ULong(v) => Constant::Unsigned(UnsignedConstant::Long(v)),
                    _ => super::literal(&literal.kind)?,
                })
            }
            Expr::UnaryOp { expr: operand, op } => {
                // `-2147483648` is an `Int` (`Int.MIN_VALUE`) in Kotlin, even
                // though the bare positive magnitude `2147483648` is a `Long`.
                if *op == UnaryOp::Neg
                    && matches!(
                        &bwsm.body.exprs[*operand],
                        Expr::Literal(lit)
                            if matches!(
                                lit.kind,
                                LiteralKind::Int(v) if v == i64::from(i32::MIN).wrapping_neg()
                            )
                    )
                {
                    Value(Constant::Int(i32::MIN))
                } else {
                    Operand(*operand, Fold::Unary(*op))
                }
            }
            Expr::BinaryOp { lhs, rhs, op } => Operand(*lhs, Fold::BinaryLeft(*op, *rhs)),
            Expr::StringConcat(parts) => return self.template_step(parts, 0),
            Expr::Cast {
                expr: operand,
                target_type,
                safe: false,
            } => Operand(
                *operand,
                Fold::Cast(declared_type(self.db, self.fim, self.func, target_type)?),
            ),
            Expr::Call {
                receiver: None,
                method_name,
                args,
                ..
            } => {
                let arg = self.char_code_arg(None, method_name, args)?;
                Operand(arg, Fold::CharCtor)
            }
            Expr::Call {
                receiver: Some(receiver),
                method_name,
                args,
                ..
            } => {
                if let Some(arg) = self.char_code_arg(Some(*receiver), method_name, args) {
                    Operand(arg, Fold::CharCtor)
                } else {
                    match args.as_ref() {
                        [] => Operand(*receiver, Fold::CallUnary),
                        [argument] => Operand(*receiver, Fold::CallBinaryReceiver(*argument)),
                        _ => return None,
                    }
                }
            }
            Expr::Path(path) => Value(self.path(expr, &path.segments)?),
            Expr::Index { base, index } => Operand(*base, Fold::IndexBase(*index)),
            Expr::FieldAccess { receiver, name } => {
                if let Some(value) = self
                    .qualified(*receiver, name)
                    .or_else(|| self.limit(*receiver, name))
                {
                    return Some(Value(value));
                }
                if name == "name"
                    && self.intrinsic_const_eval()
                    && let Some(step) = self.named_intrinsic_step(*receiver)
                {
                    return Some(match step {
                        NamedIntrinsic::Value(value) => Value(value),
                        NamedIntrinsic::BoundRef { bound, method_ref } => {
                            Operand(bound, Fold::BoundCallableRef(method_ref))
                        }
                    });
                }
                Operand(*receiver, Fold::FieldProperty)
            }
            _ => return None,
        })
    }

    fn resume(
        &self,
        expr: ExprId<'db>,
        operand: ExprId<'db>,
        fold: Fold<'db>,
    ) -> Option<Evaluation<'db>> {
        use Evaluation::{Operand, Value};

        let value = self.value(operand)?;
        Some(match fold {
            Fold::Unary(op) => match op {
                UnaryOp::Neg | UnaryOp::Plus if matches!(value, Constant::Char(_)) => return None,
                UnaryOp::BitNot => return None,
                _ => Value(fold_unary(super::unary_operator(op), value)?),
            },
            Fold::BinaryLeft(op, rhs) => Operand(rhs, Fold::BinaryRight(op, operand)),
            Fold::BinaryRight(op, lhs) => {
                let left = self.value(lhs)?;
                Value(fold_kotlin_binary(op, left, value, self.stored)?)
            }
            Fold::StringConcat(index) => {
                let Expr::StringConcat(parts) = &self.bwsm.body.exprs[expr] else {
                    return None;
                };
                return self.template_step(parts, index as usize + 1);
            }
            // `as` converts nothing, so a value keeps the type it has.
            Fold::Cast(target) => {
                if KotlinConstType::of(value) != target {
                    return None;
                }
                Value(value.clone())
            }
            Fold::CharCtor => {
                let Constant::Int(code) = *value else {
                    return None;
                };
                if self.char_is_hidden(expr, operand, value) {
                    return None;
                }
                Value(Constant::Char(u16::try_from(code).ok()?))
            }
            Fold::CallUnary => {
                let Expr::Call { method_name, .. } = &self.bwsm.body.exprs[expr] else {
                    return None;
                };
                Value(
                    unary_member(method_name, value, self.versions)
                        .or_else(|| self.eval_unary_extension(expr, method_name, value))?,
                )
            }
            Fold::CallBinaryReceiver(argument) => Operand(argument, Fold::CallBinaryArg(operand)),
            Fold::CallBinaryArg(receiver_expr) => {
                let Expr::Call { method_name, .. } = &self.bwsm.body.exprs[expr] else {
                    return None;
                };
                let receiver = self.value(receiver_expr)?;
                let contextual = unsigned_literal(self.bwsm, operand).or_else(|| {
                    if let (
                        Constant::Unsigned(UnsignedConstant::Long(_)),
                        Constant::Unsigned(UnsignedConstant::Int(bits)),
                    ) = (receiver, value)
                        && matches!(method_name.as_str(), "and" | "or" | "xor")
                        && is_unsigned_literal_operator_tree(self.bwsm, operand)
                    {
                        Some(u64::from(*bits))
                    } else {
                        None
                    }
                });
                Value(
                    binary_member(method_name, receiver, value, contextual, self.versions)
                        .or_else(|| {
                            self.eval_binary_extension(expr, method_name, receiver, operand, value)
                        })?,
                )
            }
            Fold::IndexBase(index) => Operand(index, Fold::IndexArg(operand)),
            Fold::IndexArg(base) => Value(string_get(self.value(base)?, value)?),
            Fold::BoundCallableRef(method_ref) => {
                Value(self.resolve_bound_callable_ref(method_ref, value)?)
            }
            Fold::FieldProperty => {
                let Expr::FieldAccess { name, .. } = &self.bwsm.body.exprs[expr] else {
                    return None;
                };
                Value(property_of(value, name)?)
            }
        })
    }

    /// Evaluates the next part of a template from `from` on, or joins them
    /// all. `null` is no constant, and a template prints it all the same.
    fn template_step(&self, parts: &[ExprId<'db>], from: usize) -> Option<Evaluation<'db>> {
        let next = parts
            .iter()
            .enumerate()
            .skip(from)
            .find(|&(_, &part)| !self.is_null(part));
        Some(match next {
            Some((index, &part)) => {
                Evaluation::Operand(part, Fold::StringConcat(u32::try_from(index).ok()?))
            }
            None => Evaluation::Value(self.concat_parts(parts)?),
        })
    }

    fn is_null(&self, expr: ExprId<'db>) -> bool {
        matches!(
            &self.bwsm.body.exprs[expr],
            Expr::Literal(literal) if matches!(literal.kind, LiteralKind::Null)
        )
    }

    /// Concatenates already-evaluated template parts in linear time while
    /// preserving lone UTF-16 surrogates. No units are gathered past the
    /// length a constant string is kept at.
    fn concat_parts(&self, parts: &[ExprId<'db>]) -> Option<Constant> {
        let mut text = String::new();
        let mut units: Option<Vec<u16>> = None;
        let mut len = 0usize;
        // The value so far, once it is too long to keep.
        let mut long: Option<ConstantString> = None;
        for &part in parts {
            let piece = if self.is_null(part) {
                "null".into()
            } else {
                kotlin_string(self.value(part)?)
            };
            len = len.saturating_add(piece.utf16_len());
            let kept = piece.text().filter(|_| len <= MAX_KEPT_UNITS);
            let Some(piece) = kept else {
                let start = long
                    .take()
                    .unwrap_or_else(|| joined(std::mem::take(&mut text), units.take()));
                long = Some(start.concat(&piece));
                continue;
            };
            match (&mut units, piece.as_str()) {
                (None, Some(s)) => text.push_str(s),
                (None, None) => {
                    let mut buf: Vec<u16> = text.encode_utf16().collect();
                    let piece_units = piece.to_units();
                    buf.extend(piece_units);
                    units = Some(buf);
                }
                (Some(buf), Some(s)) => buf.extend(s.encode_utf16()),
                (Some(buf), None) => {
                    let piece_units = piece.to_units();
                    buf.extend(piece_units);
                }
            }
        }
        let result = long.unwrap_or_else(|| joined(text, units));
        Some(Constant::String(result))
    }

    fn collect_path(&self, expr: ExprId<'db>) -> Option<(ExprId<'db>, Vec<SmolStr>)> {
        let exprs = &self.bwsm.body.exprs;
        let mut names = Vec::new();
        let mut at = expr;
        let first = loop {
            match &exprs[at] {
                Expr::Path(path) => break path,
                Expr::FieldAccess { receiver, name } => {
                    names.push(name.clone());
                    at = *receiver;
                }
                _ => return None,
            }
        };
        let segments: Vec<SmolStr> = first
            .segments
            .iter()
            .cloned()
            .chain(names.into_iter().rev())
            .collect();
        Some((at, segments))
    }

    fn resolve_segments(&self, at: ExprId<'db>, segments: &[SmolStr]) -> Option<ResolvedName<'db>> {
        self.resolve_segments_all(at, segments)?.into_iter().next()
    }

    /// The value of a constant the companion object of a built-in type has,
    /// such as `Int.MAX_VALUE` or `kotlin.Long.MIN_VALUE`, without falling
    /// back when the receiver resolves to a shadowing declaration.
    fn limit(&self, receiver: ExprId<'db>, name: &str) -> Option<Constant> {
        let (at, mut segments) = self.collect_path(receiver)?;
        // `Int.Companion.MAX_VALUE` is `Int.MAX_VALUE`.
        if segments.len() > 1 && segments.last().is_some_and(|last| last == "Companion") {
            segments.pop();
        }
        let const_type = match self.resolve_segments_raw(at, &segments) {
            PathResolution::Resolved(names) => {
                let ResolvedName::Type(tid) = *names.first()? else {
                    return None;
                };
                builtin_const_type(self.db, tid)?
            }
            PathResolution::NeedsInference { .. } => return None,
            PathResolution::Unresolved => {
                // Synthetic Kotlin builtins (when `kotlin-stdlib` is absent
                // from the classpath) still resolve via `declared_type`.
                let [pkg, class] = segments.as_slice() else {
                    return None;
                };
                if pkg.as_str() != "kotlin" {
                    return None;
                }
                let ty = TypeRef::named(
                    vec![vlie_item_tree::Name::new("kotlin")],
                    vlie_item_tree::Name::new(class.as_str()),
                );
                declared_type(self.db, self.fim, self.func, &ty)?
            }
        };
        match const_type {
            KotlinConstType::Primitive(of) => companion_constant(of, name),
            KotlinConstType::Unsigned(of) => match name {
                "MIN_VALUE" => Some(Constant::Unsigned(of.from_bits(0))),
                "MAX_VALUE" => Some(Constant::Unsigned(of.from_bits(of.max_value()))),
                "SIZE_BYTES" => Some(Constant::Int((of.bits() / 8) as i32)),
                "SIZE_BITS" => Some(Constant::Int(of.bits() as i32)),
                _ => None,
            },
            KotlinConstType::String => None,
        }
    }

    /// The value of the property `name` read through the names `receiver`
    /// writes, `a.b.Palette.RED`.
    fn qualified(&self, receiver: ExprId<'db>, name: &SmolStr) -> Option<Constant> {
        let (at, mut segments) = self.collect_path(receiver)?;
        segments.push(name.clone());
        self.path(at, &segments)
    }

    /// The value of the `const val` the path `segments` at `at` names, or of
    /// the Java constant field.
    fn path(&self, at: ExprId<'db>, segments: &[SmolStr]) -> Option<Constant> {
        // Constant evaluation runs below inference, so what a class inherits
        // through an inferred supertype is unseen here.
        let found = match segments {
            // A name read alone, which no function of the name answers.
            [name] => {
                let scopes = &self.bwsm.scopes;
                crate::resolve_kotlin_variable_in_body(
                    self.db,
                    self.fim,
                    self.func,
                    self.bwsm,
                    scopes.scope_of(at),
                    name,
                    &crate::WrittenFacts,
                )
                .into_iter()
                .next()
            }
            _ => match self.resolve_segments_raw(at, segments) {
                PathResolution::Resolved(names) => names.into_iter().next(),
                PathResolution::NeedsInference { .. } => None,
                PathResolution::Unresolved => self.package_property(at, segments),
            },
        };
        match found? {
            ResolvedName::Member {
                owner,
                member_index,
            } => super::field_constant(self.db, self.fim.file, owner, member_index),
            ResolvedName::ScriptProperty { file, item_index } => {
                let source = self.db.lookup_file(file)?;
                script_property_constant(self.db, source, item_index)
            }
            _ => None,
        }
    }
}

/// The string of a template's gathered parts: `text`, or `units` when a part
/// had a lone surrogate.
fn joined(text: String, units: Option<Vec<u16>>) -> ConstantString {
    match units {
        Some(buf) => JvmString::from_units(&buf).into(),
        None => JvmString::from(text).into(),
    }
}

/// Evaluates `left op right` for a Kotlin binary operator. Code that runs
/// compares `Float` and `Double` operands by IEEE 754 (`NaN != NaN`,
/// `-0.0 == 0.0`), and a value that is `stored` by `equals` and `compareTo`.
fn fold_kotlin_binary(
    op: BinaryOp,
    left: &Constant,
    right: &Constant,
    stored: bool,
) -> Option<Constant> {
    let floating = |c: &Constant| matches!(c, Constant::Float(_) | Constant::Double(_));
    let ieee754 = !stored && (floating(left) || floating(right));
    match op {
        BinaryOp::Eq | BinaryOp::Ne => {
            if KotlinConstType::of(left) != KotlinConstType::of(right) {
                return None;
            }
            if ieee754 {
                return fold_binary(super::binary_operator(op)?, left, right);
            }
            Some(Constant::Boolean((left == right) == (op == BinaryOp::Eq)))
        }
        BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge if !ieee754 => {
            let Constant::Int(order) = compare_to(left, right)? else {
                return None;
            };
            Some(Constant::Boolean(match op {
                BinaryOp::Lt => order < 0,
                BinaryOp::Le => order <= 0,
                BinaryOp::Gt => order > 0,
                _ => order >= 0,
            }))
        }
        _ => operator(super::binary_operator(op)?, left, right),
    }
}

/// The value of the constant `name` in the companion object of the built-in
/// type `of`.
fn companion_constant(of: PrimitiveType, name: &str) -> Option<Constant> {
    use PrimitiveType as P;
    if of == P::Float {
        return Some(match name {
            "MIN_VALUE" => Constant::Float(f32::from_bits(1)),
            "MAX_VALUE" => Constant::Float(f32::MAX),
            "NaN" => Constant::Float(f32::NAN),
            "POSITIVE_INFINITY" => Constant::Float(f32::INFINITY),
            "NEGATIVE_INFINITY" => Constant::Float(f32::NEG_INFINITY),
            "SIZE_BYTES" => Constant::Int(4),
            "SIZE_BITS" => Constant::Int(32),
            _ => return None,
        });
    }
    if of == P::Double {
        return Some(match name {
            "MIN_VALUE" => Constant::Double(f64::from_bits(1)),
            "MAX_VALUE" => Constant::Double(f64::MAX),
            "NaN" => Constant::Double(f64::NAN),
            "POSITIVE_INFINITY" => Constant::Double(f64::INFINITY),
            "NEGATIVE_INFINITY" => Constant::Double(f64::NEG_INFINITY),
            "SIZE_BYTES" => Constant::Int(8),
            "SIZE_BITS" => Constant::Int(64),
            _ => return None,
        });
    }
    let (min, max, bytes) = match of {
        P::Char if let Some(unit) = surrogate_bound(name) => return Some(Constant::Char(unit)),
        P::Byte => (i64::from(i8::MIN), i64::from(i8::MAX), 1),
        P::Short => (i64::from(i16::MIN), i64::from(i16::MAX), 2),
        P::Int => (i64::from(i32::MIN), i64::from(i32::MAX), 4),
        P::Long => (i64::MIN, i64::MAX, 8),
        P::Char => (0, i64::from(u16::MAX), 2),
        P::Float | P::Double | P::Boolean => return None,
    };
    match name {
        "MIN_VALUE" => Constant::Long(min).cast(of),
        "MAX_VALUE" => Constant::Long(max).cast(of),
        "SIZE_BYTES" => Some(Constant::Int(bytes)),
        "SIZE_BITS" => Some(Constant::Int(bytes * 8)),
        _ => None,
    }
}

/// The value of a constant that `Char.Companion` has for the surrogates.
fn surrogate_bound(name: &str) -> Option<u16> {
    Some(match name {
        "MIN_HIGH_SURROGATE" | "MIN_SURROGATE" => 0xD800,
        "MAX_HIGH_SURROGATE" => 0xDBFF,
        "MIN_LOW_SURROGATE" => 0xDC00,
        "MAX_LOW_SURROGATE" | "MAX_SURROGATE" => 0xDFFF,
        _ => return None,
    })
}

/// `left op right` for an arithmetic or logical operator, or for a comparison
/// with a `Float` or `Double` operand.
fn operator(op: BinaryOperator, left: &Constant, right: &Constant) -> Option<Constant> {
    use BinaryOperator as B;
    let is_char = |c: &Constant| matches!(c, Constant::Char(_));
    match op {
        // `String.plus` takes anything; nothing else adds a string.
        B::Add if let Constant::String(text) = left => {
            Some(Constant::String(text.concat(&kotlin_string(right))))
        }
        B::Add if matches!(right, Constant::String(_)) => None,
        B::Add | B::Sub | B::Mul | B::Div | B::Rem if let Constant::Unsigned(left) = left => {
            left.fold_binary(op, right)
        }
        // `Char` adds and subtracts an `Int`, and subtracts a `Char`.
        B::Add | B::Sub if is_char(left) || is_char(right) => match (left, right) {
            (Constant::Char(_), Constant::Int(_)) => {
                fold_binary(op, left, right)?.cast(PrimitiveType::Char)
            }
            (Constant::Char(_), Constant::Char(_)) if op == B::Sub => fold_binary(op, left, right),
            _ => None,
        },
        B::Add | B::Sub | B::Mul | B::Div | B::Rem => {
            (!is_char(left) && !is_char(right)).then(|| fold_binary(op, left, right))?
        }
        B::Lt | B::Le | B::Gt | B::Ge => {
            (!is_char(left) && !is_char(right)).then(|| fold_binary(op, left, right))?
        }
        B::CondAnd | B::CondOr => fold_binary(op, left, right),
        // Kotlin writes the bitwise operators as calls.
        _ => None,
    }
}

/// Kotlin string conversion prints unsigned values in their source range.
fn kotlin_string(value: &Constant) -> ConstantString {
    match value {
        Constant::Unsigned(value) => value.magnitude().to_string().into(),
        other => other.java_string(),
    }
}

/// The value of `receiver.name()` for a supported built-in member.
fn unary_member(name: &str, receiver: &Constant, versions: TargetVersions) -> Option<Constant> {
    use PrimitiveType as P;
    if let Some(target) = name
        .strip_prefix("to")
        .and_then(UnsignedType::from_kotlin_name)
    {
        return target.convert(receiver);
    }
    let number = |target| {
        if let Constant::Unsigned(value) = receiver {
            return value.to_signed(target);
        }
        (receiver.primitive()? != P::Boolean)
            .then(|| receiver.cast(target))
            .flatten()
    };
    match name {
        "toByte" => number(P::Byte),
        "toShort" => number(P::Short),
        "toInt" => number(P::Int),
        "toLong" => number(P::Long),
        "toChar" => number(P::Char),
        "toFloat" => number(P::Float),
        "toDouble" => number(P::Double),
        "toString" => Some(Constant::String(kotlin_string(receiver))),
        "not" => fold_unary(UnaryOperator::Not, receiver),
        "inv" if let Constant::Unsigned(value) = receiver => {
            value.fold_unary(UnaryOperator::BitNot)
        }
        "inv" if matches!(receiver, Constant::Int(_) | Constant::Long(_)) => {
            fold_unary(UnaryOperator::BitNot, receiver)
        }
        "unaryMinus" | "unaryPlus" if matches!(receiver, Constant::Char(_)) => None,
        "unaryMinus" => fold_unary(UnaryOperator::Neg, receiver),
        "unaryPlus" => fold_unary(UnaryOperator::Plus, receiver),
        "inc" | "dec" if versions.kotlin_feature_enabled("IntrinsicConstEvaluation") => {
            inc_dec(name, receiver)
        }
        _ => None,
    }
}

/// The value of `receiver.name(argument)`, or of the infix call
/// `receiver name argument`, for a built-in member kotlinc evaluates.
fn binary_member(
    name: &str,
    receiver: &Constant,
    argument: &Constant,
    unsigned_literal: Option<u64>,
    versions: TargetVersions,
) -> Option<Constant> {
    use BinaryOperator as B;
    let is_whole = matches!(receiver, Constant::Int(_) | Constant::Long(_));
    let is_same = receiver.primitive() == argument.primitive();
    let is_boolean = matches!(receiver, Constant::Boolean(_));
    match name {
        "plus" => operator(B::Add, receiver, argument),
        "minus" => operator(B::Sub, receiver, argument),
        "times" => operator(B::Mul, receiver, argument),
        "div" => operator(B::Div, receiver, argument),
        "rem" => operator(B::Rem, receiver, argument),
        "get" => string_get(receiver, argument),
        "compareTo" => compare_to(receiver, argument),
        "floorDiv" | "mod"
            if matches!(receiver, Constant::Unsigned(_))
                && versions.kotlin_feature_enabled("IntrinsicConstEvaluation") =>
        {
            if name == "mod" {
                kotlin_mod(receiver, argument)
            } else {
                floor_div(receiver, argument)
            }
        }
        "equals" if versions.kotlin_feature_enabled("IntrinsicConstEvaluation") => {
            Some(kotlin_equals(receiver, argument))
        }
        "shl" | "shr" | "ushr" => {
            let op = match name {
                "shl" => B::Shl,
                "shr" => B::Shr,
                _ => B::UShr,
            };
            if let Constant::Unsigned(value) = receiver {
                return value.fold_binary(op, argument);
            }
            (is_whole && matches!(argument, Constant::Int(_)))
                .then(|| fold_binary(op, receiver, argument))?
        }
        "and" | "or" | "xor" => {
            let op = match name {
                "and" => B::BitAnd,
                "or" => B::BitOr,
                _ => B::BitXor,
            };
            if let Constant::Unsigned(value) = receiver {
                let ty = value.ty();
                let contextual = unsigned_literal
                    .filter(|bits| *bits <= ty.max_value())
                    .map(|bits| Constant::Unsigned(ty.from_bits(bits)));
                return value.fold_binary(op, contextual.as_ref().unwrap_or(argument));
            }
            (is_same && (is_whole || is_boolean)).then(|| fold_binary(op, receiver, argument))?
        }
        _ => None,
    }
}

/// The value of `receiver.name` for a property kotlinc evaluates:
/// `String.length` and `Char.code`.
fn property_of(receiver: &Constant, name: &str) -> Option<Constant> {
    match (receiver, name) {
        (Constant::String(text), "length") => {
            i32::try_from(text.utf16_len()).ok().map(Constant::Int)
        }
        (Constant::Char(unit), "code") => Some(Constant::Int(i32::from(*unit))),
        _ => None,
    }
}
