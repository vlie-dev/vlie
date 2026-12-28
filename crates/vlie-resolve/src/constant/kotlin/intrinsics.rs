// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Built-in Kotlin constant-evaluation intrinsics for strings, characters,
//! signed numbers, and equality/comparison calls.

use std::cmp::Ordering;

use vlie_salsa::JvmString;
use vlie_types::PrimitiveType;
use vlie_types::constant::Constant;

/// Whether `c` is whitespace under JVM `Character.isWhitespace`, which
/// Kotlin's `Char.isWhitespace()` delegates to on the JVM.
pub(super) fn is_kotlin_whitespace(c: char) -> bool {
    match c {
        '\t'..='\r' | '\u{001C}'..='\u{001F}' | ' ' => true,
        '\u{00A0}' | '\u{2007}' | '\u{202F}' | '\u{0085}' => false,
        _ => c.is_whitespace(),
    }
}

fn is_blank(text: &str) -> bool {
    text.chars().all(is_kotlin_whitespace)
}

/// Splits `text` into lines on `\r\n`, `\n`, or `\r`, matching Kotlin's
/// `CharSequence.lines()`.
fn kotlin_lines(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            lines.push(&text[start..i]);
            i += 1;
            if i < bytes.len() && bytes[i] == b'\n' {
                i += 1;
            }
            start = i;
        } else if bytes[i] == b'\n' {
            lines.push(&text[start..i]);
            i += 1;
            start = i;
        } else {
            i += 1;
        }
    }
    lines.push(&text[start..]);
    lines
}

fn map_string_text(text: &JvmString, f: impl FnOnce(&str) -> String) -> Option<Constant> {
    Some(Constant::String(f(text.as_str()?).into()))
}

fn map_string_case(text: &JvmString, upper: bool) -> Constant {
    if let Some(s) = text.as_str() {
        let mapped = if upper {
            s.to_uppercase()
        } else {
            s.to_lowercase()
        };
        return Constant::String(mapped.into());
    }
    let mut out = Vec::new();
    for decoded in char::decode_utf16(text.to_units()) {
        match decoded {
            Ok(c) => {
                if upper {
                    for mapped in c.to_uppercase() {
                        let mut buf = [0u16; 2];
                        out.extend_from_slice(mapped.encode_utf16(&mut buf));
                    }
                } else {
                    for mapped in c.to_lowercase() {
                        let mut buf = [0u16; 2];
                        out.extend_from_slice(mapped.encode_utf16(&mut buf));
                    }
                }
            }
            Err(lone) => out.push(lone.unpaired_surrogate()),
        }
    }
    Constant::String(JvmString::from_units(&out))
}

/// `String.trimIndent()` matching `kotlin.text.trimIndent`.
fn trim_indent(text: &str) -> String {
    let lines = kotlin_lines(text);
    let min_common_indent = lines
        .iter()
        .filter(|line| !is_blank(line))
        .map(|line| {
            line.chars()
                .take_while(|&c| is_kotlin_whitespace(c))
                .count()
        })
        .min()
        .unwrap_or(0);
    let last = lines.len().saturating_sub(1);
    let mut out = Vec::with_capacity(lines.len());
    for (idx, line) in lines.iter().enumerate() {
        if (idx == 0 || idx == last) && is_blank(line) {
            continue;
        }
        let dropped = line
            .char_indices()
            .nth(min_common_indent)
            .map_or("", |(byte_idx, _)| &line[byte_idx..]);
        out.push(dropped);
    }
    out.join("\n")
}

/// `String.trimMargin(marginPrefix)` matching `kotlin.text.trimMargin`.
/// Returns `None` when `prefix` is blank (matching kotlinc's
/// `TrimMarginBlankPrefix`).
pub(super) fn trim_margin(text: &JvmString, prefix: &JvmString) -> Option<Constant> {
    let text = text.as_str()?;
    let prefix = prefix.as_str()?;
    if is_blank(prefix) {
        return None;
    }
    let lines = kotlin_lines(text);
    let last = lines.len().saturating_sub(1);
    let mut out = Vec::with_capacity(lines.len());
    for (idx, line) in lines.iter().enumerate() {
        if (idx == 0 || idx == last) && is_blank(line) {
            continue;
        }
        let trimmed = match line.char_indices().find(|&(_, c)| !is_kotlin_whitespace(c)) {
            Some((pos, _)) if line[pos..].starts_with(prefix) => &line[pos + prefix.len()..],
            _ => line,
        };
        out.push(trimmed);
    }
    Some(Constant::String(out.join("\n").into()))
}

