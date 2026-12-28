// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The constant evaluator for Kotlin: the values of literals, `const val`
//! properties, and the operators and members of the built-in types that
//! can be evaluated from their operands.
//!
//! Like the evaluator for Java, it reads HIR and name resolution alone.
//! A folded value serves editor features independently of the compiler's
//! rules for which expressions can initialize a `const val`.

mod intrinsics;
mod literals;

use intrinsics::{
    byte_short_bitwise, compare_to, floor_div, intrinsic_unary, kotlin_equals, kotlin_mod,
    string_get, trim_margin,
};
use literals::{is_of_integer_literals, is_unsigned_literal_operator_tree, unsigned_literal};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_common::{KotlinVersion, TargetVersions};
use vlie_def::{
    Item, MemberDeclKind, MemberItem, Modifiers, PropertyItem, TypeRef, queries::item_tree,
};
use vlie_hir::{BinaryOp, BodyWithSourceMap, Expr, ExprId, FunctionLoc, LiteralKind, UnaryOp};
use vlie_salsa::{Db, FileId, JvmString, TypeId};
use vlie_types::PrimitiveType;
use vlie_types::constant::{
    BinaryOperator, Constant, UnaryOperator, UnsignedConstant, UnsignedType, fold_binary,
    fold_unary,
};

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
    let bwsm = vlie_hir::function_body(db, func);
    let fim = file_import_map(db, file);
    Evaluator::new(db, func, &bwsm, &fim).eval(expr)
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
        if vlie_def::type_decl(db, owner).is_kotlin_file_facade(db) {
            let Item::Property(property) = tree.items.get(member_index as usize)? else {
                return None;
            };
            (vlie_def::ItemLoc::top_level(member_index), 0, property)
        } else {
            let loc = vlie_def::locate_class_path(tree, &owner.fqn(db).class_path)?;
            let MemberItem::Property(property) = vlie_def::class_member(tree, &loc, member_index)?
            else {
                return None;
            };
            (loc, member_index, property)
        };
    if !property.modifiers.contains(Modifiers::CONST) || !property.has_initializer {
        return None;
    }
    let fim = file_import_map(db, source);
    let declared = match &property.type_ref {
        Some(written) => Some(declared_type(db, &fim, written)?),
        None => None,
    };
    let func = FunctionLoc::of_member(db, file, loc, index);
    let bwsm = vlie_hir::function_body(db, func);
    let init = bwsm.body.body_expr?;
    typed_value(db, func, &bwsm, &fim, init, declared)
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
    let declared = declared_type(db, &fim, expected);
    typed_value(db, func, body, &fim, init, declared)
}

fn typed_value<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    fim: &FileImportMap<'db>,
    init: ExprId<'db>,
    declared: Option<KotlinConstType>,
) -> Option<Constant> {
    let value = Evaluator::new(db, func, bwsm, fim).eval(init)?;
    match declared {
        None => Some(value),
        Some(KotlinConstType::Unsigned(target)) => {
            let Constant::Unsigned(value) = value else {
                return None;
            };
            // Only a literal with the `u` suffix takes its width from the
            // expected type. An operation keeps the type of its overload.
            if target == value.ty()
                || unsigned_literal(bwsm, init).is_some_and(|v| v <= target.max_value())
            {
                Some(Constant::Unsigned(target.from_bits(value.magnitude())))
            } else {
                None
            }
        }
        Some(KotlinConstType::String) => matches!(value, Constant::String(_)).then_some(value),
        Some(KotlinConstType::Primitive(target)) if value.primitive() == Some(target) => {
            Some(value)
        }
        // Operators on integer literals compute in their own type, and a
        // declared `Long` widens the result: `2147483647 + 1` overflows.
        Some(KotlinConstType::Primitive(PrimitiveType::Long)) => (value.primitive()
            == Some(PrimitiveType::Int)
            && is_of_integer_literals(bwsm, init, true))
        .then(|| value.cast(PrimitiveType::Long))
        .flatten(),
        Some(KotlinConstType::Primitive(target)) => {
            let narrows = matches!(target, PrimitiveType::Byte | PrimitiveType::Short);
            (narrows && value.fits(target) && is_of_integer_literals(bwsm, init, false))
                .then(|| value.cast(target))
                .flatten()
        }
    }
}

