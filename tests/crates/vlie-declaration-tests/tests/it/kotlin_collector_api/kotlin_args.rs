// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How the arguments of a Kotlin call map to the parameters, checked against
//! the rules written out the long way.

use proptest::collection::vec;
use proptest::option::of;
use proptest::prelude::*;
use smol_str::{SmolStr, format_smolstr};
use vlie_binary_declarations::KotlinValueParam;
use vlie_item_tree::{
    ArgumentMappingError as Error, LastArgument, MappedParam, map_each_kotlin_argument,
    map_kotlin_arguments, map_kotlin_call_args, unfilled_parameter,
};

use LastArgument::{InOrder, ToLastParameter};
use MappedParam::{Regular, Vararg};

/// The parameters `written` lists: `a`, `b=` with a default, `c*` for a
/// `vararg`.
fn params(written: &str) -> Vec<KotlinValueParam> {
    written
        .split_whitespace()
        .map(|param| KotlinValueParam {
            name: param.trim_end_matches(['=', '*']).into(),
            has_default: param.contains('='),
            is_vararg: param.contains('*'),
        })
        .collect()
}

/// The labels of the arguments `written` lists, `_` for one without a name.
fn names(written: &str) -> Vec<Option<SmolStr>> {
    written
        .split_whitespace()
        .map(|name| (name != "_").then(|| name.into()))
        .collect()
}

fn each(parameters: &str, arguments: &str, last: LastArgument) -> Vec<Result<MappedParam, Error>> {
    let labels = names(arguments);
    map_each_kotlin_argument(&params(parameters), labels.len(), &labels, last)
}

fn mapped(
    parameters: &str,
    arguments: &str,
    last: LastArgument,
) -> Result<Vec<MappedParam>, Error> {
    let labels = names(arguments);
    map_kotlin_arguments(&params(parameters), labels.len(), &labels, last)
}

#[test]
fn arguments_fill_the_parameters_in_order() {
    for (parameters, arguments, last, kept) in [
        ("", "", InOrder, vec![]),
        ("a b", "_ _", InOrder, vec![Regular(0), Regular(1)]),
        ("a b=", "_", InOrder, vec![Regular(0)]),
        ("a= b", "b", InOrder, vec![Regular(1)]),
        // A name in its parameter's own position lets an unnamed one follow.
        (
            "a b c",
            "a _ c",
            InOrder,
            vec![Regular(0), Regular(1), Regular(2)],
        ),
        (
            "a b c",
            "_ b _",
            InOrder,
            vec![Regular(0), Regular(1), Regular(2)],
        ),
        // A `vararg` takes every argument that no name sends elsewhere.
        ("a*", "", InOrder, vec![]),
        (
            "a*",
            "_ _ _",
            InOrder,
            vec![Vararg(0), Vararg(0), Vararg(0)],
        ),
        (
            "a b* c",
            "_ _ _ c",
            InOrder,
            vec![Regular(0), Vararg(1), Vararg(1), Regular(2)],
        ),
        ("a* b", "a b", InOrder, vec![Vararg(0), Regular(1)]),
        // A lambda after the parentheses goes to the last parameter.
        ("a= b", "_", ToLastParameter, vec![Regular(1)]),
        (
            "a b= c",
            "_ _",
            ToLastParameter,
            vec![Regular(0), Regular(2)],
        ),
        (
            "a* b",
            "_ _ _",
            ToLastParameter,
            vec![Vararg(0), Vararg(0), Regular(1)],
        ),
        (
            "a= b= c",
            "b _",
            ToLastParameter,
            vec![Regular(1), Regular(2)],
        ),
    ] {
        assert_eq!(
            mapped(parameters, arguments, last),
            Ok(kept),
            "({parameters}) from ({arguments})"
        );
    }
}

