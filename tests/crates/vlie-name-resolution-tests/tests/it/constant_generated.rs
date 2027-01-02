// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Generated integer expressions of both languages against the same
//! arithmetic in Rust: two's complement in 32 or 64 bits, and a shift by the
//! low bits of its distance (JLS 15.15 to 15.22, and the JVM's for Kotlin).

use vlie_type_model::constant::Constant;

use crate::constant_probe::{Kotlin, java_values};

const INTS: &[(&str, i32)] = &[
    ("I0", 0),
    ("I1", 1),
    ("I2", -1),
    ("I3", 2),
    ("I4", 31),
    ("I5", 33),
    ("I6", -7),
    ("I7", 0x5555_5555),
    ("I8", i32::MAX),
    ("I9", i32::MIN),
];

const LONGS: &[(&str, i64)] = &[
    ("L0", 0),
    ("L1", 1),
    ("L2", -1),
    ("L3", 63),
    ("L4", 65),
    ("L5", -9),
    ("L6", 1 << 32),
    ("L7", i64::MAX),
    ("L8", i64::MIN),
];

#[derive(Copy, Clone)]
enum Value {
    Int(i32),
    Long(i64),
}

impl Value {
    fn long(self) -> i64 {
        match self {
            Self::Int(v) => i64::from(v),
            Self::Long(v) => v,
        }
    }

    /// Applies `int` to two `int` operands, or `long` to two promoted ones.
    fn with(self, other: Self, int: fn(i32, i32) -> i32, long: fn(i64, i64) -> i64) -> Self {
        match (self, other) {
            (Self::Int(a), Self::Int(b)) => Self::Int(int(a, b)),
            _ => Self::Long(long(self.long(), other.long())),
        }
    }

    /// Shifts by the low bits of `distance`, in the type of the left operand.
    fn shifted(self, distance: i64, int: fn(i32, u32) -> i32, long: fn(i64, u32) -> i64) -> Self {
        match self {
            Self::Int(v) => Self::Int(int(v, (distance & 31) as u32)),
            Self::Long(v) => Self::Long(long(v, (distance & 63) as u32)),
        }
    }
}

impl From<Value> for Constant {
    fn from(value: Value) -> Self {
        match value {
            Value::Int(v) => Self::Int(v),
            Value::Long(v) => Self::Long(v),
        }
    }
}

/// How a language writes the operators that differ.
struct Syntax {
    and: &'static str,
    or: &'static str,
    xor: &'static str,
    shl: &'static str,
    shr: &'static str,
    ushr: &'static str,
    not: fn(&str) -> String,
    /// Whether a shift takes a `long` distance.
    long_distance: bool,
}

const JAVA: Syntax = Syntax {
    and: "&",
    or: "|",
    xor: "^",
    shl: "<<",
    shr: ">>",
    ushr: ">>>",
    not: |operand| format!("(~{operand})"),
    long_distance: true,
};

const KOTLIN: Syntax = Syntax {
    and: "and",
    or: "or",
    xor: "xor",
    shl: "shl",
    shr: "shr",
    ushr: "ushr",
    not: |operand| format!("{operand}.inv()"),
    long_distance: false,
};

/// Generates expressions from a fixed seed.
struct Generator {
    state: u64,
    syntax: Syntax,
}

impl Generator {
    fn below(&mut self, bound: usize) -> usize {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        (self.state % bound as u64) as usize
    }

    fn leaf(&mut self) -> (String, Value) {
        if self.below(3) == 0 {
            let (name, value) = LONGS[self.below(LONGS.len())];
            (name.to_owned(), Value::Long(value))
        } else {
            let (name, value) = INTS[self.below(INTS.len())];
            (name.to_owned(), Value::Int(value))
        }
    }

