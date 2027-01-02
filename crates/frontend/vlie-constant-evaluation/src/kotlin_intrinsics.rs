// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Built-in Kotlin constant-evaluation intrinsics for strings, characters,
//! numbers, and equality/comparison calls.

use std::cmp::Ordering;

use vlie_salsa::JvmString;
use vlie_type_model::PrimitiveType;
use vlie_type_model::constant::{BinaryOperator, Constant};

/// Whether a UTF-16 code unit is whitespace under Kotlin's
/// `Char.isWhitespace()`: on the JVM, whatever `Character.isWhitespace(char)`
/// or `Character.isSpaceChar(char)` accepts, so the no-break spaces too.
/// Every such code point lies in the BMP, so raw UTF-16 code units classify
/// identically without UTF-8 conversion.
pub fn is_kotlin_whitespace_unit(unit: u16) -> bool {
    matches!(
        unit,
        0x0009..=0x000D
            | 0x001C..=0x0020
            | 0x00A0
            | 0x1680
            | 0x2000..=0x200A
            | 0x2028
            | 0x2029
            | 0x202F
            | 0x205F
            | 0x3000
    )
}

fn is_blank_units(units: &[u16]) -> bool {
    units.iter().copied().all(is_kotlin_whitespace_unit)
}

/// Splits UTF-16 code units into lines on `\r\n`, `\n`, or `\r`, matching
/// Kotlin's `CharSequence.lines()`.
fn kotlin_lines_units(units: &[u16]) -> Vec<&[u16]> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < units.len() {
        if units[i] == u16::from(b'\r') {
            lines.push(&units[start..i]);
            i += 1;
            if i < units.len() && units[i] == u16::from(b'\n') {
                i += 1;
            }
            start = i;
        } else if units[i] == u16::from(b'\n') {
            lines.push(&units[start..i]);
            i += 1;
            start = i;
        } else {
            i += 1;
        }
    }
    lines.push(&units[start..]);
    lines
}

fn join_lines_units(lines: &[&[u16]]) -> JvmString {
    let total = lines.iter().map(|l| l.len()).sum::<usize>() + lines.len().saturating_sub(1);
    let mut out = Vec::with_capacity(total);
    for (idx, line) in lines.iter().enumerate() {
        if idx > 0 {
            out.push(u16::from(b'\n'));
        }
        out.extend_from_slice(line);
    }
    JvmString::from_units(&out)
}

/// `String.uppercase()` or `String.lowercase()`. A lone surrogate maps to
/// itself and ends a word, so the text on each side of it maps on its own: a
/// capital sigma before one is a final sigma, as Java reads it.
fn map_string_case(text: &JvmString, upper: bool) -> Constant {
    let map = |s: &str| {
        if upper {
            s.to_uppercase()
        } else {
            s.to_lowercase()
        }
    };
    if let Some(s) = text.as_str() {
        return Constant::String(map(s).into());
    }
    let mut out = Vec::new();
    let mut run = String::new();
    for decoded in char::decode_utf16(text.to_units()) {
        match decoded {
            Ok(c) => run.push(c),
            Err(lone) => {
                out.extend(map(&run).encode_utf16());
                run.clear();
                out.push(lone.unpaired_surrogate());
            }
        }
    }
    out.extend(map(&run).encode_utf16());
    Constant::String(JvmString::from_units(&out).into())
}

fn trim_units(units: &[u16], start: bool, end: bool) -> JvmString {
    let first = if start {
        units
            .iter()
            .position(|&u| !is_kotlin_whitespace_unit(u))
            .unwrap_or(units.len())
    } else {
        0
    };
    let last = if end {
        units[first..]
            .iter()
            .rposition(|&u| !is_kotlin_whitespace_unit(u))
            .map_or(first, |idx| first + idx + 1)
    } else {
        units.len()
    };
    JvmString::from_units(&units[first..last])
}

/// `String.trimIndent()` over UTF-16 code units, matching
/// `kotlin.text.trimIndent` and preserving lone surrogates.
fn trim_indent_units(units: &[u16]) -> JvmString {
    let lines = kotlin_lines_units(units);
    let min_common_indent = lines
        .iter()
        .filter(|line| !is_blank_units(line))
        .map(|line| {
            line.iter()
                .take_while(|&&u| is_kotlin_whitespace_unit(u))
                .count()
        })
        .min()
        .unwrap_or(0);
    let last = lines.len().saturating_sub(1);
    let mut out = Vec::with_capacity(lines.len());
    for (idx, line) in lines.iter().enumerate() {
        if (idx == 0 || idx == last) && is_blank_units(line) {
            continue;
        }
        let dropped = line.get(min_common_indent..).unwrap_or(&[]);
        out.push(dropped);
    }
    join_lines_units(&out)
}