/// The declared type of a Kotlin constant property.
#[derive(Copy, Clone)]
enum KotlinConstType {
    Primitive(PrimitiveType),
    Unsigned(UnsignedType),
    String,
}

/// Resolve the built-in type of a Kotlin constant property.
fn declared_type<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    written: &TypeRef,
) -> Option<KotlinConstType> {
    let fqn = crate::resolve_type_ref_to_id(db, fim, written)?.fqn(db);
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

struct Evaluator<'a, 'db> {
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &'a BodyWithSourceMap<'db>,
    fim: &'a FileImportMap<'db>,
    versions: TargetVersions,
    memo: FxHashMap<ExprId<'db>, Option<Constant>>,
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
            memo: FxHashMap::default(),
        }
    }

    fn intrinsic_const_eval(&self) -> bool {
        self.versions
            .kotlin_feature_enabled("IntrinsicConstEvaluation")
    }

    fn has_floor_div_mod(&self) -> bool {
        self.versions.kotlin >= KotlinVersion::V1_5
    }

    fn eval(&mut self, expr: ExprId<'db>) -> Option<Constant> {
        if let Some(known) = self.memo.get(&expr) {
            return known.clone();
        }
        let value = self.compute(expr);
        self.memo.insert(expr, value.clone());
        value
    }

    fn compute(&mut self, expr: ExprId<'db>) -> Option<Constant> {
        let bwsm = self.bwsm;
        match &bwsm.body.exprs[expr] {
            Expr::Literal(literal) => match literal.kind {
                // One past `Int` is a `Long`.
                LiteralKind::Int(v) => match i32::try_from(v) {
                    Ok(v) => Some(Constant::Int(v)),
                    Err(_) => Some(Constant::Long(v)),
                },
                LiteralKind::UInt(v) => Some(Constant::Unsigned(match u32::try_from(v) {
                    Ok(v) => UnsignedConstant::Int(v),
                    Err(_) => UnsignedConstant::Long(v),
                })),
                LiteralKind::ULong(v) => Some(Constant::Unsigned(UnsignedConstant::Long(v))),
                _ => super::literal(&literal.kind),
            },
            Expr::UnaryOp { expr, op } => {
                let value = self.eval(*expr)?;
                match op {
                    UnaryOp::Neg | UnaryOp::Plus if matches!(value, Constant::Char(_)) => None,
                    UnaryOp::BitNot => None,
                    _ => fold_unary(super::unary_operator(*op), &value),
                }
            }
            Expr::BinaryOp { lhs, rhs, op } => {
                let (left, right) = (self.eval(*lhs)?, self.eval(*rhs)?);
                match op {
                    BinaryOp::Eq | BinaryOp::Ne
                        if matches!(left, Constant::Unsigned(_))
                            || matches!(right, Constant::Unsigned(_)) =>
                    {
                        let Constant::Unsigned(left) = left else {
                            return None;
                        };
                        left.fold_binary(super::binary_operator(*op)?, &right)
                    }
                    // `==` compares two values of one type.
                    BinaryOp::Eq | BinaryOp::Ne => {
                        let comparable = left.primitive() == right.primitive();
                        comparable
                            .then(|| Constant::Boolean((left == right) == (*op == BinaryOp::Eq)))
                    }
                    _ => operator(super::binary_operator(*op)?, &left, &right),
                }
            }
            Expr::StringConcat(parts) => {
                let mut text = JvmString::from("");
                for &part in parts.iter() {
                    let part = self.eval(part)?;
                    text = text.concat(&kotlin_string(&part));
                }
                Some(Constant::String(text))
            }
            Expr::Call {
                receiver: None,
                method_name,
                args,
                ..
            } => self.unqualified_call(expr, method_name, args),
            Expr::Call {
                receiver: Some(receiver),
                method_name,
                args,
                ..
            } => {
                let receiver = self.eval(*receiver)?;
                match args.as_ref() {
                    [] => unary_member(method_name, &receiver, self.intrinsic_const_eval()),
                    [argument] => {
                        let value = self.eval(*argument)?;
                        let contextual = unsigned_literal(bwsm, *argument).or_else(|| {
                            if let (
                                Constant::Unsigned(UnsignedConstant::Long(_)),
                                Constant::Unsigned(UnsignedConstant::Int(bits)),
                            ) = (&receiver, &value)
                                && matches!(method_name.as_str(), "and" | "or" | "xor")
                                && is_unsigned_literal_operator_tree(bwsm, *argument)
                            {
                                Some(u64::from(*bits))
                            } else {
                                None
                            }
                        });
                        binary_member(
                            method_name,
                            &receiver,
                            &value,
                            contextual,
                            self.intrinsic_const_eval(),
                            self.has_floor_div_mod(),
                        )
                    }
                    _ => None,
                }
            }
            Expr::Path(path) => self.path(expr, &path.segments),
            Expr::Index { base, index } => {
                let base = self.eval(*base)?;
                let index = self.eval(*index)?;
                string_get(&base, &index)
            }
            Expr::FieldAccess { receiver, name } => self
                .qualified(*receiver, name)
                .or_else(|| self.limit(*receiver, name))
                .or_else(|| {
                    (name == "name" && self.intrinsic_const_eval())
                        .then(|| self.named_intrinsic(*receiver))
                        .flatten()
                })
                .or_else(|| property_of(&self.eval(*receiver)?, name)),
            _ => None,
        }
    }

    /// Evaluates unqualified compile-time intrinsic calls (`Char(code)`).
    fn unqualified_call(
        &mut self,
        at: ExprId<'db>,
        method_name: &str,
        args: &[ExprId<'db>],
    ) -> Option<Constant> {
        if method_name != "Char" || !self.intrinsic_const_eval() {
            return None;
        }
        let [arg] = args else {
            return None;
        };
        let char_type = TypeRef::named(Vec::new(), vlie_def::Name::new("Char"));
        if !matches!(
            declared_type(self.db, self.fim, &char_type),
            Some(KotlinConstType::Primitive(PrimitiveType::Char))
        ) {
            return None;
        }
        // Do not fold when a local, member, or top-level declaration shadows
        // `kotlin.Char`.
        let segments = [SmolStr::new_inline("Char")];
        if let Some(resolved) = self.resolve_segments(at, &segments)
            && !matches!(resolved, ResolvedName::Type(_))
        {
            return None;
        }
        let Constant::Int(code) = self.eval(*arg)? else {
            return None;
        };
        u16::try_from(code).ok().map(Constant::Char)
    }

    /// Evaluates `Enum.name` and `KCallable.name` when
    /// `IntrinsicConstEvaluation` is enabled.
    fn named_intrinsic(&mut self, receiver: ExprId<'db>) -> Option<Constant> {
        if let Expr::MethodRef {
            receiver: bound,
            type_ref,
            method_name,
            ..
        } = &self.bwsm.body.exprs[receiver]
        {
            if type_ref.is_some() {
                return Some(Constant::String(method_name.clone().into()));
            }
            if let Some(bound) = *bound {
                return (self.eval(bound).is_some() || self.resolves_to_type(bound))
                    .then(|| Constant::String(method_name.clone().into()));
            }
            let segments = [method_name.clone()];
            return match self.resolve_segments(receiver, &segments)? {
                ResolvedName::Type(_) => Some(Constant::String("<init>".into())),
                ResolvedName::Member { .. }
                | ResolvedName::TopLevelFn { .. }
                | ResolvedName::ScriptProperty { .. } => {
                    Some(Constant::String(method_name.clone().into()))
                }
                _ => None,
            };
        }
        let (at, segments) = self.collect_path(receiver)?;
        let ResolvedName::Member {
            owner,
            member_index,
        } = self.resolve_segments(at, &segments)?
        else {
            return None;
        };
        let decl = vlie_def::type_decl_from(self.db, self.fim.file, owner);
        let members = decl.members(self.db);
        let member = members.iter().find(|m| m.member_index == member_index)?;
        if !matches!(member.kind, MemberDeclKind::EnumConstant { .. }) {
            return None;
        }
        // A Java enum can declare its own `name` field that shadows
        // `kotlin.Enum.name`; that field is not a compile-time constant.
        if members.iter().any(|m| {
            m.name.as_str() == "name"
                && matches!(
                    m.kind,
                    MemberDeclKind::Field { .. } | MemberDeclKind::Property { .. }
                )
        }) {
            return None;
        }
        Some(Constant::String(member.name.as_str().into()))
    }

    fn resolves_to_type(&self, expr: ExprId<'db>) -> bool {
        let Some((at, segments)) = self.collect_path(expr) else {
            return false;
        };
        matches!(
            self.resolve_segments(at, &segments),
            Some(ResolvedName::Type(_))
        )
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
        let scopes = &self.bwsm.scopes;
        let scope = scopes.expr_scopes.get(&at).copied().unwrap_or(scopes.root);
        let path = vlie_hir::Path {
            segments: segments.into(),
        };
        let PathResolution::Resolved(names) = crate::resolve_path(
            self.db,
            self.fim,
            self.func,
            self.bwsm,
            scope,
            &path,
            &crate::WrittenFacts,
        ) else {
            return None;
        };
        names.into_iter().next()
    }

    /// The value of a constant the companion object of a built-in type has,
    /// `Int.MAX_VALUE`.
    fn limit(&self, receiver: ExprId<'db>, name: &str) -> Option<Constant> {
        let Expr::Path(path) = &self.bwsm.body.exprs[receiver] else {
            return None;
        };
        let [class] = &path.segments[..] else {
            return None;
        };
        let class = TypeRef::named(Vec::new(), vlie_def::Name::new(class.as_str()));
        match declared_type(self.db, self.fim, &class)? {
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
    fn qualified(&mut self, receiver: ExprId<'db>, name: &SmolStr) -> Option<Constant> {
        let (at, mut segments) = self.collect_path(receiver)?;
        segments.push(name.clone());
        self.path(at, &segments)
    }

    /// The value of the `const val` the path `segments` at `at` names, or of
    /// the Java constant field.
    fn path(&self, at: ExprId<'db>, segments: &[SmolStr]) -> Option<Constant> {
        // Constant evaluation runs below inference, so what a class inherits
        // through an inferred supertype is unseen here.
        match self.resolve_segments(at, segments)? {
            ResolvedName::Member {
                owner,
                member_index,
            } => super::field_constant(self.db, self.fim.file, owner, member_index),
            _ => None,
        }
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

/// `left op right` for an operator other than `==` and `!=`.
fn operator(op: BinaryOperator, left: &Constant, right: &Constant) -> Option<Constant> {
    use BinaryOperator as B;
    let is_char = |c: &Constant| matches!(c, Constant::Char(_));
    match op {
        // `String.plus` takes anything; nothing else adds a string.
        B::Add if let Constant::String(text) = left => {
            Some(Constant::String(text.concat(&kotlin_string(right))))
        }
        B::Add if matches!(right, Constant::String(_)) => None,
        B::Add | B::Sub | B::Mul | B::Div | B::Rem | B::Lt | B::Le | B::Gt | B::Ge
            if let Constant::Unsigned(left) = left =>
        {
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
            (is_char(left) == is_char(right)).then(|| fold_binary(op, left, right))?
        }
        B::CondAnd | B::CondOr => fold_binary(op, left, right),
        // Kotlin writes the bitwise operators as calls.
        _ => None,
    }
}

/// Kotlin string conversion prints unsigned values in their source range.
fn kotlin_string(value: &Constant) -> JvmString {
    match value {
        Constant::Unsigned(value) => value.magnitude().to_string().into(),
        other => other.java_string(),
    }
}

/// The value of `receiver.name()` for a supported built-in member.
fn unary_member(name: &str, receiver: &Constant, intrinsic_const_eval: bool) -> Option<Constant> {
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
        _ if intrinsic_const_eval => intrinsic_unary(name, receiver),
        _ => None,
    }
}

/// The value of `receiver.name(argument)`, or of the infix call
/// `receiver name argument`, for a member kotlinc evaluates.
fn binary_member(
    name: &str,
    receiver: &Constant,
    argument: &Constant,
    unsigned_literal: Option<u64>,
    intrinsic_const_eval: bool,
    has_floor_div_mod: bool,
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
        "floorDiv" if has_floor_div_mod => floor_div(receiver, argument),
        "mod" if has_floor_div_mod => kotlin_mod(receiver, argument),
        "equals" if intrinsic_const_eval => kotlin_equals(receiver, argument),
        "trimMargin" if intrinsic_const_eval => {
            let (Constant::String(text), Constant::String(prefix)) = (receiver, argument) else {
                return None;
            };
            trim_margin(text, prefix)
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
            if intrinsic_const_eval
                && let Some(result) = byte_short_bitwise(name, receiver, argument)
            {
                return Some(result);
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

#[cfg(test)]
mod tests;
