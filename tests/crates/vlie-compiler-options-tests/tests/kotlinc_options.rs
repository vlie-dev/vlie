// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How a build's kotlinc arguments are read, as kotlinc's own argument parser
//! reads them.

use vlie_test_support as _;

use std::path::PathBuf;

use vlie_compiler_options::{KotlinPluginConfig, KotlincOptions};
use vlie_core::{JavaAnnotationKind, JavaAnnotationReportLevel, KotlinFeatures, KotlinVersion};

fn parse(args: &[&str]) -> KotlincOptions {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    KotlincOptions::parse(&args)
}

/// The fields `args` set, without the record of the arguments themselves.
fn read(args: &[&str]) -> KotlincOptions {
    KotlincOptions {
        raw_args: Vec::new(),
        ..parse(args)
    }
}

fn progressive() -> KotlinFeatures {
    KotlinFeatures::from_compiler_args(&["-progressive"])
}

fn plugin(id: &str, options: &[&str]) -> KotlinPluginConfig {
    KotlinPluginConfig {
        id: id.into(),
        options: options.iter().map(|&option| option.into()).collect(),
    }
}

type Case = (&'static str, &'static str, fn(&mut KotlincOptions));

/// Every argument that takes one value, with a value and what it sets.
const SINGLE_VALUES: &[Case] = &[
    ("-language-version", "2.1", |o| {
        o.language_version = Some(KotlinVersion::V2_1);
    }),
    ("-api-version", "2.0", |o| {
        o.api_version = Some(KotlinVersion::V2_0);
    }),
    ("-module-name", "app_main", |o| {
        o.module_name = Some("app_main".into());
    }),
    ("-jvm-target", "1.8", |o| o.jvm_target = Some("1.8".into())),
    ("-Xjdk-release", "17", |o| o.jdk_release = Some(17)),
    ("-Xjvm-default", "all", |o| {
        o.jvm_default = Some("all".into());
    }),
    ("-jvm-default", "enable", |o| {
        o.jvm_default = Some("enable".into());
    }),
    ("-Xexplicit-api", "strict", |o| {
        o.explicit_api = Some("strict".into());
    }),
    ("-Xjspecify-annotations", "warn", |o| {
        o.jspecify_annotations = Some("warn".into());
    }),
];

/// Every argument that lists values, with two of them and what they set.
const LISTS: &[Case] = &[
    ("-Xjsr305", "strict,@a.B:warn", |o| {
        o.jsr305 = vec!["strict".into(), "@a.B:warn".into()];
    }),
    ("-Xjsr305-annotations", "strict,@a.B:warn", |o| {
        o.jsr305 = vec!["strict".into(), "@a.B:warn".into()];
    }),
    ("-Xnullability-annotations", "@a:warn,@b:strict", |o| {
        o.nullability_annotations = vec!["@a:warn".into(), "@b:strict".into()];
    }),
    ("-Xfriend-paths", "lib.jar,out/classes", |o| {
        o.friend_paths = vec!["lib.jar".into(), "out/classes".into()];
    }),
    ("-opt-in", "a.A,b.B", |o| {
        o.opt_in = vec!["a.A".into(), "b.B".into()];
    }),
    ("-Xopt-in", "a.A,b.B", |o| {
        o.opt_in = vec!["a.A".into(), "b.B".into()];
    }),
    ("-Xplugin", "a.jar,b.jar", |o| {
        o.plugins = vec![plugin("a.jar", &[]), plugin("b.jar", &[])];
    }),
    ("-P", "plugin:a:k=v,plugin:b:k=w", |o| {
        o.plugins = vec![plugin("a", &["k=v"]), plugin("b", &["k=w"])];
    }),
];

#[track_caller]
fn assert_sets(args: &[&str], set: fn(&mut KotlincOptions)) {
    let mut expected = KotlincOptions::default();
    set(&mut expected);
    assert_eq!(read(args), expected, "{args:?}");
}