/// Evaluates unary intrinsics gated by `LanguageFeature.IntrinsicConstEvaluation`.
pub(super) fn intrinsic_unary(name: &str, receiver: &Constant) -> Option<Constant> {
    match (name, receiver) {
        ("uppercase", Constant::String(text)) => Some(map_string_case(text, true)),
        ("lowercase", Constant::String(text)) => Some(map_string_case(text, false)),
        ("trim", Constant::String(text)) => {
            map_string_text(text, |s| s.trim_matches(is_kotlin_whitespace).to_owned())
        }
        ("trimStart", Constant::String(text)) => map_string_text(text, |s| {
            s.trim_start_matches(is_kotlin_whitespace).to_owned()
        }),
        ("trimEnd", Constant::String(text)) => map_string_text(text, |s| {
            s.trim_end_matches(is_kotlin_whitespace).to_owned()
        }),
        ("trimIndent", Constant::String(text)) => map_string_text(text, trim_indent),
        ("trimMargin", Constant::String(text)) => trim_margin(text, &JvmString::from("|")),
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
        ("inv", Constant::Byte(v)) => Some(Constant::Byte(!v)),
        ("inv", Constant::Short(v)) => Some(Constant::Short(!v)),
        _ => None,
    }
}

/// Evaluates `String.get(Int)` (including `s[i]`), returning `None` when the
/// index is out of UTF-16 bounds.
pub(super) fn string_get(receiver: &Constant, index: &Constant) -> Option<Constant> {
    let (Constant::String(text), Constant::Int(idx)) = (receiver, index) else {
        return None;
    };
    let idx = usize::try_from(*idx).ok()?;
    text.to_units().get(idx).copied().map(Constant::Char)
}

