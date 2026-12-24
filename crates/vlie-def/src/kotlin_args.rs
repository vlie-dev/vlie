// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin call-argument-to-parameter mapping across positional, named,
//! defaulted, `vararg`, and trailing-lambda arguments.

use smol_str::SmolStr;
use vlie_stubs::KotlinValueParam;

/// Which parameter the last argument of a Kotlin call is passed to.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum LastArgument {
    /// The one the order of the arguments gives it, or the one it names.
    InOrder,
    /// The last one, whatever the other arguments leave unfilled: the argument
    /// is a lambda written after the parentheses (`f { ... }` or
    /// `f(a) { ... }`), or the value that an indexed assignment stores
    /// (`a[i] = value`).
    ToLastParameter,
}

/// Maps each of the `arg_count` arguments of a Kotlin call to its 0-based
/// non-`vararg` parameter index in `params`, returning `None` when the call's
/// argument shape cannot bind to `params` (unknown or duplicate named argument,
/// positional argument after a reordered named argument, excess positional
/// arguments, or an unfilled required parameter).
///
/// An argument absorbed into a `vararg` parameter yields `None` at its slot in
/// the returned vector so single-parameter contracts such as `callsInPlace`
/// never attach to `vararg` elements.
pub fn map_kotlin_call_args(
    params: &[KotlinValueParam],
    arg_count: usize,
    arg_names: &[Option<SmolStr>],
    last_argument: LastArgument,
) -> Option<Vec<Option<usize>>> {
    let param_count = params.len();
    if param_count == 0 {
        return (arg_count == 0).then(Vec::new);
    }

    let mut mapping = vec![None; arg_count];
    let mut param_filled = vec![false; param_count];

    let paren_end = match last_argument {
        LastArgument::ToLastParameter => {
            if arg_count == 0 {
                return None;
            }
            if arg_names
                .get(arg_count - 1)
                .and_then(|n| n.as_ref())
                .is_some()
            {
                return None;
            }
            let last_param = param_count - 1;
            if params[last_param].is_vararg {
                // Kotlin forbids passing a trailing lambda alongside
                // parenthesized vararg elements.
                if arg_count > 1 {
                    return None;
                }
                param_filled[last_param] = true;
                mapping[arg_count - 1] = None;
            } else {
                param_filled[last_param] = true;
                mapping[arg_count - 1] = Some(last_param);
            }
            arg_count - 1
        }
        LastArgument::InOrder => arg_count,
    };

    let mut next_param = 0usize;
    let mut in_vararg: Option<usize> = None;
    let mut seen_reordered_named = false;

    for (arg_idx, slot) in mapping.iter_mut().enumerate().take(paren_end) {
        if let Some(name) = arg_names.get(arg_idx).and_then(|n| n.as_deref()) {
            in_vararg = None;
            let p_idx = params.iter().position(|p| p.name.as_str() == name)?;
            if param_filled[p_idx] {
                return None;
            }
            if !seen_reordered_named && p_idx == next_param {
                next_param += 1;
            } else {
                seen_reordered_named = true;
            }
            param_filled[p_idx] = true;
            *slot = (!params[p_idx].is_vararg).then_some(p_idx);
        } else {
            if seen_reordered_named {
                return None;
            }
            if let Some(v_idx) = in_vararg {
                param_filled[v_idx] = true;
                *slot = None;
                continue;
            }
            if next_param >= param_count || param_filled[next_param] {
                return None;
            }
            if params[next_param].is_vararg {
                in_vararg = Some(next_param);
                param_filled[next_param] = true;
                *slot = None;
            } else {
                param_filled[next_param] = true;
                *slot = Some(next_param);
                next_param += 1;
            }
        }
    }

    let all_satisfied = params
        .iter()
        .enumerate()
        .all(|(idx, p)| param_filled[idx] || p.has_default || p.is_vararg);
    all_satisfied.then_some(mapping)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn param(name: &str, has_default: bool, is_vararg: bool) -> KotlinValueParam {
        KotlinValueParam {
            name: SmolStr::new(name),
            has_default,
            is_vararg,
        }
    }

    #[test]
    fn maps_reordered_named_arguments() {
        let params = [param("a", false, false), param("b", false, false)];
        let names = [Some(SmolStr::new("b")), Some(SmolStr::new("a"))];
        assert_eq!(
            map_kotlin_call_args(&params, 2, &names, LastArgument::InOrder),
            Some(vec![Some(1), Some(0)])
        );
    }

    #[test]
    fn maps_trailing_lambda_after_default_or_vararg() {
        let defaulted = [param("tag", true, false), param("block", false, false)];
        assert_eq!(
            map_kotlin_call_args(&defaulted, 1, &[None], LastArgument::ToLastParameter),
            Some(vec![Some(1)])
        );

        let vararg_then_block = [param("xs", false, true), param("block", false, false)];
        assert_eq!(
            map_kotlin_call_args(
                &vararg_then_block,
                3,
                &[None, None, None],
                LastArgument::ToLastParameter,
            ),
            Some(vec![None, None, Some(1)])
        );
        // Positional arguments inside `(...)` after a vararg remain in the vararg
        // and leave `block` unfilled when `block` has no default.
        assert_eq!(
            map_kotlin_call_args(
                &vararg_then_block,
                3,
                &[None, None, None],
                LastArgument::InOrder,
            ),
            None
        );

        let vararg_then_default_block = [param("xs", false, true), param("block", true, false)];
        assert_eq!(
            map_kotlin_call_args(
                &vararg_then_default_block,
                2,
                &[None, None],
                LastArgument::InOrder,
            ),
            Some(vec![None, None])
        );
    }

    #[test]
    fn rejects_unknown_or_duplicate_named_arguments() {
        let params = [param("a", false, false), param("b", true, false)];
        assert_eq!(
            map_kotlin_call_args(
                &params,
                1,
                &[Some(SmolStr::new("missing"))],
                LastArgument::InOrder,
            ),
            None
        );
        assert_eq!(
            map_kotlin_call_args(
                &params,
                2,
                &[Some(SmolStr::new("b")), None],
                LastArgument::ToLastParameter,
            ),
            None
        );
    }
}
