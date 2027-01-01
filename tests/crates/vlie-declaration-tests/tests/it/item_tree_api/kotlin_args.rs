// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_binary_declarations::KotlinValueParam;
use vlie_item_tree::kotlin_args::*;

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
/// An unfinished call keeps the place of every argument that has one.
#[test]
fn each_argument_of_an_unfinished_call_is_mapped() {
    let params = [
        param("a", false, false),
        param("b", false, false),
        param("block", false, false),
    ];
    let named = |name: &str| Some(SmolStr::new(name));
    let mapped = |names: &[Option<SmolStr>], last| {
        map_each_kotlin_argument(&params, names.len(), names, last)
    };
    let regular = |index| Ok(MappedParam::Regular(index));
    assert_eq!(mapped(&[None], LastArgument::InOrder), [regular(0)]);
    assert_eq!(mapped(&[None], LastArgument::ToLastParameter), [regular(2)]);
    assert_eq!(
        mapped(
            &[named("b"), named("a"), None],
            LastArgument::ToLastParameter
        ),
        [regular(1), regular(0), regular(2)]
    );
    assert_eq!(
        mapped(&[named("no"), None, named("a")], LastArgument::InOrder),
        [
            Err(ArgumentMappingError::UnknownNamedArgument {
                arg_index: 0,
                name: SmolStr::new("no"),
            }),
            Err(ArgumentMappingError::MixingNamedAndPositional { arg_index: 1 }),
            regular(0),
        ]
    );
    assert_eq!(
        mapped(&[None, None, None, None], LastArgument::ToLastParameter),
        [
            regular(0),
            regular(1),
            regular(2),
            Err(ArgumentMappingError::TrailingLambdaAlreadyBound {
                arg_index: 3,
                name: SmolStr::new("block"),
            }),
        ]
    );
    assert_eq!(
        unfilled_parameter(&params, &[MappedParam::Regular(0), MappedParam::Regular(2)]),
        Some(1)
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