#[test]
fn no_argument_sets_nothing() {
    assert_eq!(parse(&[]), KotlincOptions::default());
}

#[test]
fn a_value_follows_as_the_next_word_or_after_an_equals_sign() {
    for &(flag, value, set) in SINGLE_VALUES.iter().chain(LISTS) {
        assert_sets(&[flag, value], set);
        assert_sets(&[&format!("{flag}={value}")], set);
        // A word is no value of the argument when it only starts like it.
        assert_sets(&[&format!("{flag}{value}")], |_| {});
        assert_sets(&[&format!("{flag}x={value}")], |_| {});
    }
}

#[test]
fn the_last_of_a_single_value_wins() {
    for &(flag, value, set) in SINGLE_VALUES {
        assert_sets(&[&format!("{flag}=other"), flag, value], set);
        assert_sets(&[flag, "other", &format!("{flag}={value}")], set);
    }
}

#[test]
fn the_values_of_a_list_add_up_over_its_occurrences() {
    for &(flag, values, set) in LISTS {
        let (first, second) = values.split_once(',').unwrap();
        assert_sets(&[flag, first, &format!("{flag}={second}")], set);
    }
}

#[test]
fn an_empty_item_of_a_list_is_skipped() {
    for &(flag, values, set) in LISTS {
        let spaced = values.replace(',', ",,");
        assert_sets(&[&format!("{flag}=,{spaced},")], set);
        assert_sets(&[&format!("{flag}=")], |_| {});
    }
}

/// kotlinc takes the next word as the value whatever it starts with, so that
/// word switches nothing on.
#[test]
fn a_value_may_start_with_a_dash() {
    assert_sets(&["-module-name", "-nowarn", "-progressive"], |o| {
        o.module_name = Some("-nowarn".into());
        o.language_features = progressive();
    });
    assert_sets(&["-opt-in", "-Wextra"], |o| {
        o.opt_in = vec!["-Wextra".into()];
    });
    assert_sets(&["-Xexplicit-api", "-progressive"], |_| {});
}

/// An argument that no option here reads still has a value of its own, which
/// may even be `--`.
#[test]
fn the_value_of_an_argument_that_is_not_read_sets_nothing() {
    assert_sets(&["-d", "-nowarn"], |_| {});
    assert_sets(&["-Xmodule-path", "-module-name", "m"], |_| {});
    assert_sets(&["-cp", "--", "-nowarn"], |o| o.nowarn = true);
}

#[test]
fn an_argument_without_its_value_sets_nothing() {
    for &(flag, ..) in SINGLE_VALUES.iter().chain(LISTS) {
        assert_sets(&[flag], |_| {});
    }
}

#[test]
fn an_unknown_argument_and_a_source_path_set_nothing() {
    let args = [
        "-Xno-such-flag=1",
        "-no-such",
        "src/A.kt",
        "@args",
        "-d",
        "out",
    ];
    assert_eq!(read(&args), KotlincOptions::default());
    assert_eq!(parse(&args).raw_args, args);
}

/// kotlinc reads every word after `--` as a source path.
#[test]
fn a_double_dash_ends_the_arguments() {
    let args = ["-nowarn", "--", "-progressive", "-module-name=m"];
    assert_sets(&args, |o| o.nowarn = true);
    assert_eq!(parse(&args).raw_args, args);
}