/// `String.trimMargin(marginPrefix)` over UTF-16 code units, matching
/// `kotlin.text.trimMargin` and preserving lone surrogates. Returns `None`
/// when `prefix` is blank (matching kotlinc's `TrimMarginBlankPrefix`).
pub fn trim_margin(text: &JvmString, prefix: &JvmString) -> Option<Constant> {
    let prefix_units = prefix.to_units();
    if is_blank_units(&prefix_units) {
        return None;
    }
    let text_units = text.to_units();
    let lines = kotlin_lines_units(&text_units);
    let last = lines.len().saturating_sub(1);
    let mut out = Vec::with_capacity(lines.len());
    for (idx, line) in lines.iter().enumerate() {
        if (idx == 0 || idx == last) && is_blank_units(line) {
            continue;
        }
        let trimmed = match line.iter().position(|&u| !is_kotlin_whitespace_unit(u)) {
            Some(pos) if line[pos..].starts_with(&prefix_units) => {
                &line[pos + prefix_units.len()..]
            }
            _ => line,
        };
        out.push(trimmed);
    }
    Some(Constant::String(join_lines_units(&out).into()))
}

/// Evaluates `kotlin.text` unary string intrinsics gated by
/// `LanguageFeature.IntrinsicConstEvaluation`, for a string that is kept.
pub fn string_intrinsic_unary(canonical_name: &str, receiver: &Constant) -> Option<Constant> {
    let Constant::String(text) = receiver else {
        return None;
    };
    let text = text.text()?;
    let trimmed = |start, end| Constant::String(trim_units(&text.to_units(), start, end).into());
    match canonical_name {
        "uppercase" => Some(map_string_case(text, true)),
        "lowercase" => Some(map_string_case(text, false)),
        "trim" => Some(trimmed(true, true)),
        "trimStart" => Some(trimmed(true, false)),
        "trimEnd" => Some(trimmed(false, true)),
        "trimIndent" => Some(Constant::String(trim_indent_units(&text.to_units()).into())),
        "trimMargin" => trim_margin(text, &JvmString::from("|")),
        _ => None,
    }
}

/// Evaluates the `inc()` / `dec()` intrinsics gated by
/// `LanguageFeature.IntrinsicConstEvaluation`.
pub fn inc_dec(name: &str, receiver: &Constant) -> Option<Constant> {
    match (name, receiver) {
        ("inc", Constant::Byte(v)) => Some(Constant::Byte(v.wrapping_add(1))),
        ("dec", Constant::Byte(v)) => Some(Constant::Byte(v.wrapping_sub(1))),
        ("inc", Constant::Short(v)) => Some(Constant::Short(v.wrapping_add(1))),
        ("dec", Constant::Short(v)) => Some(Constant::Short(v.wrapping_sub(1))),
        ("inc", Constant::Int(v)) => Some(Constant::Int(v.wrapping_add(1))),
        ("dec", Constant::Int(v)) => Some(Constant::Int(v.wrapping_sub(1))),
        ("inc", Constant::Long(v)) => Some(Constant::Long(v.wrapping_add(1))),
        ("dec", Constant::Long(v)) => Some(Constant::Long(v.wrapping_sub(1))),
        ("inc", Constant::Char(v)) => Some(Constant::Char(v.wrapping_add(1))),
        ("dec", Constant::Char(v)) => Some(Constant::Char(v.wrapping_sub(1))),
        ("inc", Constant::Float(v)) => Some(Constant::Float(v + 1.0)),
        ("dec", Constant::Float(v)) => Some(Constant::Float(v - 1.0)),
        ("inc", Constant::Double(v)) => Some(Constant::Double(v + 1.0)),
        ("dec", Constant::Double(v)) => Some(Constant::Double(v - 1.0)),
        ("inc", Constant::Unsigned(v)) => Some(Constant::Unsigned(
            v.ty().from_bits(v.magnitude().wrapping_add(1)),
        )),
        ("dec", Constant::Unsigned(v)) => Some(Constant::Unsigned(
            v.ty().from_bits(v.magnitude().wrapping_sub(1)),
        )),
        _ => None,
    }
}

/// Evaluates `kotlin.experimental.inv` on `Byte` and `Short`
/// (`LanguageFeature.IntrinsicConstEvaluation`).
pub fn byte_short_inv(receiver: &Constant) -> Option<Constant> {
    match receiver {
        Constant::Byte(v) => Some(Constant::Byte(!v)),
        Constant::Short(v) => Some(Constant::Short(!v)),
        _ => None,
    }
}