#[test]
fn the_first_problem_of_a_call_is_the_one_it_reports() {
    for (parameters, arguments, last, error) in [
        ("", "_", InOrder, Error::TooManyArguments { arg_index: 0 }),
        (
            "a",
            "_ _ _",
            InOrder,
            Error::TooManyArguments { arg_index: 1 },
        ),
        (
            "a b",
            "b _",
            InOrder,
            Error::MixingNamedAndPositional { arg_index: 1 },
        ),
        (
            "a b",
            "x a",
            InOrder,
            Error::UnknownNamedArgument {
                arg_index: 0,
                name: "x".into(),
            },
        ),
        (
            "a b",
            "_ a",
            InOrder,
            Error::ArgumentPassedTwice {
                arg_index: 1,
                name: "a".into(),
            },
        ),
        (
            "a b= c",
            "_",
            InOrder,
            Error::NoValueForParameter {
                param_index: 2,
                name: "c".into(),
            },
        ),
        (
            "a b",
            "_ b _",
            ToLastParameter,
            Error::TrailingLambdaAlreadyBound {
                arg_index: 2,
                name: "b".into(),
            },
        ),
        (
            "a b*",
            "_ _",
            ToLastParameter,
            Error::VarargOutsideParentheses {
                arg_index: 1,
                name: "b".into(),
            },
        ),
        (
            "",
            "_",
            ToLastParameter,
            Error::TooManyArguments { arg_index: 0 },
        ),
        // What stands after the parentheses has no name, and is there.
        (
            "a",
            "a",
            ToLastParameter,
            Error::TooManyArguments { arg_index: 0 },
        ),
        (
            "a= b=",
            "_ b",
            ToLastParameter,
            Error::TooManyArguments { arg_index: 1 },
        ),
        (
            "a=",
            "",
            ToLastParameter,
            Error::TooManyArguments { arg_index: 0 },
        ),
        // An argument's problem comes before a missing one.
        (
            "a b",
            "x",
            InOrder,
            Error::UnknownNamedArgument {
                arg_index: 0,
                name: "x".into(),
            },
        ),
    ] {
        assert_eq!(
            mapped(parameters, arguments, last),
            Err(error),
            "({parameters}) from ({arguments})"
        );
    }
}

#[test]
fn a_problem_leaves_the_other_arguments_their_parameters() {
    let found = each("a b c", "_ x _ c a b", InOrder);
    assert_eq!(
        found,
        [
            Ok(Regular(0)),
            Err(Error::UnknownNamedArgument {
                arg_index: 1,
                name: "x".into()
            }),
            Err(Error::MixingNamedAndPositional { arg_index: 2 }),
            Ok(Regular(2)),
            Err(Error::ArgumentPassedTwice {
                arg_index: 4,
                name: "a".into()
            }),
            Ok(Regular(1)),
        ]
    );
    let found = each("a b", "_ _ _ _", ToLastParameter);
    assert_eq!(
        found,
        [
            Ok(Regular(0)),
            Ok(Regular(1)),
            Err(Error::TooManyArguments { arg_index: 2 }),
            Err(Error::TrailingLambdaAlreadyBound {
                arg_index: 3,
                name: "b".into()
            }),
        ]
    );
    // An unfinished call without arguments has none to map.
    assert!(each("a", "", ToLastParameter).is_empty());
}

#[test]
fn labels_can_be_fewer_than_the_arguments() {
    let parameters = params("a b");
    assert_eq!(
        map_kotlin_arguments(&parameters, 2, &[], InOrder),
        Ok(vec![Regular(0), Regular(1)])
    );
    assert_eq!(
        map_kotlin_arguments(&parameters, 2, &names("a"), ToLastParameter),
        Ok(vec![Regular(0), Regular(1)])
    );
    // A label past the arguments names none.
    assert_eq!(
        map_kotlin_arguments(&parameters[..1], 1, &names("_ a"), InOrder),
        Ok(vec![Regular(0)])
    );
}

#[test]
fn a_contract_sees_no_index_for_a_vararg_element() {
    let call = |parameters: &str, arguments: &str| {
        let labels = names(arguments);
        map_kotlin_call_args(&params(parameters), labels.len(), &labels, InOrder)
    };
    assert_eq!(call("a b*", "_ _ _"), Some(vec![Some(0), None, None]));
    assert_eq!(call("a b", "b a"), Some(vec![Some(1), Some(0)]));
    assert_eq!(call("a b", "_"), None);
}

#[test]
fn a_mapped_parameter_gives_its_index() {
    assert_eq!((Regular(3).index(), Regular(3).is_vararg()), (3, false));
    assert_eq!((Vararg(2).index(), Vararg(2).is_vararg()), (2, true));
}

