// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An owned type as source writes it.

use vlie_extension_abi as api;

use super::MAX_DEPTH;

/// `ty` as Kotlin or Java source writes it, with `?` marking what Kotlin
/// knows to be nullable. A part nested more than 64 levels deep is written
/// `<unknown>`, as [`api::Type::Other`] is, so a type a caller built itself
/// can't exhaust the stack.
pub fn type_text(ty: &api::Type, kotlin: bool) -> String {
    let mut out = String::new();
    write(&mut out, ty, kotlin, 0);
    out
}

fn write_list(out: &mut String, types: &[api::Type], separator: &str, kotlin: bool, depth: u32) {
    for (index, ty) in types.iter().enumerate() {
        if index > 0 {
            out.push_str(separator);
        }
        write(out, ty, kotlin, depth);
    }
}

fn write(out: &mut String, ty: &api::Type, kotlin: bool, depth: u32) {
    const UNKNOWN: &str = "<unknown>";
    if depth >= MAX_DEPTH {
        out.push_str(UNKNOWN);
        return;
    }
    let depth = depth + 1;
    let mark = |nullable: api::Nullness| {
        if kotlin && nullable == api::Nullness::Nullable {
            "?"
        } else {
            ""
        }
    };
    match ty {
        api::Type::Class {
            name,
            args,
            nullable,
        } => {
            out.push_str(name);
            if !args.is_empty() {
                out.push('<');
                write_list(out, args, ", ", kotlin, depth);
                out.push('>');
            }
            out.push_str(mark(*nullable));
        }
        api::Type::Primitive(name) => out.push_str(name),
        api::Type::Array { element, nullable } if kotlin => {
            out.push_str("kotlin.Array<");
            write(out, element, kotlin, depth);
            out.push('>');
            out.push_str(mark(*nullable));
        }
        api::Type::Array { element, .. } => {
            write(out, element, kotlin, depth);
            out.push_str("[]");
        }
        api::Type::Wildcard { bound: None } => out.push_str(if kotlin { "*" } else { "?" }),
        api::Type::Wildcard {
            bound: Some((bound, ty)),
        } => {
            out.push_str(match (bound, kotlin) {
                (api::WildcardBound::Extends, true) => "out ",
                (api::WildcardBound::Super, true) => "in ",
                (api::WildcardBound::Extends, false) => "? extends ",
                (api::WildcardBound::Super, false) => "? super ",
            });
            write(out, ty, kotlin, depth);
        }
        api::Type::Intersection(parts) => write_list(out, parts, " & ", kotlin, depth),
        api::Type::Function {
            receiver,
            params,
            ret,
            suspend,
            nullable,
            ..
        } => {
            let mark = mark(*nullable);
            if !mark.is_empty() {
                out.push('(');
            }
            if *suspend {
                out.push_str("suspend ");
            }
            if let Some(receiver) = receiver {
                // A nullable function type is in parentheses of its own.
                let function = matches!(
                    receiver.as_ref(),
                    api::Type::Function { nullable, .. }
                        if !kotlin || *nullable != api::Nullness::Nullable
                );
                if function {
                    out.push('(');
                }
                write(out, receiver, kotlin, depth);
                out.push_str(if function { ")." } else { "." });
            }
            out.push('(');
            write_list(out, params, ", ", kotlin, depth);
            out.push_str(") -> ");
            write(out, ret, kotlin, depth);
            if !mark.is_empty() {
                out.push(')');
                out.push_str(mark);
            }
        }
        api::Type::Other => out.push_str(UNKNOWN),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_type_nested_without_end_is_cut() {
        let mut ty = api::Type::Primitive("int".into());
        for _ in 0..1_000 {
            ty = api::Type::Array {
                element: Box::new(ty),
                nullable: api::Nullness::Unknown,
            };
        }
        let text = type_text(&ty, false);
        assert!(text.starts_with("<unknown>[]"), "{text}");
        assert_eq!(text.matches("[]").count(), MAX_DEPTH as usize);
    }

    /// A function type before `.(` takes parentheses, as `A.(B) -> C` alone
    /// would read its receiver as `A`.
    #[test]
    fn a_function_typed_receiver_is_in_parentheses() {
        let named = |name: &str| api::Type::Class {
            name: name.into(),
            args: Vec::new(),
            nullable: api::Nullness::NotNull,
        };
        let function = |receiver: Option<api::Type>, params: Vec<api::Type>, ret, nullable| {
            api::Type::Function {
                receiver: receiver.map(Box::new),
                params,
                ret: Box::new(ret),
                suspend: false,
                kind: api::FunctionKind::Function,
                nullable,
            }
        };
        let extended = |nullable| {
            let receiver = function(None, vec![named("A")], named("B"), nullable);
            let ty = function(
                Some(receiver),
                Vec::new(),
                named("C"),
                api::Nullness::NotNull,
            );
            type_text(&ty, true)
        };
        assert_eq!(extended(api::Nullness::NotNull), "((A) -> B).() -> C");
        assert_eq!(extended(api::Nullness::Nullable), "((A) -> B)?.() -> C");
    }
}