#[test]
fn a_switch_takes_true_or_false_and_keeps_the_last() {
    type SwitchCase = (&'static str, fn(&mut KotlincOptions));
    const SWITCHES: &[SwitchCase] = &[
        ("-progressive", |o| o.language_features = progressive()),
        ("-nowarn", |o| o.nowarn = true),
        ("-Wextra", |o| o.extra_warnings = true),
        ("-Xuse-fir-experimental-checkers", |o| {
            o.experimental_checkers = true;
        }),
    ];
    for &(flag, set) in SWITCHES {
        let (on, off) = (format!("{flag}=true"), format!("{flag}=false"));
        assert_sets(&[flag], set);
        assert_sets(&[&off, &on], set);
        assert_sets(&[flag, &off], |_| {});
        // The word after a switch is no value of it.
        assert_sets(&[flag, "false"], set);
        assert_sets(&[&format!("{flag}s")], |_| {});
        assert_sets(&[&format!("{flag}=garbage")], |_| {});
        assert_sets(&[flag, &format!("{flag}=garbage")], set);
    }
}

/// kotlinc prints no warning under `-nowarn`, wherever it stands, so the
/// switches that add warnings add none.
#[test]
fn nowarn_silences_the_switches_that_add_warnings() {
    for args in [
        ["-nowarn", "-Wextra", "-Xuse-fir-experimental-checkers"],
        ["-Wextra", "-Xuse-fir-experimental-checkers", "-nowarn"],
    ] {
        assert_sets(&args, |o| o.nowarn = true);
    }
    assert!(parse(&["-nowarn", "-Wextra", "-nowarn=false"]).extra_warnings);
}

#[test]
fn a_version_kotlin_never_had_is_none() {
    for version in ["", "2", "9.9.9.9", "two", "-2.1"] {
        let options = parse(&[
            &format!("-language-version={version}"),
            &format!("-api-version={version}"),
        ]);
        assert_eq!(options.language_version, None, "{version}");
        assert_eq!(options.api_version, None, "{version}");
    }
}

/// kotlinc takes Java 8 with or without `1.`, and no `1.` from 9 on.
#[test]
fn a_jdk_release_has_a_legacy_form_up_to_8() {
    let release = |value: &str| parse(&["-Xjdk-release", value]).jdk_release;
    assert_eq!(release("1.8"), Some(8));
    assert_eq!(release("8"), Some(8));
    assert_eq!(release("9"), Some(9));
    assert_eq!(release("26"), Some(26));
    for rejected in ["1.9", "1.11", "", "x", "17.0", "300"] {
        assert_eq!(release(rejected), None, "{rejected}");
    }
}

/// An unknown mode fails kotlinc, and doesn't replace a known one here.
#[test]
fn an_explicit_api_mode_is_one_of_kotlincs_three() {
    for mode in ["strict", "warning", "disable"] {
        assert_eq!(
            parse(&["-Xexplicit-api", mode]).explicit_api.as_deref(),
            Some(mode)
        );
    }
    for other in ["", "Strict", "warn"] {
        let unknown = format!("-Xexplicit-api={other}");
        assert_eq!(parse(&[&unknown]).explicit_api, None, "`{other}`");
    }
}

#[test]
fn context_parameters_follow_the_opt_in_and_the_feature_switch() {
    let opted_in = |args: &[&str]| {
        parse(args)
            .language_features
            .explicitly_enabled("ContextParameters")
    };
    for on in [
        &["-Xcontext-parameters"][..],
        &["-XXLanguage:+ContextParameters"],
        &["-XXLanguage", "+ContextParameters"],
        &["-Xcontext-parameters=false", "-Xcontext-parameters"],
    ] {
        assert!(opted_in(on), "{on:?}");
    }
    for off in [
        &["-XXLanguage:+ContextReceivers"][..],
        &["-Xcontext-parameters=true"],
        &["-Xcontext-parameters=false"],
        &["-XXLanguage:+ContextParameters=true"],
        &["-XXLanguage", "+ContextParameters=true"],
        &["-Xcontext-parameters", "-XXLanguage", "-ContextParameters"],
        // The word is the module's name.
        &["-module-name", "-Xcontext-parameters"],
        &["-Xcontext-parameters", "-XXLanguage:-ContextParameters"],
        // On by default at this version, which is no opt-in.
        &["-language-version", "2.4"],
    ] {
        assert!(!opted_in(off), "{off:?}");
    }
}

#[test]
fn the_feature_switches_reach_the_language_features() {
    let features = parse(&["-Xwhen-guards", "-XXLanguage:-NestedTypeAliases"]).language_features;
    assert!(features.enabled("WhenGuards", KotlinVersion::V2_0));
    assert!(!features.enabled("NestedTypeAliases", KotlinVersion::LATEST));
    assert!(!features.enabled("ContextParameters", KotlinVersion::V2_0));
}

/// Progressive mode turns on the versioned bug fixes, which a switch that
/// names one outranks.
#[test]
fn progressive_mode_reaches_the_language_features_as_it_stands_at_the_end() {
    const FIX: &str = "ProhibitNothingAsCatchParameter";
    let enabled = |args: &[&str]| {
        parse(args)
            .language_features
            .enabled(FIX, KotlinVersion::V2_0)
    };
    for on in [
        &["-progressive"][..],
        &["-progressive=true"],
        &["-progressive=false", "-progressive"],
    ] {
        assert!(enabled(on), "{on:?}");
    }
    let off = format!("-XXLanguage:-{FIX}");
    for args in [
        &[][..],
        &["-progressive", "-progressive=false"],
        &["-api-version", "-progressive"],
        &[&off, "-progressive"],
        &["--", "-progressive"],
    ] {
        assert!(!enabled(args), "{args:?}");
    }
}

/// A plugin's options keep their order and repetitions under its id, and the
/// value of one may hold further `=` and `:`.
#[test]
fn a_plugin_collects_its_options_under_its_id() {
    let options = parse(&[
        "-Xplugin=p.jar",
        "-P",
        "plugin:p.jar:k=v=w",
        "-P=plugin:other:path=C:\\x:y",
        "-P",
        "plugin:p.jar:k=v=w,plugin:p.jar:k=u",
    ]);
    assert_eq!(
        options.plugins,
        [
            plugin("p.jar", &["k=v=w", "k=v=w", "k=u"]),
            plugin("other", &["path=C:\\x:y"]),
        ]
    );
}

#[test]
fn a_plugin_option_without_the_prefix_or_an_id_is_ignored() {
    for argument in ["id:k=v", "plugin:", "plugin:k=v", "plugins:id:k=v", "w"] {
        assert_eq!(parse(&["-P", argument]).plugins, [], "`{argument}`");
    }
    // Only the item at fault is lost.
    assert_eq!(
        parse(&["-P", "plugin:id:k=v,w"]).plugins,
        [plugin("id", &["k=v"])]
    );
    // `-P` takes no value in its own word.
    assert_eq!(parse(&["-Pplugin:id:k=v"]).plugins, []);
}

#[test]
fn activating_a_plugin_adds_it_once_and_keeps_its_options() {
    let mut options = parse(&["-P", "plugin:known:k=v"]);
    options.activate_plugin("known");
    options.activate_plugin("new");
    options.activate_plugin("new");
    assert_eq!(
        options.plugins,
        [plugin("known", &["k=v"]), plugin("new", &[])]
    );
}

#[test]
fn plugin_annotations_come_from_the_plugin_with_the_exact_id() {
    const ASSIGNMENT: &str = "org.jetbrains.kotlin.assignment";
    const SAM: &str = "org.jetbrains.kotlin.samWithReceiver";
    let annotations = |argument: &str| {
        let options = parse(&["-P", argument]);
        let collect = |found: &mut dyn Iterator<Item = &str>| -> Vec<String> {
            found.map(str::to_owned).collect()
        };
        (
            collect(&mut options.assignment_annotations()),
            collect(&mut options.sam_with_receiver_annotations()),
        )
    };
    let named = |names: &[&str]| names.iter().map(|&n| n.to_owned()).collect::<Vec<_>>();
    assert_eq!(
        annotations(&format!(
            "plugin:{ASSIGNMENT}:annotation=a.A,plugin:{ASSIGNMENT}:annotation=b.B"
        )),
        (named(&["a.A", "b.B"]), vec![])
    );
    assert_eq!(
        annotations(&format!("plugin:{SAM}:annotation=a.R")),
        (vec![], named(&["a.R"]))
    );
    for argument in [
        format!("plugin:{SAM}:annotation="),
        format!("plugin:{SAM}:annotations=a.R"),
        format!("plugin:{SAM}:preset=gradle"),
        format!("plugin:{SAM}x:annotation=a.R"),
        "plugin:sam-with-receiver:annotation=a.R".to_owned(),
        "plugin:org.example.samWithReceiver:annotation=a.R".to_owned(),
    ] {
        assert_eq!(annotations(&argument), (vec![], vec![]), "`{argument}`");
    }
}

/// The three arguments about Java's nullability annotations reach the
/// settings, each for its own kind of annotation.
#[test]
fn the_nullability_arguments_decide_the_java_settings() {
    use JavaAnnotationReportLevel::{Ignore, Strict, Warn};

    let level = |args: &[&str], name: &str, kind: JavaAnnotationKind| {
        parse(args)
            .java_nullability_settings(KotlinVersion::V2_4)
            .report_level_for(name, kind, None)
    };
    let jsr305 = |args: &[&str]| {
        level(
            args,
            "javax.annotation.ParametersAreNonnullByDefault",
            JavaAnnotationKind::Jsr305Qualifier,
        )
    };
    assert_eq!(jsr305(&["-Xjsr305=strict"]), Strict);
    assert_eq!(jsr305(&["-Xjsr305=ignore"]), Ignore);
    assert_eq!(
        level(
            &["-Xjsr305=ignore", "-Xjsr305=@a.Custom:strict"],
            "a.Custom",
            JavaAnnotationKind::Jsr305Qualifier,
        ),
        Strict
    );
    // An annotation under migration warns where the build asks for that.
    let migrating = |args: &[&str]| {
        parse(args)
            .java_nullability_settings(KotlinVersion::V2_4)
            .report_level_for(
                "a.Migrating",
                JavaAnnotationKind::Jsr305Qualifier,
                Some(Ignore),
            )
    };
    let warning = ["-Xjsr305=strict,under-migration:warn"];
    assert_eq!(migrating(&warning), Warn);
    assert_eq!(migrating(&["-Xjsr305=under-migration:strict"]), Strict);
    assert_eq!(jsr305(&warning), Strict);
    let direct =
        |args: &[&str], name: &str| level(args, name, JavaAnnotationKind::DirectNullability);
    let jspecify = "org.jspecify.annotations.Nullable";
    assert_eq!(direct(&["-Xjspecify-annotations=warn"], jspecify), Warn);
    assert_eq!(direct(&["-Xjspecify-annotations=ignore"], jspecify), Ignore);
    let other = "javax.annotation.Nonnull";
    let ignored = ["-Xnullability-annotations=@javax.annotation:ignore"];
    assert_eq!(direct(&ignored, other), Ignore);
    // Each argument leaves the annotations of the others alone.
    assert_eq!(jsr305(&["-Xjspecify-annotations=ignore"]), jsr305(&[]));
    assert_eq!(jsr305(&ignored), jsr305(&[]));
    assert_eq!(direct(&ignored, jspecify), direct(&[], jspecify));
}

#[test]
fn friend_paths_are_paths_as_written() {
    assert_eq!(
        parse(&["-Xfriend-paths=/abs/lib.jar,../out"]).friend_paths,
        [PathBuf::from("/abs/lib.jar"), PathBuf::from("../out")]
    );
}

/// The compiler's own version is a fact of the build that no argument states.
#[test]
fn no_argument_states_the_compiler_version() {
    let args = ["-language-version=2.4", "-api-version=2.4", "-version"];
    assert_eq!(parse(&args).compiler_version, None);
}