    fn expression(&mut self, depth: usize) -> (String, Value) {
        if depth == 0 {
            return self.leaf();
        }
        let (left, a) = self.expression(depth - 1);
        let choice = self.below(13);
        if choice == 0 {
            let negated = a.with(
                Value::Int(0),
                |a, _| a.wrapping_neg(),
                |a, _| a.wrapping_neg(),
            );
            return (format!("(-{left})"), negated);
        }
        if choice == 1 {
            return (
                (self.syntax.not)(&left),
                a.with(Value::Int(0), |a, _| !a, |a, _| !a),
            );
        }
        let (right, b) = self.expression(depth - 1);
        let syntax = &self.syntax;
        // A quotient by zero has no value, and a Kotlin shift by a `Long` no
        // overload, so these fall back to a sum.
        let divides = b.long() != 0;
        let shifts = syntax.long_distance || matches!(b, Value::Int(_));
        let (operator, value) = match choice {
            2 => ("-", a.with(b, i32::wrapping_sub, i64::wrapping_sub)),
            3 | 4 => ("*", a.with(b, i32::wrapping_mul, i64::wrapping_mul)),
            5 if divides => ("/", a.with(b, i32::wrapping_div, i64::wrapping_div)),
            6 if divides => ("%", a.with(b, i32::wrapping_rem, i64::wrapping_rem)),
            // Kotlin has the bitwise operators on two values of one type.
            7..=9 if syntax.long_distance || same_type(a, b) => match choice {
                7 => (syntax.and, a.with(b, |a, b| a & b, |a, b| a & b)),
                8 => (syntax.or, a.with(b, |a, b| a | b, |a, b| a | b)),
                _ => (syntax.xor, a.with(b, |a, b| a ^ b, |a, b| a ^ b)),
            },
            10 if shifts => (
                syntax.shl,
                a.shifted(b.long(), |v, by| v << by, |v, by| v << by),
            ),
            11 if shifts => (
                syntax.shr,
                a.shifted(b.long(), |v, by| v >> by, |v, by| v >> by),
            ),
            12 if shifts => (
                syntax.ushr,
                a.shifted(
                    b.long(),
                    |v, by| ((v as u32) >> by) as i32,
                    |v, by| ((v as u64) >> by) as i64,
                ),
            ),
            _ => ("+", a.with(b, i32::wrapping_add, i64::wrapping_add)),
        };
        (format!("({left} {operator} {right})"), value)
    }

    fn cases(mut self, count: usize) -> Vec<(String, Constant)> {
        (0..count)
            .map(|index| {
                let (expression, value) = self.expression(1 + index % 5);
                (expression, value.into())
            })
            .collect()
    }
}

fn same_type(a: Value, b: Value) -> bool {
    matches!(
        (a, b),
        (Value::Int(_), Value::Int(_)) | (Value::Long(_), Value::Long(_))
    )
}

#[test]
fn a_java_integer_expression_has_the_value_of_twos_complement_arithmetic() {
    let ints = INTS
        .iter()
        .map(|(name, value)| format!("static final int {name} = {value};\n"));
    let longs = LONGS
        .iter()
        .map(|(name, value)| format!("static final long {name} = {value}L;\n"));
    let members: String = ints.chain(longs).collect();
    let cases = Generator {
        state: 0x9E37_79B9_7F4A_7C15,
        syntax: JAVA,
    }
    .cases(500);
    let expressions: Vec<_> = cases.iter().map(|(text, _)| text.as_str()).collect();
    for ((expression, expected), value) in cases.iter().zip(java_values(&members, &expressions)) {
        assert_eq!(value.as_ref(), Some(expected), "{expression}");
    }
}

#[test]
fn a_kotlin_integer_expression_has_the_value_of_twos_complement_arithmetic() {
    let ints = INTS
        .iter()
        .map(|(name, value)| format!("const val {name}: Int = {value}\n"));
    // No literal reaches the smallest `Long`.
    let longs = LONGS.iter().map(|(name, value)| match value {
        &i64::MIN => format!("const val {name} = {}L - 1L\n", i64::MIN + 1),
        value => format!("const val {name}: Long = {value}L\n"),
    });
    let header: String = ints.chain(longs).collect();
    let cases = Generator {
        state: 0xD1B5_4A32_D192_ED03,
        syntax: KOTLIN,
    }
    .cases(500);
    let declarations: Vec<_> = cases.iter().map(|(text, _)| format!(" = {text}")).collect();
    let declarations: Vec<_> = declarations.iter().map(String::as_str).collect();
    let kotlin = Kotlin {
        header: &header,
        ..Kotlin::default()
    };
    for ((expression, expected), value) in cases.iter().zip(kotlin.stored(&declarations)) {
        assert_eq!(value.as_ref(), Some(expected), "{expression}");
    }
}