/// Evaluates `String.get(Int)` (including `s[i]`), returning `None` when the
/// index is out of UTF-16 bounds or the string is too long to be kept.
pub fn string_get(receiver: &Constant, index: &Constant) -> Option<Constant> {
    let (Constant::String(text), Constant::Int(idx)) = (receiver, index) else {
        return None;
    };
    let idx = usize::try_from(*idx).ok()?;
    text.text()?
        .to_units()
        .get(idx)
        .copied()
        .map(Constant::Char)
}

fn ord_to_int(ord: Ordering) -> i32 {
    match ord {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }
}

/// JVM `Float.compare(a, b)`: all NaNs compare equal to each other and greater
/// than every non-NaN value (including `+Infinity`), and `-0.0f < +0.0f`.
fn jvm_compare_f32(a: f32, b: f32) -> i32 {
    if a.is_nan() {
        return if b.is_nan() { 0 } else { 1 };
    }
    if b.is_nan() {
        return -1;
    }
    if a < b {
        -1
    } else if a > b {
        1
    } else {
        ord_to_int((a.to_bits() as i32).cmp(&(b.to_bits() as i32)))
    }
}

/// JVM `Double.compare(a, b)`: all NaNs compare equal to each other and
/// greater than every non-NaN value (including `+Infinity`), and `-0.0 < +0.0`.
fn jvm_compare_f64(a: f64, b: f64) -> i32 {
    if a.is_nan() {
        return if b.is_nan() { 0 } else { 1 };
    }
    if b.is_nan() {
        return -1;
    }
    if a < b {
        -1
    } else if a > b {
        1
    } else {
        ord_to_int((a.to_bits() as i64).cmp(&(b.to_bits() as i64)))
    }
}

/// Evaluates `receiver.compareTo(argument)` for `String`, `Boolean`, `Char`,
/// unsigned integers, and signed numeric primitives.
pub fn compare_to(receiver: &Constant, argument: &Constant) -> Option<Constant> {
    match (receiver, argument) {
        (Constant::String(a), Constant::String(b)) => {
            let au = a.text()?.to_units();
            let bu = b.text()?.to_units();
            for (x, y) in au.iter().zip(bu.iter()) {
                if x != y {
                    return Some(Constant::Int(i32::from(*x) - i32::from(*y)));
                }
            }
            let a_len = i32::try_from(au.len()).ok()?;
            let b_len = i32::try_from(bu.len()).ok()?;
            Some(Constant::Int(a_len.checked_sub(b_len)?))
        }
        (Constant::Boolean(a), Constant::Boolean(b)) => Some(Constant::Int(ord_to_int(a.cmp(b)))),
        (Constant::Char(a), Constant::Char(b)) => {
            Some(Constant::Int(i32::from(*a) - i32::from(*b)))
        }
        (Constant::Unsigned(a), Constant::Unsigned(b)) => {
            Some(Constant::Int(ord_to_int(a.magnitude().cmp(&b.magnitude()))))
        }
        _ => {
            if matches!(
                receiver,
                Constant::Boolean(_)
                    | Constant::Char(_)
                    | Constant::String(_)
                    | Constant::Unsigned(_)
            ) || matches!(
                argument,
                Constant::Boolean(_)
                    | Constant::Char(_)
                    | Constant::String(_)
                    | Constant::Unsigned(_)
            ) {
                return None;
            }
            if matches!(receiver, Constant::Double(_)) || matches!(argument, Constant::Double(_)) {
                let (Some(Constant::Double(a)), Some(Constant::Double(b))) = (
                    receiver.cast(PrimitiveType::Double),
                    argument.cast(PrimitiveType::Double),
                ) else {
                    return None;
                };
                return Some(Constant::Int(jvm_compare_f64(a, b)));
            }
            if matches!(receiver, Constant::Float(_)) || matches!(argument, Constant::Float(_)) {
                let (Some(Constant::Float(a)), Some(Constant::Float(b))) = (
                    receiver.cast(PrimitiveType::Float),
                    argument.cast(PrimitiveType::Float),
                ) else {
                    return None;
                };
                return Some(Constant::Int(jvm_compare_f32(a, b)));
            }
            let (Some(Constant::Long(a)), Some(Constant::Long(b))) = (
                receiver.cast(PrimitiveType::Long),
                argument.cast(PrimitiveType::Long),
            ) else {
                return None;
            };
            Some(Constant::Int(ord_to_int(a.cmp(&b))))
        }
    }
}

/// Evaluates `receiver.equals(argument)` for built-in values
/// (`LanguageFeature.IntrinsicConstEvaluation`).
pub fn kotlin_equals(receiver: &Constant, argument: &Constant) -> Constant {
    Constant::Boolean(receiver == argument)
}

