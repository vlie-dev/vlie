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

/// Which parameter slot one call argument binds to.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum MappedParam {
    /// A regular (non-`vararg`) value parameter at the 0-based index.
    Regular(usize),
    /// A `vararg` value parameter at the 0-based index.
    Vararg(usize),
}

impl MappedParam {
    /// 0-based index into the parameter list.
    pub fn index(self) -> usize {
        match self {
            Self::Regular(i) | Self::Vararg(i) => i,
        }
    }

    /// Whether this argument was absorbed into a `vararg` parameter.
    pub fn is_vararg(self) -> bool {
        matches!(self, Self::Vararg(_))
    }
}

/// Bitset tracking which parameter slots have been bound, avoiding heap
/// allocation for the common case of at most 64 parameters.
enum ParamFilled {
    Small(u64),
    Large(Vec<bool>),
}

impl ParamFilled {
    fn new(len: usize) -> Self {
        if len <= 64 {
            Self::Small(0)
        } else {
            Self::Large(vec![false; len])
        }
    }

    fn is_set(&self, idx: usize) -> bool {
        match self {
            Self::Small(mask) => (*mask & (1u64 << idx)) != 0,
            Self::Large(bits) => bits[idx],
        }
    }

    fn set(&mut self, idx: usize) {
        match self {
            Self::Small(mask) => *mask |= 1u64 << idx,
            Self::Large(bits) => bits[idx] = true,
        }
    }
}

/// Why a Kotlin call's arguments cannot map onto a candidate's value parameters.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ArgumentMappingError {
    /// A positional argument inside parentheses follows a named argument that
    /// is not in its own parameter's position (Kotlin 1.4+ mixed rule).
    MixingNamedAndPositional {
        /// 0-based index of the misplaced positional argument.
        arg_index: usize,
    },
    /// A named argument's label does not match any parameter of the callee.
    UnknownNamedArgument {
        /// 0-based index of the unknown named argument.
        arg_index: usize,
        /// The unrecognized parameter name written at the call site.
        name: SmolStr,
    },
    /// A parameter was already bound by a positional or earlier named argument.
    ArgumentPassedTwice {
        /// 0-based index of the duplicate argument.
        arg_index: usize,
        /// The name of the parameter bound more than once.
        name: SmolStr,
    },
    /// A positional argument or trailing lambda exceeds the available parameters.
    TooManyArguments {
        /// 0-based index of the first excess argument.
        arg_index: usize,
    },
    /// A trailing lambda outside parentheses targets a last parameter already
    /// bound inside the parentheses.
    TrailingLambdaAlreadyBound {
        /// 0-based index of the trailing lambda argument.
        arg_index: usize,
        /// The name of the already-bound last parameter.
        name: SmolStr,
    },
    /// A required parameter (no default, not `vararg`) received no argument.
    NoValueForParameter {
        /// 0-based index of the first unfilled required parameter.
        param_index: usize,
        /// The name of the unfilled required parameter.
        name: SmolStr,
    },
    /// A trailing lambda outside parentheses targets a `vararg` parameter.
    VarargOutsideParentheses {
        /// 0-based index of the trailing lambda argument.
        arg_index: usize,
        /// The name of the `vararg` parameter.
        name: SmolStr,
    },
}

