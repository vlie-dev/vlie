// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How a kotlinc command line splits into arguments, as kotlinc 2.4 and 2.5
//! split it.

use vlie_test_support as _;

use vlie_core::{KotlincArgument, kotlinc_arguments};

/// The flags and the values of `args`.
fn split<'a>(args: &'a [&'a str]) -> Vec<(&'a str, Option<&'a str>)> {
    kotlinc_arguments(args)
        .map(|argument| (argument.flag, argument.value))
        .collect()
}

#[test]
fn a_value_stands_after_an_equals_sign_or_in_the_next_word() {
    for flag in [
        "-P",
        "-Xplugin",
        "-Xfriend-paths",
        "-XXdump-model",
        "-api-version",
        "-classpath",
        "-cp",
        "-d",
        "-e",
        "-expression",
        "-jdk-home",
        "-jvm-target",
        "-language-version",
        "-module-name",
        "-opt-in",
        "-Xopt-in",
        "-script-templates",
    ] {
        assert_eq!(split(&[flag, "v", "w"]), [(flag, Some("v")), ("w", None)]);
        assert_eq!(
            split(&[&format!("{flag}=v"), "w"]),
            [(flag, Some("v")), ("w", None)]
        );
        // The value may look like an argument or hold an equals sign.
        assert_eq!(
            split(&[flag, "-progressive"]),
            [(flag, Some("-progressive"))]
        );
        assert_eq!(split(&[flag, "a=b"]), [(flag, Some("a=b"))]);
        assert_eq!(split(&[&format!("{flag}=a=b")]), [(flag, Some("a=b"))]);
        assert_eq!(split(&[&format!("{flag}=")]), [(flag, Some(""))]);
        assert_eq!(split(&[flag]), [(flag, None)]);
    }
}

/// A switch, an unknown argument and a source path leave the next word alone.
#[test]
fn a_switch_takes_no_word() {
    for flag in [
        "-progressive",
        "-nowarn",
        "-Wextra",
        "-Xwhen-guards",
        "-no-such-flag",
        "-modules",
        "-D",
        "src/A.kt",
        "",
    ] {
        assert_eq!(split(&[flag, "false"]), [(flag, None), ("false", None)]);
    }
}

/// Internal feature arguments retain the signed name including an invalid
/// suffix, and their supported split spelling consumes the next word.
#[test]
fn internal_feature_values_are_consumed_whole() {
    assert_eq!(
        split(&["-XXLanguage:+WhenGuards=true"]),
        [("-XXLanguage", Some("+WhenGuards=true"))]
    );
    assert_eq!(
        split(&["-XXLanguage", "+WhenGuards", "-progressive"]),
        [("-XXLanguage", Some("+WhenGuards")), ("-progressive", None)]
    );
    assert_eq!(
        split(&["-XXLanguage=+WhenGuards"]),
        [("-XXLanguage=+WhenGuards", None)]
    );
}

#[test]
fn a_switch_is_off_by_the_word_false_alone() {
    for (value, on) in [
        (None, Some(true)),
        (Some("true"), Some(true)),
        (Some("false"), Some(false)),
        // kotlinc rejects these, so they aren't settings.
        (Some(""), None),
        (Some("False"), None),
    ] {
        let argument = KotlincArgument {
            flag: "-progressive",
            value,
        };
        assert_eq!(argument.switch_value(), on, "{value:?}");
    }
}

/// Every word after `--` is a source path, unless the `--` is itself the
/// value of an argument.
#[test]
fn a_double_dash_ends_the_arguments() {
    assert_eq!(split(&["--", "-progressive"]), []);
    assert_eq!(
        split(&["-nowarn", "--", "-d", "out", "--"]),
        [("-nowarn", None)]
    );
    assert_eq!(
        split(&["-d", "--", "-nowarn"]),
        [("-d", Some("--")), ("-nowarn", None)]
    );
    let mut arguments = kotlinc_arguments(&["--", "-nowarn"]);
    assert_eq!(arguments.next(), None);
    assert_eq!(arguments.next(), None, "the end is final");
    let mut arguments = kotlinc_arguments(&["-nowarn", "--", "-progressive", "-Wextra"]);
    assert_eq!(arguments.next().map(|arg| arg.flag), Some("-nowarn"));
    for _ in 0..3 {
        assert_eq!(arguments.next(), None, "the delimiter ended all arguments");
    }
    assert_eq!(split(&["---", "--="]), [("---", None), ("--", Some(""))]);
    assert_eq!(split(&[]), []);
}
