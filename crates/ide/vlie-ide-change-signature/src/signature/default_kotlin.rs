// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Kotlin form of a Java default argument expression. Kotlin has other
//! literals than Java, doesn't widen numbers and maps some Java classes to
//! its own, so each part is written for the type its place expects.

use std::fmt::Write as _;

use smol_str::{SmolStr, format_smolstr};
use vlie_parse_queries::AstNode;
use vlie_parse_queries::lexer::java_literal::{java_char_value, java_string_value};
use vlie_salsa::{Db, TypeId};
use vlie_syntax_kind::SyntaxKind::{self, *};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

use super::default_expr::applied;
use crate::refactor::types::{Slot, TypeSyntax, TypeWriter};
use crate::rename::kotlin_name;

/// A default argument expression as Kotlin can write it.
#[derive(Clone, Debug)]
pub(super) enum KotlinDefault<'db> {
    /// An expression without a Kotlin form.
    Untranslatable,
    /// `null`, `true`, `false`, a string or a character.
    Constant(SmolStr),
    /// An `int` or `long` constant and the type its place expects. Kotlin
    /// gives a literal that type itself.
    Whole {
        value: i64,
        long: bool,
        expected: Option<PrimitiveType>,
    },
    /// A `float` or `double` constant, by its digits.
    Real {
        digits: SmolStr,
        float: bool,
    },
    Prefix(&'static str, Box<Self>),
    Paren(Box<Self>),
    Binary(Box<Self>, &'static str, Box<Self>),
    /// An expression of the first primitive type converted to the second.
    Converted(Box<Self>, PrimitiveType, PrimitiveType),
    Creation {
        ty: Type<'db>,
        args: Vec<Self>,
    },
    Field {
        owner: TypeId<'db>,
        name: SmolStr,
    },
    Call {
        owner: TypeId<'db>,
        name: SmolStr,
        args: Vec<Self>,
    },
}

impl<'db> KotlinDefault<'db> {
    /// The Java literal `text`, or `None` for a number out of its range. The
    /// smallest numbers are in range only behind a minus.
    pub(super) fn literal(kind: SyntaxKind, text: &str) -> Option<Self> {
        Some(match kind {
            INT_LITERAL | LONG_LITERAL => {
                let long = kind == LONG_LITERAL;
                Self::Whole {
                    value: whole(text, long)?,
                    long,
                    expected: None,
                }
            }
            FLOAT_LITERAL | DOUBLE_LITERAL => real(text, kind == FLOAT_LITERAL),
            CHAR_LITERAL => {
                let mut quoted = String::from("'");
                push_units(&mut quoted, &[java_char_value(text)], '\'');
                quoted.push('\'');
                Self::Constant(quoted.into())
            }
            STRING_LITERAL | TEXT_BLOCK => {
                let mut quoted = String::from("\"");
                let value = java_string_value(kind, text);
                push_units(&mut quoted, &value.to_units(), '"');
                quoted.push('"');
                Self::Constant(quoted.into())
            }
            _ => Self::Constant(SmolStr::new(text)),
        })
    }

    /// Whether this is the constant that has no positive counterpart.
    pub(super) fn is_smallest(&self) -> bool {
        matches!(*self, Self::Whole { value, long, .. }
            if value == if long { i64::MIN } else { i64::from(i32::MIN) })
    }

    pub(super) fn prefixed(self, operator: SyntaxKind) -> Self {
        let written = match operator {
            PLUS => "+",
            MINUS => "-",
            BANG => "!",
            _ => return Self::Untranslatable,
        };
        match self {
            // `-2147483648` is one constant in Java and an overflow in Kotlin.
            Self::Whole {
                value,
                long,
                expected,
            } if operator == MINUS => Self::Whole {
                value: if long {
                    value.wrapping_neg()
                } else {
                    i64::from((value as i32).wrapping_neg())
                },
                long,
                expected,
            },
            Self::Constant(text) if text.starts_with('\'') => Self::Untranslatable,
            inner => Self::Prefix(written, Box::new(inner)),
        }
    }

    pub(super) fn combined(self, operator: &'static str, other: Self) -> Self {
        Self::Binary(Box::new(self), operator, Box::new(other))
    }

    /// This expression as one of the primitive type `ty`.
    pub(super) fn typed(self, ty: PrimitiveType) -> Self {
        Self::Converted(Box::new(self), ty, ty)
    }

    /// [`Self::typed`] for a type that need not be primitive.
    pub(super) fn typed_as(self, ty: Option<PrimitiveType>) -> Self {
        match ty {
            Some(ty) => self.typed(ty),
            None => self,
        }
    }

    /// The Java cast of this expression from `from` to `to`.
    pub(super) fn cast(self, from: PrimitiveType, to: PrimitiveType) -> Self {
        match self {
            // Kotlin's conversion takes a constant's own type for granted.
            Self::Whole { .. } if from == to => self.typed(to),
            _ => Self::Converted(Box::new(self), from, to),
        }
    }

    /// Makes this expression one of the primitive type `expected`, which
    /// Java widens it to.
    pub(super) fn convert_to(&mut self, expected: Option<PrimitiveType>) {
        use PrimitiveType::{Char, Double, Float, Int, Long};
        let Some(to) = expected else {
            return;
        };
        match self {
            Self::Paren(inner) | Self::Prefix(_, inner) => inner.convert_to(expected),
            Self::Whole { expected, .. } => *expected = Some(to),
            Self::Real { digits, float } if *float && to == Double => {
                *self = Self::Converted(
                    Box::new(Self::Real {
                        digits: digits.clone(),
                        float: true,
                    }),
                    Float,
                    Double,
                );
            }
            Self::Constant(text) if text.starts_with('\'') && matches!(to, Int | Long) => {
                *self = Self::Converted(Box::new(self.clone()), Char, to);
            }
            Self::Converted(_, _, ty) if *ty != to => {
                let from = *ty;
                *self = Self::Converted(Box::new(self.clone()), from, to);
            }
            _ => {}
        }
    }

    /// The Kotlin source of the expression, whose types `writer` writes, or
    /// `None` when Kotlin can't write it there.
    pub(super) fn render(&self, db: &'db dyn Db, writer: &mut TypeWriter<'db>) -> Option<String> {
        Some(match self {
            Self::Untranslatable => return None,
            Self::Constant(text) => text.to_string(),
            Self::Whole {
                value,
                long,
                expected,
            } => written_whole(*value, *long, *expected)?,
            Self::Real { digits, float } => format!("{digits}{}", if *float { "f" } else { "" }),
            Self::Prefix(operator, inner) => {
                let inner = inner.render(db, writer)?;
                let space = if inner.starts_with(['+', '-']) {
                    " "
                } else {
                    ""
                };
                format!("{operator}{space}{inner}")
            }
            Self::Paren(inner) => format!("({})", inner.render(db, writer)?),
            Self::Binary(left, operator, right) => format!(
                "{} {operator} {}",
                left.render(db, writer)?,
                right.render(db, writer)?
            ),
            Self::Converted(inner, from, to) => {
                let text = inner.render(db, writer)?;
                if from == to {
                    return Some(text);
                }
                converted(inner, &text, *from, *to)?
            }
            Self::Creation { ty, args } => {
                let class = match ty.kind(db) {
                    TypeKind::Applied { args, .. } if !args.is_empty() => {
                        written_type(db, *ty, writer)?
                    }
                    TypeKind::Applied { base, .. } => class_name(db, *base, writer)?,
                    _ => return None,
                };
                format!("{class}({})", arguments(db, args, writer)?)
            }
            Self::Field { owner, name } => {
                format!("{}.{}", class_name(db, *owner, writer)?, kotlin_name(name))
            }
            Self::Call { owner, name, args } => format!(
                "{}.{}({})",
                class_name(db, *owner, writer)?,
                kotlin_name(name),
                arguments(db, args, writer)?
            ),
        })
    }
}

fn arguments<'db>(
    db: &'db dyn Db,
    args: &[KotlinDefault<'db>],
    writer: &mut TypeWriter<'db>,
) -> Option<String> {
    let args: Option<Vec<_>> = args.iter().map(|arg| arg.render(db, writer)).collect();
    Some(args?.join(", "))
}

fn written_type<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
    writer: &mut TypeWriter<'db>,
) -> Option<String> {
    // A constructor call takes no `?`.
    let ty = Type::new(db, ty.kind(db).clone(), Nullability::NotNull);
    match writer.write(ty, Slot::Other) {
        Ok(TypeSyntax::Kotlin(node)) => Some(node.syntax().text().to_string()),
        _ => None,
    }
}

