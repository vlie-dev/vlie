// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The constant evaluator for Kotlin: the values of literals, `const val`
//! properties, and the operators and members of the built-in types that
//! kotlinc evaluates at compile time.
//!
//! Like the evaluator for Java, it reads HIR and name resolution alone. An
//! expression of an unsigned type has no value here.

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_def::{Item, MemberItem, Modifiers, PropertyItem, TypeRef, queries::item_tree};
use vlie_hir::{BinaryOp, BodyWithSourceMap, Expr, ExprId, FunctionLoc, LiteralKind, UnaryOp};
use vlie_salsa::{Db, FileId, TypeId};
use vlie_types::PrimitiveType;
use vlie_types::constant::{BinaryOperator, Constant, UnaryOperator, fold_binary, fold_unary};

use super::ConstType;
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
    let value = Evaluator::new(db, func, &bwsm, &fim).eval(init)?;
    match declared {
        None => Some(value),
        Some(ConstType::String) => matches!(value, Constant::String(_)).then_some(value),
        Some(ConstType::Primitive(target)) if value.primitive() == Some(target) => Some(value),
        // Operators on integer literals compute in their own type, and a
        // declared `Long` widens the result: `2147483647 + 1` overflows.
        Some(ConstType::Primitive(PrimitiveType::Long)) => (value.primitive()
            == Some(PrimitiveType::Int)
            && is_of_integer_literals(&bwsm, init, true))
        .then(|| value.cast(PrimitiveType::Long))
        .flatten(),
        Some(ConstType::Primitive(target)) => {
            let narrows = matches!(target, PrimitiveType::Byte | PrimitiveType::Short);
            (narrows && value.fits(target) && is_of_integer_literals(&bwsm, init, false))
                .then(|| value.cast(target))
                .flatten()
        }
    }
}

/// The type of a `const val` as declared: a built-in value type with a JVM
/// primitive, or `String`.
fn declared_type<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    written: &TypeRef,
) -> Option<ConstType> {
    let fqn = crate::resolve_type_ref_to_id(db, fim, written)?.fqn(db);
    let [name] = &fqn.class_path[..] else {
        return None;
    };
    if fqn.package.as_str() != "kotlin" {
        return None;
    }
    if name.as_str() == "String" {
        return Some(ConstType::String);
    }
    PrimitiveType::from_kotlin_name(name.as_str()).map(ConstType::Primitive)
}

/// Whether `expr` is an integer literal without a suffix, or an operator on
/// such literals alone, whose type kotlinc takes from what is expected of it.
/// A `Byte` or a `Short` takes a signed literal, and only a `Long` the result
/// of a `binary` operator.
fn is_of_integer_literals<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    expr: ExprId<'db>,
    binary: bool,
) -> bool {
    match &bwsm.body.exprs[expr] {
        Expr::Literal(literal) => matches!(literal.kind, LiteralKind::Int(_)),
        Expr::UnaryOp {
            expr,
            op: UnaryOp::Neg | UnaryOp::Plus,
        } => is_of_integer_literals(bwsm, *expr, binary),
        Expr::BinaryOp {
            lhs,
            rhs,
            op: BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod,
        } => {
            binary
                && is_of_integer_literals(bwsm, *lhs, true)
                && is_of_integer_literals(bwsm, *rhs, true)
        }
        _ => false,
    }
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
                let mut text = Constant::String("".into());
                for &part in parts.iter() {
                    let part = self.eval(part)?;
                    text = fold_binary(BinaryOperator::Add, &text, &part)?;
                }
                Some(text)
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
                        let argument = self.eval(*argument)?;
                        binary_member(method_name, &receiver, &argument)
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
            ConstType::Primitive(of) => companion_constant(of, name),
            ConstType::String => None,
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
    let is_string = |c: &Constant| matches!(c, Constant::String(_));
    match op {
        // `String.plus` takes anything; nothing else adds a string.
        B::Add if is_string(left) => fold_binary(op, left, right),
        B::Add if is_string(right) => None,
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

/// The value of `receiver.name()` for a member kotlinc evaluates.
fn unary_member(name: &str, receiver: &Constant) -> Option<Constant> {
    use PrimitiveType as P;
    let number = |target| {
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
        "toString" => Some(Constant::String(receiver.java_string())),
        "not" => fold_unary(UnaryOperator::Not, receiver),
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
fn binary_member(name: &str, receiver: &Constant, argument: &Constant) -> Option<Constant> {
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
            (is_whole && matches!(argument, Constant::Int(_)))
                .then(|| fold_binary(op, receiver, argument))?
        }
        "and" | "or" | "xor" => {
            let op = match name {
                "and" => B::BitAnd,
                "or" => B::BitOr,
                _ => B::BitXor,
            };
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
    const BUILTINS: &str = "package kotlin\nclass Int\nclass Long\nclass Byte\nclass Short\nclass Char\nclass Boolean\nclass Double\nclass Float\nclass String\n";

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
    fn what_kotlinc_does_not_evaluate_has_no_value() {
        for written in [
            " = 1 / 0",
            " = 1 + 'a'",
            " = 'a' * 2",
            " = 1 + \"a\"",
            " = -'a'",
            " = 1u",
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