/// Maps each of the `arg_count` arguments of a Kotlin call to its target
/// [`MappedParam`] in `params`, returning a structured [`ArgumentMappingError`]
/// describing the first shape violation when the call cannot bind to `params`.
///
/// Supports named arguments, Kotlin 1.4+ mixed positional-and-named arguments
/// (positional arguments may follow named arguments that remain in their own
/// parameter positions), defaulted parameters in any position, non-trailing
/// `vararg` parameters, and a trailing argument bound to the last parameter
/// via [`LastArgument::ToLastParameter`].
///
/// # Errors
///
/// Returns an [`ArgumentMappingError`] when an argument name is unknown or
/// duplicated, a positional argument follows a reordered named argument, an
/// excess argument or trailing lambda cannot bind, a trailing lambda targets a
/// `vararg` parameter, or a required parameter is left unfilled.
pub fn map_kotlin_arguments(
    params: &[KotlinValueParam],
    arg_count: usize,
    arg_names: &[Option<SmolStr>],
    last_argument: LastArgument,
) -> Result<Vec<MappedParam>, ArgumentMappingError> {
    let param_count = params.len();
    let paren_end = match last_argument {
        LastArgument::ToLastParameter => {
            if arg_count == 0 {
                return Err(ArgumentMappingError::TooManyArguments { arg_index: 0 });
            }
            if arg_names
                .get(arg_count - 1)
                .and_then(|n| n.as_ref())
                .is_some()
            {
                return Err(ArgumentMappingError::TooManyArguments {
                    arg_index: arg_count - 1,
                });
            }
            arg_count - 1
        }
        LastArgument::InOrder => arg_count,
    };

    let initial_cap = if params.iter().any(|p| p.is_vararg) {
        arg_count.min(param_count.saturating_add(16))
    } else {
        arg_count.min(param_count)
    };
    let mut mapping = Vec::with_capacity(initial_cap);
    let mut param_filled = ParamFilled::new(param_count);

    let mut next_param = 0usize;
    let mut in_vararg: Option<usize> = None;
    let mut seen_reordered_named = false;

    for arg_idx in 0..paren_end {
        if let Some(name) = arg_names.get(arg_idx).and_then(|n| n.as_deref()) {
            in_vararg = None;
            let Some(p_idx) = params.iter().position(|p| p.name.as_str() == name) else {
                return Err(ArgumentMappingError::UnknownNamedArgument {
                    arg_index: arg_idx,
                    name: SmolStr::new(name),
                });
            };
            if param_filled.is_set(p_idx) {
                return Err(ArgumentMappingError::ArgumentPassedTwice {
                    arg_index: arg_idx,
                    name: SmolStr::new(name),
                });
            }
            if !seen_reordered_named && p_idx == next_param {
                next_param += 1;
            } else {
                seen_reordered_named = true;
            }
            param_filled.set(p_idx);
            mapping.push(if params[p_idx].is_vararg {
                MappedParam::Vararg(p_idx)
            } else {
                MappedParam::Regular(p_idx)
            });
        } else {
            if seen_reordered_named {
                return Err(ArgumentMappingError::MixingNamedAndPositional { arg_index: arg_idx });
            }
            if let Some(v_idx) = in_vararg {
                param_filled.set(v_idx);
                mapping.push(MappedParam::Vararg(v_idx));
                continue;
            }
            if next_param >= param_count || param_filled.is_set(next_param) {
                return Err(ArgumentMappingError::TooManyArguments { arg_index: arg_idx });
            }
            if params[next_param].is_vararg {
                in_vararg = Some(next_param);
                param_filled.set(next_param);
                mapping.push(MappedParam::Vararg(next_param));
            } else {
                param_filled.set(next_param);
                mapping.push(MappedParam::Regular(next_param));
                next_param += 1;
            }
        }
    }

    if last_argument == LastArgument::ToLastParameter {
        let trailing_idx = arg_count - 1;
        if param_count == 0 {
            return Err(ArgumentMappingError::TooManyArguments {
                arg_index: trailing_idx,
            });
        }
        let last_param = param_count - 1;
        if params[last_param].is_vararg {
            return Err(ArgumentMappingError::VarargOutsideParentheses {
                arg_index: trailing_idx,
                name: params[last_param].name.clone(),
            });
        }
        if param_filled.is_set(last_param) {
            return Err(ArgumentMappingError::TrailingLambdaAlreadyBound {
                arg_index: trailing_idx,
                name: params[last_param].name.clone(),
            });
        }
        param_filled.set(last_param);
        mapping.push(MappedParam::Regular(last_param));
    }

    for (idx, p) in params.iter().enumerate() {
        if !param_filled.is_set(idx) && !p.has_default && !p.is_vararg {
            return Err(ArgumentMappingError::NoValueForParameter {
                param_index: idx,
                name: p.name.clone(),
            });
        }
    }

    Ok(mapping)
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
    map_kotlin_arguments(params, arg_count, arg_names, last_argument)
        .ok()
        .map(|slots| {
            slots
                .into_iter()
                .map(|slot| match slot {
                    MappedParam::Regular(idx) => Some(idx),
                    MappedParam::Vararg(_) => None,
                })
                .collect()
        })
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

    #[test]
    fn reports_structured_mapping_errors_for_all_forms() {
        let defaulted = [
            param("a", false, false),
            param("b", true, false),
            param("c", false, false),
        ];
        assert_eq!(
            map_kotlin_arguments(
                &defaulted,
                2,
                &[Some(SmolStr::new("a")), Some(SmolStr::new("c"))],
                LastArgument::InOrder,
            ),
            Ok(vec![MappedParam::Regular(0), MappedParam::Regular(2)])
        );
        assert_eq!(
            map_kotlin_arguments(&defaulted, 0, &[], LastArgument::InOrder),
            Err(ArgumentMappingError::NoValueForParameter {
                param_index: 0,
                name: SmolStr::new("a"),
            })
        );
        assert_eq!(
            map_kotlin_arguments(
                &defaulted,
                4,
                &[None, None, None, None],
                LastArgument::InOrder
            ),
            Err(ArgumentMappingError::TooManyArguments { arg_index: 3 })
        );
        assert_eq!(
            map_kotlin_arguments(
                &defaulted,
                2,
                &[Some(SmolStr::new("c")), None],
                LastArgument::InOrder,
            ),
            Err(ArgumentMappingError::MixingNamedAndPositional { arg_index: 1 })
        );
        // Kotlin 1.4+: positional argument after in-position named argument is accepted.
        assert_eq!(
            map_kotlin_arguments(
                &defaulted,
                3,
                &[Some(SmolStr::new("a")), None, None],
                LastArgument::InOrder,
            ),
            Ok(vec![
                MappedParam::Regular(0),
                MappedParam::Regular(1),
                MappedParam::Regular(2),
            ])
        );
        assert_eq!(
            map_kotlin_arguments(
                &defaulted,
                1,
                &[Some(SmolStr::new("missing"))],
                LastArgument::InOrder,
            ),
            Err(ArgumentMappingError::UnknownNamedArgument {
                arg_index: 0,
                name: SmolStr::new("missing"),
            })
        );
        assert_eq!(
            map_kotlin_arguments(
                &defaulted,
                2,
                &[None, Some(SmolStr::new("a"))],
                LastArgument::InOrder,
            ),
            Err(ArgumentMappingError::ArgumentPassedTwice {
                arg_index: 1,
                name: SmolStr::new("a"),
            })
        );

        let trailing_vararg = [param("blocks", false, true)];
        assert_eq!(
            map_kotlin_arguments(&trailing_vararg, 1, &[None], LastArgument::ToLastParameter),
            Err(ArgumentMappingError::VarargOutsideParentheses {
                arg_index: 0,
                name: SmolStr::new("blocks"),
            })
        );
        let trailing_dup = [param("a", true, false), param("block", false, false)];
        assert_eq!(
            map_kotlin_arguments(
                &trailing_dup,
                2,
                &[Some(SmolStr::new("block")), None],
                LastArgument::ToLastParameter,
            ),
            Err(ArgumentMappingError::TrailingLambdaAlreadyBound {
                arg_index: 1,
                name: SmolStr::new("block"),
            })
        );

        let non_trailing_vararg = [param("xs", false, true), param("tag", false, false)];
        assert_eq!(
            map_kotlin_arguments(
                &non_trailing_vararg,
                2,
                &[None, None],
                LastArgument::InOrder
            ),
            Err(ArgumentMappingError::NoValueForParameter {
                param_index: 1,
                name: SmolStr::new("tag"),
            })
        );
        assert_eq!(
            map_kotlin_arguments(
                &non_trailing_vararg,
                3,
                &[None, Some(SmolStr::new("xs")), Some(SmolStr::new("tag"))],
                LastArgument::InOrder,
            ),
            Err(ArgumentMappingError::ArgumentPassedTwice {
                arg_index: 1,
                name: SmolStr::new("xs"),
            })
        );
    }

    #[test]
    fn large_parameter_list_and_huge_arg_count_without_vararg() {
        let params: Vec<KotlinValueParam> = (0..70)
            .map(|i| param(&format!("p{i}"), i != 69, false))
            .collect();
        let names = [Some(SmolStr::new("p69")), Some(SmolStr::new("p0"))];
        assert_eq!(
            map_kotlin_arguments(&params, 2, &names, LastArgument::InOrder),
            Ok(vec![MappedParam::Regular(69), MappedParam::Regular(0)])
        );

        let small = [param("a", false, false), param("b", false, false)];
        assert_eq!(
            map_kotlin_arguments(&small, 1_000_000, &[], LastArgument::InOrder),
            Err(ArgumentMappingError::TooManyArguments { arg_index: 2 })
        );
    }

    #[test]
    fn huge_arg_count_with_vararg_does_not_overallocate() {
        let vararg_params = [param("xs", false, true), param("tag", false, false)];
        let bad_first = [Some(SmolStr::new("missing"))];
        assert_eq!(
            map_kotlin_arguments(
                &vararg_params,
                usize::MAX,
                &bad_first,
                LastArgument::InOrder
            ),
            Err(ArgumentMappingError::UnknownNamedArgument {
                arg_index: 0,
                name: SmolStr::new("missing"),
            })
        );
        assert_eq!(
            map_kotlin_arguments(&vararg_params, 1_000_000, &bad_first, LastArgument::InOrder),
            Err(ArgumentMappingError::UnknownNamedArgument {
                arg_index: 0,
                name: SmolStr::new("missing"),
            })
        );
    }
}