/// Evaluates `receiver.compareTo(argument)` for `String`, `Boolean`, `Char`,
/// and signed numeric primitives.
pub(super) fn compare_to(receiver: &Constant, argument: &Constant) -> Option<Constant> {
    let ord_to_int = |ord: Ordering| match ord {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    };
    match (receiver, argument) {
        (Constant::String(a), Constant::String(b)) => {
            let au = a.to_units();
            let bu = b.to_units();
            for (x, y) in au.iter().zip(bu.iter()) {
                if x != y {
                    return Some(Constant::Int(i32::from(*x) - i32::from(*y)));
                }
            }
            Some(Constant::Int(au.len() as i32 - bu.len() as i32))
        }
        (Constant::Boolean(a), Constant::Boolean(b)) => Some(Constant::Int(ord_to_int(a.cmp(b)))),
        (Constant::Char(a), Constant::Char(b)) => {
            Some(Constant::Int(i32::from(*a) - i32::from(*b)))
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
                return Some(Constant::Int(ord_to_int(a.total_cmp(&b))));
            }
            if matches!(receiver, Constant::Float(_)) || matches!(argument, Constant::Float(_)) {
                let (Some(Constant::Float(a)), Some(Constant::Float(b))) = (
                    receiver.cast(PrimitiveType::Float),
                    argument.cast(PrimitiveType::Float),
                ) else {
                    return None;
                };
                return Some(Constant::Int(ord_to_int(a.total_cmp(&b))));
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

/// Evaluates `receiver.equals(argument)` for non-unsigned built-in values
/// (`LanguageFeature.IntrinsicConstEvaluation`).
pub(super) fn kotlin_equals(receiver: &Constant, argument: &Constant) -> Option<Constant> {
    if matches!(receiver, Constant::Unsigned(_)) {
        return None;
    }
    let eq = match (receiver, argument) {
        (Constant::Float(a), Constant::Float(b)) => {
            (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits()
        }
        (Constant::Double(a), Constant::Double(b)) => {
            (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits()
        }
        _ => receiver == argument,
    };
    Some(Constant::Boolean(eq))
}

/// Evaluates `kotlin.floorDiv` on signed integers (`Byte`, `Short`, `Int`,
/// `Long`), returning `None` on division by zero.
pub(super) fn floor_div(receiver: &Constant, argument: &Constant) -> Option<Constant> {
    let as_int = |c: &Constant| match c {
        Constant::Byte(v) => Some(i32::from(*v)),
        Constant::Short(v) => Some(i32::from(*v)),
        Constant::Int(v) => Some(*v),
        _ => None,
    };
    let as_long = |c: &Constant| match c {
        Constant::Byte(v) => Some(i64::from(*v)),
        Constant::Short(v) => Some(i64::from(*v)),
        Constant::Int(v) => Some(i64::from(*v)),
        Constant::Long(v) => Some(*v),
        _ => None,
    };
    if matches!(receiver, Constant::Long(_)) || matches!(argument, Constant::Long(_)) {
        let (a, b) = (as_long(receiver)?, as_long(argument)?);
        if b == 0 {
            return None;
        }
        let q = a.wrapping_div(b);
        let r = a.wrapping_rem(b);
        let res = if (a ^ b) < 0 && r != 0 {
            q.wrapping_sub(1)
        } else {
            q
        };
        return Some(Constant::Long(res));
    }
    let (a, b) = (as_int(receiver)?, as_int(argument)?);
    if b == 0 {
        return None;
    }
    let q = a.wrapping_div(b);
    let r = a.wrapping_rem(b);
    let res = if (a ^ b) < 0 && r != 0 {
        q.wrapping_sub(1)
    } else {
        q
    };
    Some(Constant::Int(res))
}

/// Evaluates `kotlin.mod` on signed integers and floating-point values,
/// returning `None` on integer division by zero.
pub(super) fn kotlin_mod(receiver: &Constant, argument: &Constant) -> Option<Constant> {
    let as_long = |c: &Constant| match c {
        Constant::Byte(v) => Some(i64::from(*v)),
        Constant::Short(v) => Some(i64::from(*v)),
        Constant::Int(v) => Some(i64::from(*v)),
        Constant::Long(v) => Some(*v),
        _ => None,
    };
    if let (Some(a), Some(b)) = (as_long(receiver), as_long(argument)) {
        if b == 0 {
            return None;
        }
        let r = a.wrapping_rem(b);
        let res = if r != 0 && (a ^ b) < 0 {
            r.wrapping_add(b)
        } else {
            r
        };
        return match argument {
            Constant::Byte(_) => Some(Constant::Byte(res as i8)),
            Constant::Short(_) => Some(Constant::Short(res as i16)),
            Constant::Int(_) => Some(Constant::Int(res as i32)),
            Constant::Long(_) => Some(Constant::Long(res)),
            _ => None,
        };
    }
    match (receiver, argument) {
        (Constant::Float(a), Constant::Float(b)) => {
            let r = a % b;
            let res = if r != 0.0 && (r < 0.0) != (*b < 0.0) {
                r + b
            } else {
                r
            };
            Some(Constant::Float(res))
        }
        (Constant::Double(a), Constant::Double(b)) => {
            let r = a % b;
            let res = if r != 0.0 && (r < 0.0) != (*b < 0.0) {
                r + b
            } else {
                r
            };
            Some(Constant::Double(res))
        }
        (Constant::Float(a), Constant::Double(b)) => {
            let a = f64::from(*a);
            let r = a % b;
            let res = if r != 0.0 && (r < 0.0) != (*b < 0.0) {
                r + b
            } else {
                r
            };
            Some(Constant::Double(res))
        }
        (Constant::Double(a), Constant::Float(b)) => {
            let b = f64::from(*b);
            let r = a % b;
            let res = if r != 0.0 && (r < 0.0) != (b < 0.0) {
                r + b
            } else {
                r
            };
            Some(Constant::Double(res))
        }
        _ => None,
    }
}

/// Evaluates `kotlin.experimental.{and,or,xor}` on `Byte` and `Short`
/// (`LanguageFeature.IntrinsicConstEvaluation`).
pub(super) fn byte_short_bitwise(
    name: &str,
    receiver: &Constant,
    argument: &Constant,
) -> Option<Constant> {
    match (name, receiver, argument) {
        ("and", Constant::Byte(a), Constant::Byte(b)) => Some(Constant::Byte(a & b)),
        ("or", Constant::Byte(a), Constant::Byte(b)) => Some(Constant::Byte(a | b)),
        ("xor", Constant::Byte(a), Constant::Byte(b)) => Some(Constant::Byte(a ^ b)),
        ("and", Constant::Short(a), Constant::Short(b)) => Some(Constant::Short(a & b)),
        ("or", Constant::Short(a), Constant::Short(b)) => Some(Constant::Short(a | b)),
        ("xor", Constant::Short(a), Constant::Short(b)) => Some(Constant::Short(a ^ b)),
        _ => None,
    }
}
