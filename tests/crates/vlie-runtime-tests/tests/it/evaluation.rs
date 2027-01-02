// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Debug;
use std::str::FromStr;

use vlie_runtime::evaluation::{EvalMode, Verify};

/// Checks that exactly the words of `accepted` name a value, and that the error
/// for another word names every choice by its first spelling.
fn check_words<T>(accepted: &[(&[&str], T)])
where
    T: FromStr<Err = &'static str> + PartialEq + Debug,
{
    for (spellings, value) in accepted {
        for spelling in *spellings {
            assert_eq!(spelling.parse::<T>().as_ref(), Ok(value), "{spelling}");
            for near in [
                spelling.to_uppercase(),
                format!(" {spelling}"),
                format!("{spelling} "),
                format!("{spelling}s"),
                spelling[1..].to_owned(),
                spelling.replace(['_', '-'], " ") + "\0",
            ] {
                assert!(near.parse::<T>().is_err(), "{near:?}");
            }
        }
    }
    let error = "".parse::<T>().unwrap_err();
    for (spellings, _) in accepted {
        assert!(error.contains(spellings[0]), "{error}");
    }
}

/// An agent names the mode of an evaluation. A word that is none must not turn
/// into a mode that writes, or into one that doesn't.
#[test]
fn a_mode_is_named_by_its_words_alone() {
    check_words(&[
        (&["read_only", "read-only"], EvalMode::ReadOnly),
        (&["dry_run", "dry-run"], EvalMode::DryRun),
        (&["commit"], EvalMode::Commit),
    ]);
    for other in ["readonly", "read_-only", "dry", "committed", "parse_ok"] {
        assert!(other.parse::<EvalMode>().is_err(), "{other}");
    }
}

#[test]
fn a_verification_is_named_by_its_words_alone() {
    check_words(&[
        (&["none"], Verify::None),
        (&["parse_ok", "parse-ok"], Verify::ParseOk),
        (&["no_new_errors", "no-new-errors"], Verify::NoNewErrors),
    ]);
    for other in ["ok", "no_new-errors", "no-new_errors", "errors", "commit"] {
        assert!(other.parse::<Verify>().is_err(), "{other}");
    }
}

/// What nobody asked for is the careful choice: nothing is written, and edits
/// that don't parse are refused.
#[test]
fn an_evaluation_reads_only_and_checks_syntax_by_default() {
    assert_eq!(EvalMode::default(), EvalMode::ReadOnly);
    assert_eq!(Verify::default(), Verify::ParseOk);
}