/// The name of the class `class` before its static members. A Java class
/// that Kotlin maps to its own has them only by its qualified name.
fn class_name<'db>(
    db: &'db dyn Db,
    class: TypeId<'db>,
    writer: &mut TypeWriter<'db>,
) -> Option<String> {
    let fqn = class.fqn(db);
    let dotted = format!("{}.{}", fqn.package, fqn.class_path.join("."));
    if vlie_metadata_kotlin::kotlin_mapped_name(&dotted).is_some()
        || PrimitiveType::from_boxed_class_name(&dotted).is_some()
    {
        return Some(dotted);
    }
    let written = written_type(db, applied(db, class), writer)?;
    Some(written.split('<').next().unwrap_or(&written).to_owned())
}

/// Converts `text`, the source of `inner`, between two numeric types.
fn converted(
    inner: &KotlinDefault<'_>,
    text: &str,
    from: PrimitiveType,
    to: PrimitiveType,
) -> Option<String> {
    use PrimitiveType::{Boolean, Byte, Char, Double, Float, Int, Long, Short};
    if from == Boolean || to == Boolean {
        return None;
    }
    let operand = if matches!(inner, KotlinDefault::Binary(..) | KotlinDefault::Prefix(..))
        || text.starts_with('-')
        || matches!(inner, KotlinDefault::Converted(inner, a, b)
            if a == b && matches!(**inner, KotlinDefault::Binary(..)))
    {
        format!("({text})")
    } else {
        text.to_owned()
    };
    let name = |ty: PrimitiveType| ty.kotlin_name();
    // Kotlin has no direct conversion from `Char`, nor from a floating-point
    // number to a type narrower than `Int`.
    Some(match (from, to) {
        (Char, Int) => format!("{operand}.code"),
        (Char, _) => format!("{operand}.code.to{}()", name(to)),
        (Int, Char) => format!("{operand}.toChar()"),
        (_, Char) => format!("{operand}.toInt().toChar()"),
        (Float | Double, Byte | Short) => format!("{operand}.toInt().to{}()", name(to)),
        (_, Int | Long | Float | Double | Byte | Short) => format!("{operand}.to{}()", name(to)),
        _ => return None,
    })
}

