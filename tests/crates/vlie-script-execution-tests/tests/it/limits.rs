// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use vlie_core::config_defaults;
use vlie_salsa::VlieDatabase;
use vlie_script_execution::{Limits, MAX_RESULT_CHARS, limits::MAX_LOG_BYTES, run::Stop};

use crate::support::run;

#[test]
fn limits_keep_defaults_for_unspecified_settings_and_convert_mib_safely() {
    let default = Limits::default();
    assert_eq!(default.ticks, config_defaults::SCRIPT_TICKS);
    assert_eq!(
        default.heap_bytes,
        (config_defaults::SCRIPT_HEAP_MIB * 1024 * 1024) as usize
    );
    assert_eq!(
        default.deadline,
        Duration::from_secs(config_defaults::SCRIPT_DEADLINE_SECONDS)
    );
    assert_eq!(Limits::configured(None, None, None), default);
    for (ticks, heap, deadline, expected) in [
        (
            Some(1),
            None,
            None,
            Limits {
                ticks: 1,
                ..default
            },
        ),
        (
            None,
            Some(3),
            None,
            Limits {
                heap_bytes: 3 * 1024 * 1024,
                ..default
            },
        ),
        (
            None,
            None,
            Some(2),
            Limits {
                deadline: Duration::from_secs(2),
                ..default
            },
        ),
        (
            Some(0),
            Some(0),
            Some(0),
            Limits {
                ticks: 0,
                heap_bytes: 0,
                deadline: Duration::ZERO,
            },
        ),
        (
            Some(u64::MAX),
            Some(u64::MAX),
            Some(u64::MAX),
            Limits {
                ticks: u64::MAX,
                heap_bytes: usize::MAX,
                deadline: Duration::from_secs(u64::MAX),
            },
        ),
    ] {
        assert_eq!(Limits::configured(ticks, heap, deadline), expected);
    }
    assert_eq!(MAX_RESULT_CHARS, 60_000);
    assert_eq!(MAX_LOG_BYTES, 1024 * 1024);
}

#[test]
fn host_and_evaluator_costs_meet_the_budget_exactly_then_stop() {
    let run = run(
        &VlieDatabase::default(),
        Limits {
            ticks: 110,
            ..Limits::default()
        },
    );
    run.settle(9);
    run.charge_items(1);
    run.charge("workspace.files").unwrap();
    assert_eq!(run.charged_ticks(), 101);
    assert!(!run.is_over_budget());
    run.settle(10);
    assert!(run.is_over_budget());
    assert!(run.charge("workspace.symbols").is_err());
    assert_eq!(run.stop_reason(), Some(Stop::Ticks("workspace.symbols")));
    let spent = run.charged_ticks();
    assert!(run.charge("workspace.files").is_err());
    assert_eq!(run.charged_ticks(), spent);
    assert_eq!(run.stop_reason(), Some(Stop::Ticks("workspace.symbols")));
}

#[test]
fn a_large_host_charge_cannot_wrap_the_tick_budget() {
    let run = run(
        &VlieDatabase::default(),
        Limits {
            ticks: 100,
            ..Limits::default()
        },
    );
    run.charge_items(u64::MAX);
    assert!(run.is_over_budget());
    run.charge_items(1);
    assert!(run.is_over_budget());
    assert_eq!(run.charged_ticks(), u64::MAX);
    assert!(run.charge("workspace.files").is_err());
}

#[test]
fn maximum_tick_budget_distinguishes_exact_sum_from_overflow() {
    let limits = Limits {
        ticks: u64::MAX,
        ..Limits::default()
    };
    let exact = run(&VlieDatabase::default(), limits);
    exact.charge_items(u64::MAX - 1);
    exact.settle(1);
    assert!(!exact.is_over_budget());
    exact.settle(2);
    assert!(exact.is_over_budget());
    let overflow = run(&VlieDatabase::default(), limits);
    overflow.charge_items(u64::MAX);
    assert!(!overflow.is_over_budget());
    overflow.charge_items(1);
    assert!(overflow.is_over_budget());
    assert_eq!(overflow.charged_ticks(), u64::MAX);
    assert!(overflow.charge("workspace.files").is_err());
    assert_eq!(overflow.stop_reason(), Some(Stop::Ticks("workspace.files")));
    let cancelled = run(&VlieDatabase::default(), limits);
    cancelled.stop(Stop::Cancelled);
    cancelled.charge_items(u64::MAX);
    cancelled.charge_items(1);
    assert!(cancelled.is_over_budget());
    assert_eq!(cancelled.stop_reason(), Some(Stop::Cancelled));
}