#[test]
fn the_parameter_count_changes_no_rule() {
    // The filled parameters are bits of one word up to 64 of them.
    for count in [1, 63, 64, 65, 130] {
        let parameters: Vec<_> = (0..count)
            .map(|index| KotlinValueParam {
                name: format_smolstr!("p{index}"),
                has_default: false,
                is_vararg: false,
            })
            .collect();
        let reversed: Vec<_> = (0..count)
            .rev()
            .map(|index| Some(format_smolstr!("p{index}")))
            .collect();
        let found = map_kotlin_arguments(&parameters, count, &reversed, InOrder).unwrap();
        let expected: Vec<_> = (0..count).rev().map(Regular).collect();
        assert_eq!(found, expected, "{count}");
        for missing in [0, count / 2, count - 1] {
            let mut found = found.clone();
            found.retain(|slot| slot.index() != missing);
            assert_eq!(unfilled_parameter(&parameters, &found), Some(missing));
        }
        assert_eq!(unfilled_parameter(&parameters, &found), None);
        let mut twice = reversed;
        twice[count - 1] = Some(format_smolstr!("p{}", count - 1));
        let last = map_kotlin_arguments(&parameters, count, &twice, InOrder);
        if count > 1 {
            assert_eq!(
                last,
                Err(Error::ArgumentPassedTwice {
                    arg_index: count - 1,
                    name: format_smolstr!("p{}", count - 1),
                })
            );
        }
    }
}

/// The rules of the Kotlin specification, each argument read from the one
/// before it. `Err` holds only which argument has no parameter.
fn by_the_rules(
    parameters: &[KotlinValueParam],
    labels: &[Option<SmolStr>],
    last: LastArgument,
) -> Vec<Result<usize, usize>> {
    let mut found: Vec<Result<usize, usize>> = Vec::new();
    let mut needs_names = false;
    for (index, label) in labels.iter().enumerate() {
        let free = |at: &usize| !found.contains(&Ok(*at));
        // While the order holds, the parameter after the previous argument's,
        // or the same one for a `vararg` that no name was needed for.
        let next = match found.last() {
            None => 0,
            Some(Ok(at)) if parameters[*at].is_vararg && labels[index - 1].is_none() => *at,
            Some(Ok(at)) => at + 1,
            Some(Err(_)) => parameters.len(),
        };
        let slot = if last == ToLastParameter && index + 1 == labels.len() {
            let at = parameters.len().checked_sub(1);
            at.filter(free).filter(|at| !parameters[*at].is_vararg)
        } else if let Some(label) = label {
            let named = parameters.iter().position(|param| param.name == *label);
            let slot = named.filter(free);
            needs_names |= slot != Some(next);
            slot
        } else {
            (!needs_names && next < parameters.len()).then_some(next)
        };
        found.push(slot.ok_or(index));
    }
    found
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn any_call_maps_by_the_rules(
        // At most one `vararg`, as the language allows.
        defaults in vec(any::<bool>(), 0..5),
        vararg in of(0usize..5),
        labels in vec(of(0usize..6), 0..7),
        after in any::<bool>(),
    ) {
        let parameters: Vec<_> = defaults
            .iter()
            .enumerate()
            .map(|(index, &has_default)| KotlinValueParam {
                name: format_smolstr!("p{index}"),
                has_default: has_default && vararg != Some(index),
                is_vararg: vararg == Some(index),
            })
            .collect();
        let mut labels: Vec<_> = labels
            .iter()
            .map(|label| label.map(|index| format_smolstr!("p{index}")))
            .collect();
        let last = if after { ToLastParameter } else { InOrder };
        if after && let Some(label) = labels.last_mut() {
            *label = None;
        }
        let found = map_each_kotlin_argument(&parameters, labels.len(), &labels, last);
        let shown: Vec<_> = found
            .iter()
            .enumerate()
            .map(|(index, slot)| slot.as_ref().map(|slot| slot.index()).map_err(|_| index))
            .collect();
        prop_assert_eq!(&shown, &by_the_rules(&parameters, &labels, last));
        for slot in found.iter().flatten() {
            prop_assert_eq!(slot.is_vararg(), parameters[slot.index()].is_vararg);
        }

        // The whole call maps when each argument does and none is missing.
        let whole = map_kotlin_arguments(&parameters, labels.len(), &labels, last);
        let slots: Result<Vec<_>, _> = found.into_iter().collect();
        match slots {
            _ if after && labels.is_empty() => prop_assert!(whole.is_err()),
            Err(first) => prop_assert_eq!(whole, Err(first)),
            Ok(slots) => match unfilled_parameter(&parameters, &slots) {
                None => prop_assert_eq!(whole, Ok(slots)),
                Some(param_index) => {
                    let parameter = &parameters[param_index];
                    prop_assert!(!parameter.has_default && !parameter.is_vararg);
                    prop_assert!(slots.iter().all(|slot| slot.index() != param_index));
                    let name = parameter.name.clone();
                    prop_assert_eq!(whole, Err(Error::NoValueForParameter { param_index, name }));
                }
            },
        }
    }
}
