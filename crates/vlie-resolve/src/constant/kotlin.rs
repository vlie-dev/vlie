// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The constant evaluator for Kotlin: the values of literals, `const val`
//! properties, and the operators and members of the built-in types that
//! can be evaluated from their operands.
//!
//! Like the evaluator for Java, it reads HIR and name resolution alone.
//! A folded value serves editor features independently of the compiler's
//! rules for which expressions can initialize a `const val`.

mod literals;

use literals::{is_of_integer_literals, is_unsigned_literal_operator_tree, unsigned_literal};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_def::{Item, MemberItem, Modifiers, PropertyItem, TypeRef, queries::item_tree};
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
    memo: FxHashMap<ExprId<'db>, Option<Constant>>,
}

impl<'a, 'db> Evaluator<'a, 'db> {
    fn new(
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        bwsm: &'a BodyWithSourceMap<'db>,
        fim: &'a FileImportMap<'db>,
    ) -> Self {
        Self {
            db,
            func,
            bwsm,
            fim,
            memo: FxHashMap::default(),
        }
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
                receiver: Some(receiver),
                method_name,
                args,
                ..
            } => {
                let receiver = self.eval(*receiver)?;
                match args.as_ref() {
                    [] => unary_member(method_name, &receiver),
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
                        binary_member(method_name, &receiver, &value, contextual)
                    }
                    _ => None,
                }
            }
            Expr::Path(path) => self.path(expr, &path.segments),
            Expr::FieldAccess { receiver, name } => self
                .qualified(*receiver, name)
                .or_else(|| self.limit(*receiver, name))
                .or_else(|| property_of(&self.eval(*receiver)?, name)),
            _ => None,
        }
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
        let exprs = &self.bwsm.body.exprs;
        let mut names = vec![name.clone()];
        let mut at = receiver;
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
        self.path(at, &segments)
    }

    /// The value of the `const val` the path `segments` at `at` names, or of
    /// the Java constant field.
    fn path(&self, at: ExprId<'db>, segments: &[SmolStr]) -> Option<Constant> {
        let scopes = &self.bwsm.scopes;
        let scope = scopes.expr_scopes.get(&at).copied().unwrap_or(scopes.root);
        let path = vlie_hir::Path {
            segments: segments.into(),
        };
        // Constant evaluation runs below inference, so what a class inherits
        // through an inferred supertype is unseen here.
        let PathResolution::Resolved(names) = crate::resolve_path(
            self.db,
            self.fim,
            self.func,
            self.bwsm,
            scope,
            &path,
            &crate::WrittenSupertypes,
        ) else {
            return None;
        };
        match names.first()? {
            ResolvedName::Member {
                owner,
                member_index,
            } => super::field_constant(self.db, self.fim.file, *owner, *member_index),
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
fn unary_member(name: &str, receiver: &Constant) -> Option<Constant> {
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
        "inv" => matches!(receiver, Constant::Int(_) | Constant::Long(_))
            .then(|| fold_unary(UnaryOperator::BitNot, receiver))?,
        "unaryMinus" | "unaryPlus" if matches!(receiver, Constant::Char(_)) => None,
        "unaryMinus" => fold_unary(UnaryOperator::Neg, receiver),
        "unaryPlus" => fold_unary(UnaryOperator::Plus, receiver),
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

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    /// The built-in types a declared type or a call names, which the test
    /// database has no library for.
    const BUILTINS: &str = "package kotlin\nclass Int\nclass Long\nclass Byte\nclass Short\nclass Char\nclass Boolean\nclass Double\nclass Float\nclass String\nclass UByte\nclass UShort\nclass UInt\nclass ULong\n";

    /// The value of the `const val` `name` of the Kotlin file `source`, a
    /// member of `class` or a top-level one.
    fn constant(source: &str, class: Option<&str>, name: &str) -> Option<Constant> {
        let mut db = TestDb::new();
        db.add_kotlin(BUILTINS);
        let (file, _) = db.add_kotlin(source);
        db.seal_workspace();
        let db = db.db();
        match class {
            Some(class) => {
                let mut path = class.split('.');
                let mut owner = vlie_def::resolve_type_id(db, "", path.next()?)?;
                for nested in path {
                    owner = vlie_def::declared_nested_type_id(db, owner, nested)?;
                }
                let index = vlie_def::type_decl(db, owner)
                    .members(db)
                    .iter()
                    .find(|m| m.name.as_str() == name)?
                    .member_index;
                super::super::field_constant(db, file.file_id(db), owner, index)
            }
            None => {
                let owner = vlie_def::source_facade(db, file)?;
                let index = item_tree(db, file).items.iter().position(
                    |item| matches!(item, Item::Property(p) if p.name.as_str() == name),
                )?;
                super::super::field_constant(db, file.file_id(db), owner, index as u32)
            }
        }
    }

    fn top_level(declaration: &str) -> Option<Constant> {
        constant(&format!("const val X{declaration}\n"), None, "X")
    }

    #[test]
    fn operators_and_members_fold_as_kotlinc_folds_them() {
        use Constant as C;
        for (written, value) in [
            (" = 1 + 2 * 3", C::Int(7)),
            (" = 0xFF112233.toInt()", C::Int(0xFF11_2233_u32 as i32)),
            (" = 1 shl 4 or 3", C::Int(19)),
            (" = 5.inv() and 0xF", C::Int(10)),
            (" = 7L % 4", C::Long(3)),
            (" = 'a' + 1", C::Char(u16::from(b'b'))),
            (" = 'c' - 'a'", C::Int(2)),
            (" = 'a'.code", C::Int(97)),
            (" = \"ab\".length", C::Int(2)),
            (" = \"a\" + 1 + 'c'", C::String("a1c".into())),
            (" = \"n=${1 + 2}\"", C::String("n=3".into())),
            (" = !(1 < 2) || 'a' < 'b'", C::Boolean(true)),
            (" = 1.5 == 1.5", C::Boolean(true)),
            (" = 3.9.toInt()", C::Int(3)),
            (" = Int.MAX_VALUE + 1", C::Int(i32::MIN)),
            (" = Long.MIN_VALUE", C::Long(i64::MIN)),
            (" = Char.MAX_VALUE", C::Char(u16::MAX)),
            (" = Byte.SIZE_BITS", C::Int(8)),
            (": Long = 5", C::Long(5)),
            (": Long = 2147483647 + 1", C::Long(-2_147_483_648)),
            (": Long = 2147483648 + 1", C::Long(2_147_483_649)),
            (": Long = 2147483647 + 1 + 2147483648", C::Long(0)),
            (": Long = 365 * 24 * 3600 * 1000", C::Long(1_471_228_928)),
            (": Byte = -(-5)", C::Byte(5)),
            (": Byte = -128", C::Byte(-128)),
            (": Short = 7", C::Short(7)),
        ] {
            assert_eq!(top_level(written), Some(value), "{written}");
        }
    }

    #[test]
    fn unsigned_operators_and_conversions_preserve_width_and_value() {
        use Constant as C;
        use UnsignedConstant as U;
        for (written, expected) in [
            (" = 1u", C::Unsigned(U::Int(1))),
            (" = 4294967296u", C::Unsigned(U::Long(4_294_967_296))),
            (": UByte = (255u)", C::Unsigned(U::Byte(255))),
            (": UShort = 65535u", C::Unsigned(U::Short(65_535))),
            (": ULong = 1u", C::Unsigned(U::Long(1))),
            (" = 1uL", C::Unsigned(U::Long(1))),
            (" = 1u.toLong()", C::Long(1)),
            (" = 0xFFu shl 24", C::Unsigned(U::Int(0xFF00_0000))),
            (" = UInt.MAX_VALUE", C::Unsigned(U::Int(u32::MAX))),
            (" = ULong.MIN_VALUE", C::Unsigned(U::Long(0))),
            (" = UShort.SIZE_BITS", C::Int(16)),
            (" = UInt.MAX_VALUE.toLong()", C::Long(4_294_967_295)),
            (" = ULong.MAX_VALUE.toLong()", C::Long(-1)),
            (" = UInt.MAX_VALUE.toInt()", C::Int(-1)),
            (
                " = ULong.MAX_VALUE.toDouble()",
                C::Double(18_446_744_073_709_551_616.0),
            ),
            (
                " = 9_223_372_586_610_589_697uL.toFloat()",
                C::Float(f32::from_bits(0x5F00_0000)),
            ),
            (" = (-1).toUInt()", C::Unsigned(U::Int(u32::MAX))),
            (" = (-1).toULong()", C::Unsigned(U::Long(u64::MAX))),
            (" = 4.5.toUInt()", C::Unsigned(U::Int(4))),
            (" = 1u.toUByte() + 2uL", C::Unsigned(U::Long(3))),
            (" = UInt.MAX_VALUE + 1u", C::Unsigned(U::Int(0))),
            (
                " = ULong.MAX_VALUE - 1u",
                C::Unsigned(U::Long(u64::MAX - 1)),
            ),
            (" = 0xffffffffu * 2u", C::Unsigned(U::Int(4_294_967_294))),
            (" = UInt.MAX_VALUE / 2u", C::Unsigned(U::Int(2_147_483_647))),
            (" = ULong.MAX_VALUE % 7u", C::Unsigned(U::Long(1))),
            (" = UInt.MAX_VALUE shr 31", C::Unsigned(U::Int(1))),
            (
                " = ULong.MAX_VALUE xor 1uL",
                C::Unsigned(U::Long(u64::MAX - 1)),
            ),
            (" = 0xffu and 0x7fu", C::Unsigned(U::Int(127))),
            (
                " = 0xff000000u or 0xff0000u",
                C::Unsigned(U::Int(0xFFFF_0000)),
            ),
            (" = 1u.inv()", C::Unsigned(U::Int(4_294_967_294))),
            (" = 0u.toUByte().inv()", C::Unsigned(U::Byte(255))),
            (" = 3u.toUByte() and 1u", C::Unsigned(U::Byte(1))),
            (" = 3u.toUShort() or 4u", C::Unsigned(U::Short(7))),
            (" = 3uL and (1u or 2u)", C::Unsigned(U::Long(3))),
            (" = 0uL or (1u shl 2)", C::Unsigned(U::Long(4))),
            (" = 0uL or 1u.plus(2u)", C::Unsigned(U::Long(3))),
            (
                " = 0xFFFF0000uL xor (1u + 2u)",
                C::Unsigned(U::Long(0xFFFF_0003)),
            ),
            (" = 0uL or (0xFFFFFFFFu + 1u)", C::Unsigned(U::Long(0))),
            (" = 3uL xor 1u", C::Unsigned(U::Long(2))),
            (" = 0u.toUShort().inv()", C::Unsigned(U::Short(65_535))),
            (
                " = 241u.toUByte() and 15u.toUByte()",
                C::Unsigned(U::Byte(1)),
            ),
            (
                " = 1uL shl 127",
                C::Unsigned(U::Long(9_223_372_036_854_775_808)),
            ),
            (" = 0x8000000000000000uL shr 63", C::Unsigned(U::Long(1))),
            (" = UByte.MAX_VALUE.toByte()", C::Byte(-1)),
            (" = UShort.MAX_VALUE.toShort()", C::Short(-1)),
            (" = 1.0e30.toULong()", C::Unsigned(U::Long(u64::MAX))),
            (" = (-1.0).toUInt()", C::Unsigned(U::Int(0))),
            (" = 1u < 2uL", C::Boolean(true)),
            (" = UInt.MAX_VALUE > 1u", C::Boolean(true)),
            (" = 2uL >= 2u", C::Boolean(true)),
            (" = 2u <= 2uL", C::Boolean(true)),
            (" = 1u == 1u", C::Boolean(true)),
            (" = 1u != 2u", C::Boolean(true)),
            (r#" = "${UInt.MAX_VALUE}""#, C::String("4294967295".into())),
            (
                r#" = "argb=" + UInt.MAX_VALUE"#,
                C::String("argb=4294967295".into()),
            ),
        ] {
            assert_eq!(top_level(written), Some(expected), "{written}");
        }
    }

    #[test]
    fn what_kotlinc_does_not_evaluate_has_no_value() {
        for written in [
            " = 1 / 0",
            " = 1u / 0u",
            " = 1uL % 0u",
            " = 1 + 1u",
            " = 1u + 1",
            " = 1u == 1uL",
            " = 1u == 1",
            " = -1u",
            " = 1u.toUByte() and (1u + 2u)",
            " = 1u.toUShort() and (1u or 2u)",
            " = 3uL and 1u.inv()",
            " = 1u ushr 1",
            " = 1u.toUByte() and 256u",
            " = 1u.toUByte() and 1uL",
            ": UByte = 256u",
            ": UByte = 1uL",
            ": UInt = 1",
            ": ULong = 1u + 2u",
            " = 1 + 'a'",
            " = 'a' * 2",
            " = 1 + \"a\"",
            " = -'a'",
            " = if (true) 1 else 2",
            " = listOf(1)",
            ": Byte = 200",
            ": Byte = 1 + 2",
            ": Int = 1L",
            " = X",
        ] {
            assert_eq!(top_level(written), None, "{written}");
        }
        assert_eq!(constant("val X = 1\n", None, "X"), None);
    }

    #[test]
    fn a_const_val_reads_others_by_simple_and_qualified_names() {
        let source = "const val A = 2\n\
            object O { const val B = A + 1 }\n\
            class C { companion object { const val D = O.B * 2 }\n\
                object N { const val E = D + C.D + C.Companion.D } }\n\
            const val F = C.N.E + O.B\n";
        assert_eq!(constant(source, Some("O"), "B"), Some(Constant::Int(3)));
        assert_eq!(constant(source, Some("C.N"), "E"), Some(Constant::Int(18)));
        assert_eq!(constant(source, None, "F"), Some(Constant::Int(21)));
    }

    /// Two constants that read each other have no value, whichever is asked
    /// for first.
    #[test]
    fn constants_that_read_each_other_have_no_value() {
        let source = "const val A = B + 1\nconst val B = A + 1\n";
        assert_eq!(constant(source, None, "A"), None);
        assert_eq!(constant(source, None, "B"), None);
    }
}
