// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin call-argument-to-parameter mapping across positional, named,
//! defaulted, `vararg`, and trailing-lambda arguments.

use smol_str::SmolStr;
use vlie_binary_declarations::KotlinValueParam;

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
    if last_argument == LastArgument::ToLastParameter
        && (arg_count == 0 || arg_names.get(arg_count - 1).is_some_and(Option::is_some))
    {
        return Err(ArgumentMappingError::TooManyArguments {
            arg_index: arg_count.saturating_sub(1),
        });
    }
    let param_count = params.len();
    let initial_cap = if params.iter().any(|p| p.is_vararg) {
        arg_count.min(param_count.saturating_add(16))
    } else {
        arg_count.min(param_count)
    };
    let mut mapping = Vec::with_capacity(initial_cap);
    // The first error ends the walk, however many arguments follow it.
    for mapped in each_argument(params, arg_count, arg_names, last_argument) {
        mapping.push(mapped?);
    }
    match unfilled_parameter(params, &mapping) {
        Some(param_index) => Err(ArgumentMappingError::NoValueForParameter {
            param_index,
            name: params[param_index].name.clone(),
        }),
        None => Ok(mapping),
    }
}

/// The 0-based index of the first parameter of `params` that a call must pass
/// a value and that `mapping` gives none: it has no default and isn't
/// `vararg`.
pub fn unfilled_parameter(params: &[KotlinValueParam], mapping: &[MappedParam]) -> Option<usize> {
    let mut filled = ParamFilled::new(params.len());
    for slot in mapping {
        filled.set(slot.index());
    }
    params
        .iter()
        .enumerate()
        .position(|(index, param)| !filled.is_set(index) && !param.has_default && !param.is_vararg)
}

/// Maps each argument as [`map_kotlin_arguments`] does, for a call that can be
/// unfinished: an argument that no parameter takes has its own error and the
/// ones after it are still mapped, and a parameter without a value is no
/// error.
///
/// As kotlinc does, an argument whose name is unknown or already used allows
/// only named arguments after it, and a positional one with no parameter left
/// changes nothing for the rest.
pub fn map_each_kotlin_argument(
    params: &[KotlinValueParam],
    arg_count: usize,
    arg_names: &[Option<SmolStr>],
    last_argument: LastArgument,
) -> Vec<Result<MappedParam, ArgumentMappingError>> {
    each_argument(params, arg_count, arg_names, last_argument).collect()
}

/// What each argument maps to, by [`map_each_kotlin_argument`]'s rules, read
/// one at a time.
fn each_argument(
    params: &[KotlinValueParam],
    arg_count: usize,
    arg_names: &[Option<SmolStr>],
    last_argument: LastArgument,
) -> impl Iterator<Item = Result<MappedParam, ArgumentMappingError>> {
    let after_parentheses = match last_argument {
        LastArgument::ToLastParameter => arg_count.checked_sub(1),
        LastArgument::InOrder => None,
    };
    let mut mapper = ArgumentMapper {
        params,
        filled: ParamFilled::new(params.len()),
        next: 0,
        named_only: false,
    };
    (0..arg_count).map(move |arg_index| {
        if Some(arg_index) == after_parentheses {
            return mapper.after_parentheses(arg_index);
        }
        match arg_names.get(arg_index).and_then(Option::as_ref) {
            Some(name) => mapper.named(arg_index, name),
            None => mapper.positional(arg_index),
        }
    })
}

/// The parameters that the arguments read so far leave for the next one.
struct ArgumentMapper<'a> {
    params: &'a [KotlinValueParam],
    /// Whether each parameter has an argument.
    filled: ParamFilled,
    /// The parameter a positional argument goes to. A `vararg` stays the next
    /// one, whichever arguments follow its own.
    next: usize,
    /// Whether an argument stood out of its parameter's position, after which
    /// every argument needs a name.
    named_only: bool,
}

impl ArgumentMapper<'_> {
    fn fill(&mut self, index: usize) -> MappedParam {
        self.filled.set(index);
        if self.params[index].is_vararg {
            MappedParam::Vararg(index)
        } else {
            MappedParam::Regular(index)
        }
    }

    fn named(
        &mut self,
        arg_index: usize,
        name: &SmolStr,
    ) -> Result<MappedParam, ArgumentMappingError> {
        // The name of a parameter in its own position keeps the order.
        let in_order = !std::mem::replace(&mut self.named_only, true);
        let Some(index) = self.params.iter().position(|p| p.name == *name) else {
            return Err(ArgumentMappingError::UnknownNamedArgument {
                arg_index,
                name: name.clone(),
            });
        };
        if self.filled.is_set(index) {
            return Err(ArgumentMappingError::ArgumentPassedTwice {
                arg_index,
                name: name.clone(),
            });
        }
        if in_order && index == self.next {
            self.next += 1;
            self.named_only = false;
        }
        Ok(self.fill(index))
    }

    fn positional(&mut self, arg_index: usize) -> Result<MappedParam, ArgumentMappingError> {
        if self.named_only {
            return Err(ArgumentMappingError::MixingNamedAndPositional { arg_index });
        }
        let index = self.next;
        let Some(param) = self.params.get(index) else {
            return Err(ArgumentMappingError::TooManyArguments { arg_index });
        };
        if !param.is_vararg {
            self.next += 1;
        }
        Ok(self.fill(index))
    }

    /// Maps the argument written after the parentheses.
    fn after_parentheses(&mut self, arg_index: usize) -> Result<MappedParam, ArgumentMappingError> {
        let Some(last) = self.params.last() else {
            return Err(ArgumentMappingError::TooManyArguments { arg_index });
        };
        let index = self.params.len() - 1;
        if last.is_vararg {
            return Err(ArgumentMappingError::VarargOutsideParentheses {
                arg_index,
                name: last.name.clone(),
            });
        }
        if self.filled.is_set(index) {
            return Err(ArgumentMappingError::TrailingLambdaAlreadyBound {
                arg_index,
                name: last.name.clone(),
            });
        }
        Ok(self.fill(index))
    }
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