/// The value of the Java integer literal `text` (JLS 3.10.1), a decimal one
/// up to the magnitude of the smallest number.
fn whole(text: &str, long: bool) -> Option<i64> {
    let digits: String = text.chars().filter(|&c| c != '_').collect();
    let digits = digits.trim_end_matches(['L', 'l']);
    let (radix, digits) = match digits.as_bytes() {
        [b'0', b'x' | b'X', ..] => (16, &digits[2..]),
        [b'0', b'b' | b'B', ..] => (2, &digits[2..]),
        [b'0', _, ..] => (8, &digits[1..]),
        _ => (10, digits),
    };
    let value = u64::from_str_radix(digits, radix).ok()?;
    match (radix, long) {
        (10, true) => (value <= 1 << 63).then_some(value as i64),
        (10, false) => (value <= 1 << 31).then_some(i64::from(value as u32 as i32)),
        (_, true) => Some(value as i64),
        (_, false) => u32::try_from(value)
            .ok()
            .map(|value| i64::from(value as i32)),
    }
}

fn written_whole(value: i64, long: bool, expected: Option<PrimitiveType>) -> Option<String> {
    use PrimitiveType::{Boolean, Char, Double, Float};
    Some(match expected {
        Some(Float) => format!("{value}f"),
        Some(Double) => format!("{value}.0"),
        Some(Boolean | Char) => return None,
        _ if long && value == i64::MIN => "Long.MIN_VALUE".to_owned(),
        _ if !long && value == i64::from(i32::MIN) => "Int.MIN_VALUE".to_owned(),
        _ if long => format!("{value}L"),
        _ => value.to_string(),
    })
}

/// A Java floating-point literal without its suffix, with a digit on both
/// sides of the point. Kotlin has no hexadecimal ones.
fn real<'db>(text: &str, float: bool) -> KotlinDefault<'db> {
    if text.starts_with("0x") || text.starts_with("0X") {
        return KotlinDefault::Untranslatable;
    }
    let digits = text.trim_end_matches(['f', 'F', 'd', 'D']);
    let split = digits.find(['e', 'E']).unwrap_or(digits.len());
    let (mantissa, exponent) = digits.split_at(split);
    let mantissa = match mantissa.split_once('.') {
        Some((whole, "")) => format_smolstr!("{whole}.0"),
        None if !float && exponent.is_empty() => format_smolstr!("{mantissa}.0"),
        _ => SmolStr::new(mantissa),
    };
    KotlinDefault::Real {
        digits: format_smolstr!("{mantissa}{exponent}"),
        float,
    }
}

/// Writes UTF-16 text between `quote`s of a Kotlin literal.
fn push_units(out: &mut String, units: &[u16], quote: char) {
    for unit in char::decode_utf16(units.iter().copied()) {
        match unit {
            Ok('\n') => out.push_str("\\n"),
            Ok('\t') => out.push_str("\\t"),
            Ok('\r') => out.push_str("\\r"),
            Ok('\u{8}') => out.push_str("\\b"),
            Ok(c) if c == quote || matches!(c, '\\' | '$') => {
                out.push('\\');
                out.push(c);
            }
            Ok(c) if c.is_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(c));
            }
            Ok(c) => out.push(c),
            Err(lone) => {
                let _ = write!(out, "\\u{:04X}", lone.unpaired_surrogate());
            }
        }
    }
}