/// The value of a `Byte`, `Short`, `Int` or `Long` constant.
fn signed_integer(value: &Constant) -> Option<i64> {
    match value {
        Constant::Byte(v) => Some(i64::from(*v)),
        Constant::Short(v) => Some(i64::from(*v)),
        Constant::Int(v) => Some(i64::from(*v)),
        Constant::Long(v) => Some(*v),
        _ => None,
    }
}

/// Evaluates `kotlin.floorDiv` on two signed or two unsigned integers,
/// returning `None` on division by zero.
pub fn floor_div(receiver: &Constant, argument: &Constant) -> Option<Constant> {
    if let Constant::Unsigned(dividend) = receiver {
        return dividend.fold_binary(BinaryOperator::Div, argument);
    }
    let (a, b) = (signed_integer(receiver)?, signed_integer(argument)?);
    if b == 0 {
        return None;
    }
    let quotient = a.wrapping_div(b);
    let floor = if (a ^ b) < 0 && a.wrapping_rem(b) != 0 {
        quotient - 1
    } else {
        quotient
    };
    let long = matches!(receiver, Constant::Long(_)) || matches!(argument, Constant::Long(_));
    Some(if long {
        Constant::Long(floor)
    } else {
        // `Int.MIN_VALUE.floorDiv(-1)` wraps.
        Constant::Int(floor as i32)
    })
}

/// `kotlin.mod` on `Double`, which has the sign of `b`. For two `Float`
/// values the remainder is exact, and rounding their one sum to `Double` and
/// then to `Float` gives what rounding it once does.
fn floor_rem(a: f64, b: f64) -> f64 {
    let rem = a % b;
    if rem != 0.0 && (rem < 0.0) != (b < 0.0) {
        rem + b
    } else {
        rem
    }
}

/// Evaluates `kotlin.mod` on integers and floating-point values,
/// returning `None` on integer division by zero.
pub fn kotlin_mod(receiver: &Constant, argument: &Constant) -> Option<Constant> {
    match (receiver, argument) {
        (Constant::Float(a), Constant::Float(b)) => Some(Constant::Float(floor_rem(
            f64::from(*a),
            f64::from(*b),
        ) as f32)),
        (Constant::Double(a), Constant::Double(b)) => Some(Constant::Double(floor_rem(*a, *b))),
        (Constant::Float(a), Constant::Double(b)) => {
            Some(Constant::Double(floor_rem(f64::from(*a), *b)))
        }
        (Constant::Double(a), Constant::Float(b)) => {
            Some(Constant::Double(floor_rem(*a, f64::from(*b))))
        }
        (Constant::Unsigned(a), Constant::Unsigned(b)) => {
            let rem = a.magnitude().checked_rem(b.magnitude())?;
            Some(Constant::Unsigned(b.ty().from_bits(rem)))
        }
        _ => {
            let (a, b) = (signed_integer(receiver)?, signed_integer(argument)?);
            if b == 0 {
                return None;
            }
            let rem = a.wrapping_rem(b);
            let rem = if rem != 0 && (a ^ b) < 0 {
                rem + b
            } else {
                rem
            };
            // The result has the type of the divisor, whose range holds it.
            match argument {
                Constant::Byte(_) => Some(Constant::Byte(rem as i8)),
                Constant::Short(_) => Some(Constant::Short(rem as i16)),
                Constant::Int(_) => Some(Constant::Int(rem as i32)),
                _ => Some(Constant::Long(rem)),
            }
        }
    }
}

/// Evaluates `kotlin.experimental.{and,or,xor}` on `Byte` and `Short`
/// (`LanguageFeature.IntrinsicConstEvaluation`).
pub fn byte_short_bitwise(
    canonical_name: &str,
    receiver: &Constant,
    argument: &Constant,
) -> Option<Constant> {
    match (canonical_name, receiver, argument) {
        ("and", Constant::Byte(a), Constant::Byte(b)) => Some(Constant::Byte(a & b)),
        ("or", Constant::Byte(a), Constant::Byte(b)) => Some(Constant::Byte(a | b)),
        ("xor", Constant::Byte(a), Constant::Byte(b)) => Some(Constant::Byte(a ^ b)),
        ("and", Constant::Short(a), Constant::Short(b)) => Some(Constant::Short(a & b)),
        ("or", Constant::Short(a), Constant::Short(b)) => Some(Constant::Short(a | b)),
        ("xor", Constant::Short(a), Constant::Short(b)) => Some(Constant::Short(a ^ b)),
        _ => None,
    }
}
