// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public compiler option parser and filesystem probe contract tests.
//!
//! The forms of each javac option, and which occurrence of one counts, as
//! javac's own option table reads them.

use vlie_test_support as _;

use std::path::{Path, PathBuf};

use smol_str::SmolStr;
use vlie_compiler_options::{
    AddExports, DiagsForm, DoclintOptions, HiddenOptions, JavacOptions, JavacPlugin, LintOptions,
    Profile,
};
use vlie_core::JavaVersion;
use vlie_test_mocks::MockPathProbe;

fn parse(args: &[&str]) -> JavacOptions {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    JavacOptions::parse(&args)
}

fn path_list(entries: &[&str]) -> String {
    std::env::join_paths(entries)
        .unwrap()
        .into_string()
        .unwrap()
}

fn paths(entries: &[&str]) -> Vec<PathBuf> {
    entries.iter().map(PathBuf::from).collect()
}

fn names(names: &[&str]) -> Vec<SmolStr> {
    names.iter().map(|&name| name.into()).collect()
}

fn exports(module: &str, package: &str, targets: &[&str]) -> AddExports {
    AddExports {
        module: module.into(),
        package: package.into(),
        targets: names(targets),
    }
}

type Set = fn(&mut JavacOptions);

/// Every option that keeps its last value: its spellings, a value, and what
/// the value sets.
const LAST_WINS: &[(&[&str], &str, Set)] = &[
    (&["-d"], "out", |o| o.output_dir = Some("out".into())),
    (&["-encoding"], "Cp1252", |o| {
        o.encoding = Some("Cp1252".into());
    }),
    (&["-p", "--module-path"], "mods", |o| {
        o.module_path = paths(&["mods"]);
    }),
    (&["--limit-modules"], "java.sql,java.xml", |o| {
        o.limit_modules = Some(names(&["java.sql", "java.xml"]));
    }),
    (&["-bootclasspath", "--boot-class-path"], "rt.jar", |o| {
        o.boot_class_path = Some(paths(&["rt.jar"]));
    }),
    (&["-cp", "-classpath", "--class-path"], "lib", |o| {
        o.class_path = Some(paths(&["lib"]));
    }),
    (&["-sourcepath", "--source-path"], "src", |o| {
        o.source_path = Some(paths(&["src"]));
    }),
    (&["--module-source-path"], "src/*/java", |o| {
        o.module_source_path = Some("src/*/java".into());
    }),
    (&["--system"], "none", |o| o.system = Some("none".into())),
    (&["-profile"], "compact3", |o| {
        o.profile = Some(Profile::Compact3);
    }),
    (&["-m", "--module"], "m1,m2", |o| {
        o.modules_to_compile = Some(names(&["m1", "m2"]));
    }),
    (&["-source", "--source"], "1.8", |o| {
        o.source = Some("1.8".into());
    }),
    (&["-target", "--target"], "17", |o| {
        o.target = Some("17".into());
    }),
    (&["-processorpath", "--processor-path"], "ap.jar", |o| {
        o.processor_path = Some(paths(&["ap.jar"]));
    }),
    (&["-processor"], "a.P,b.Q", |o| {
        o.processors = Some(names(&["a.P", "b.Q"]));
    }),
];

/// Every option whose occurrences add up, with what one sets.
const ADDS_UP: &[(&str, &str, Set)] = &[
    ("--add-modules", "a,ALL-SYSTEM", |o| {
        o.add_modules.extend(names(&["a", "ALL-SYSTEM"]));
    }),
    ("--add-reads", "m=n,ALL-UNNAMED", |o| {
        o.add_reads.push(("m".into(), names(&["n", "ALL-UNNAMED"])));
    }),
    ("--add-exports", "m/p.q=n,ALL-UNNAMED", |o| {
        o.add_exports
            .push(exports("m", "p.q", &["n", "ALL-UNNAMED"]));
    }),
    ("--patch-module", "m=dir", |o| {
        o.patch_modules.push(("m".into(), paths(&["dir"])));
    }),
];

/// Every option without a value that sets one thing.
const FLAGS: &[(&str, Set)] = &[
    ("--enable-preview", |o| o.enable_preview = true),
    ("-Werror", |o| o.werror = true),
    ("-nowarn", |o| o.nowarn = true),
    ("-Xprint", |o| o.xprint = true),
    ("-Xlint", |o| o.lint.all = true),
    ("-Xdoclint", |o| o.doclint.bare = true),
    ("-deprecation", |o| o.lint.enabled = names(&["deprecation"])),
    ("-warnunchecked", |o| o.lint.enabled = names(&["unchecked"])),
];

#[track_caller]
fn assert_sets(args: &[&str], sets: &[Set]) {
    let mut expected = JavacOptions::default();
    for set in sets {
        set(&mut expected);
    }
    assert_eq!(parse(args), expected, "{args:?}");
}

#[test]
fn a_value_follows_as_the_next_word_or_after_a_long_option_s_equals_sign() {
    let last_wins = LAST_WINS
        .iter()
        .flat_map(|&(spellings, value, set)| spellings.iter().map(move |&s| (s, value, set)));
    for (option, value, set) in last_wins.chain(ADDS_UP.iter().copied()) {
        assert_sets(&[option, value], &[set]);
        let inline = format!("{option}={value}");
        if option.starts_with("--") {
            assert_sets(&[&inline], &[set]);
        } else {
            // javac refuses `=` after a short option.
            assert_sets(&[&inline], &[]);
        }
        // The value isn't read as an operand or an option of its own.
        assert_sets(
            &["-Werror", option, value, "-nowarn"],
            &[set, |o| o.werror = true, |o| o.nowarn = true],
        );
    }
}

#[test]
fn an_option_without_its_value_ends_the_arguments() {
    let options = LAST_WINS
        .iter()
        .flat_map(|(spellings, ..)| spellings.iter().copied())
        .chain(ADDS_UP.iter().map(|&(option, ..)| option))
        .chain(["--add-opens", "--processor-module-path", "--release"]);
    for option in options {
        assert_sets(&["-Werror", option], &[|o| o.werror = true]);
    }
}

#[test]
fn the_last_occurrence_of_a_single_value_counts_across_spellings() {
    for &(spellings, value, set) in LAST_WINS {
        for first in spellings {
            for last in spellings {
                assert_sets(&[first, "m=other", last, value], &[set]);
            }
        }
    }
}

#[test]
fn the_occurrences_of_an_option_that_lists_add_up_in_order() {
    for &(option, value, set) in ADDS_UP {
        assert_sets(&[option, value, &format!("{option}={value}")], &[set, set]);
    }
}

#[test]
fn a_flag_is_its_exact_word() {
    for &(flag, set) in FLAGS {
        assert_sets(&[flag], &[set]);
        for other in [
            format!("{flag}x"),
            format!("{flag}=true"),
            flag.to_uppercase(),
        ] {
            assert_sets(&[&other], &[]);
        }
    }
    assert_sets(&["--add-opens", "a/b=c"], &[|o| o.add_opens = true]);
    assert_sets(&["--add-opens=a/b=c"], &[|o| o.add_opens = true]);
    for module_path in [
        &["--processor-module-path", "mods"][..],
        &["--processor-module-path=mods"],
    ] {
        assert_sets(module_path, &[|o| o.processor_module_path = true]);
    }
}

#[test]
fn an_option_it_does_not_read_is_skipped_with_its_value() {
    for args in [
        &["--release", "17"][..],
        &["--release=17"],
        &["-s", "generated"],
        &["-h", "Headers"],
        &["--upgrade-module-path", "Mods"],
        &["--module-version=1"],
        &["-Xmaxerrs", "5"],
        &["-g:none"],
        &["-parameters"],
        &["-XDrawDiagnosticsx"],
        &["-J-Xmx1g"],
        &["-no-such-option"],
        &["@argfile"],
        &["-"],
    ] {
        assert_sets(args, &[]);
    }
}

/// A list drops its empty items, and a path option given nothing still names
/// a path that replaces the default.
#[test]
fn an_empty_item_is_dropped_and_an_empty_path_is_a_path() {
    let empty = path_list(&["", "a", "", "b", ""]);
    let options = parse(&[
        "-cp",
        &empty,
        "--add-modules",
        ",a,,b,",
        "-processor",
        ",a.P,",
    ]);
    assert_eq!(options.class_path, Some(paths(&["a", "b"])));
    assert_eq!(options.add_modules, ["a", "b"]);
    assert_eq!(options.processors, Some(names(&["a.P"])));
    for (spellings, get) in [
        (
            &["-cp", "--class-path"][..],
            (|o| o.class_path) as fn(JavacOptions) -> Option<Vec<PathBuf>>,
        ),
        (&["-sourcepath", "--source-path"], |o| o.source_path),
        (&["-processorpath", "--processor-path"], |o| {
            o.processor_path
        }),
        (&["-bootclasspath", "--boot-class-path"], |o| {
            o.boot_class_path
        }),
    ] {
        for spelling in spellings {
            assert_eq!(get(parse(&[spelling, ""])), Some(Vec::new()), "{spelling}");
        }
    }
}

/// `-Xbootclasspath/a:` and `/p:` leave the platform's classes in place.
#[test]
fn only_a_whole_boot_class_path_replaces_the_platform() {
    let list = path_list(&["a.jar", "b.jar"]);
    let inline = format!("-Xbootclasspath:{list}");
    let boot = |args: &[&str]| parse(args).boot_class_path;
    assert_eq!(boot(&[&inline]), Some(paths(&["a.jar", "b.jar"])));
    assert_eq!(boot(&["-Xbootclasspath/a:a.jar"]), None);
    assert_eq!(boot(&["-Xbootclasspath/p:a.jar"]), None);
    assert_eq!(
        boot(&[&inline, "-bootclasspath", "c.jar"]),
        Some(paths(&["c.jar"]))
    );
    assert_eq!(
        boot(&["-bootclasspath", "c.jar", "-Xbootclasspath:"]),
        Some(vec![])
    );
}

/// A value without the `=` or `/` its option needs names nothing. What
/// follows the first `=` is the target, whatever it holds.
#[test]
fn a_structured_value_splits_at_its_first_separator() {
    for value in ["m", "m/p", "m=n"] {
        let inline = format!("--add-exports={value}");
        assert_eq!(parse(&[&inline]).add_exports, [], "{value}");
    }
    assert_eq!(
        parse(&["--add-exports=m/p/q=n"]).add_exports,
        [exports("m", "p/q", &["n"])]
    );
    assert_eq!(parse(&["--add-reads=m"]).add_reads, []);
    for value in ["m", "=dir", ""] {
        let inline = format!("--patch-module={value}");
        assert_eq!(parse(&[&inline]).patch_modules, [], "{value}");
    }
    assert_eq!(
        parse(&["--patch-module=m=a=b"]).patch_modules,
        [(SmolStr::new("m"), paths(&["a=b"]))]
    );
}

/// An export reaches the targets it names and no other module or package.
#[test]
fn an_export_reaches_only_its_targets() {
    let options = parse(&[
        "--add-exports=m/p=n",
        "--add-exports=m/p=k",
        "--add-exports=m/q=ALL-UNNAMED",
    ]);
    assert!(options.exports_to("m", "p", "n") && options.exports_to("m", "p", "k"));
    for (module, package, target) in [
        ("m", "p", "ALL-UNNAMED"),
        ("m", "q", "n"),
        ("n", "p", "n"),
        ("m", "p.q", "n"),
    ] {
        assert!(!options.exports_to(module, package, target));
    }
    assert!(options.exports_to_unnamed("m", "q"));
    assert!(!options.exports_to_unnamed("m", "p"));
}

#[test]
fn a_plugin_s_words_are_its_name_and_arguments() {
    let plugin = |name: &str, args: &[&str]| JavacPlugin {
        name: name.into(),
        args: names(args),
    };
    assert_eq!(
        parse(&[
            "-Xplugin:ErrorProne  -Xep:A:ERROR -Xep:B=c",
            "-Xplugin:Other"
        ])
        .plugins,
        [
            plugin("ErrorProne", &["-Xep:A:ERROR", "-Xep:B=c"]),
            plugin("Other", &[]),
        ]
    );
    for none in ["-Xplugin:", "-Xplugin: ", "-Xplugin", "-Xplugins:P"] {
        assert_eq!(parse(&[none]).plugins, [], "`{none}`");
    }
}

/// javac refuses a processor option whose key is no dot-separated sequence of
/// identifiers; a keyword is an identifier here.
#[test]
fn a_processor_option_has_a_dotted_key() {
    assert_eq!(
        parse(&["-Aa.b.c=1=2", "-Aflag", "-Aclass.new", "-A_x$1=", "-Aflag"]).processor_options,
        ["a.b.c", "flag", "class.new", "_x$1", "flag"]
    );
    for refused in ["-A", "-A=x", "-Aa..b", "-A.a", "-Aa.", "-A1a", "-Aa-b=1"] {
        let options = parse(&[refused]);
        assert_eq!(options.processor_options, [] as [SmolStr; 0], "{refused}");
        assert!(!options.requests_processing(), "{refused}");
    }
}

/// `JavaCompiler.explicitAnnotationProcessingRequested`, plus `-Xprint`.
#[test]
fn processing_is_requested_by_any_option_about_it_but_proc_none() {
    for args in [
        &["-processor", "a.P"][..],
        &["-processorpath", "ap"],
        &["--processor-path="],
        &["--processor-module-path=mods"],
        &["-proc:only"],
        &["-proc:full"],
        &["-proc:none", "-proc:only"],
        &["-Akey"],
        &["-Xprint"],
    ] {
        assert!(parse(args).requests_processing(), "{args:?}");
    }
    for args in [
        &[][..],
        &["-proc:none"],
        &["-proc:only", "-proc:none"],
        &["-cp", "ap.jar"],
        &["a.P"],
    ] {
        assert!(!parse(args).requests_processing(), "{args:?}");
    }
}

/// javac's `SOURCEFILE`: a word that ends in `.java` is a file, and another
/// one is a class when it is a name, with or without a module before its first
/// `/`.
#[test]
fn an_operand_is_a_class_when_it_is_a_name_and_no_java_file() {
    let args = [
        "p.C", "m.n/p.C", "C$1", "Ünï", "C.java", "p/C.java", "a/b/c", "m/", "/C", "p.class",
        "C-1", "",
    ];
    assert_eq!(parse(&args).class_names, ["p.C", "m.n/p.C", "C$1", "Ünï"]);
}

#[test]
fn the_form_of_method_errors_is_the_last_known_one() {
    assert_eq!(parse(&["-Xdiags:compact"]).diags, Some(DiagsForm::Compact));
    assert_eq!(parse(&["-Xdiags:verbose"]).diags, Some(DiagsForm::Verbose));
    assert_eq!(
        parse(&["-Xdiags:compact", "-Xdiags:verbose"]).diags,
        Some(DiagsForm::Verbose)
    );
    for unknown in ["-Xdiags:", "-Xdiags:Compact", "-Xdiags", "-Xdiags=compact"] {
        assert_eq!(parse(&[unknown]).diags, None, "{unknown}");
    }
}

/// `HiddenOptions` holds what the `-XD` words set.
#[test]
fn each_hidden_option_sets_its_own_switch() {
    type HiddenCase = (&'static str, fn(&mut HiddenOptions));
    const HIDDEN: &[HiddenCase] = &[
        ("-XDforcePreview", |h| h.force_preview = true),
        ("-XDuseBeforeDeclarationWarning", |h| {
            h.use_before_declaration_warning = true;
        }),
        ("-XDwarnOnAccessToMembers", |h| {
            h.warn_on_access_to_members = true;
        }),
        ("-XDprocess.packages", |h| h.process_packages = true),
        ("-XDrawDiagnostics", |h| h.raw_diagnostics = true),
        ("-XDfind=lambda", |h| h.find = vec!["lambda".into()]),
    ];
    for &(word, set) in HIDDEN {
        let mut expected = HiddenOptions::default();
        set(&mut expected);
        assert_eq!(parse(&[word]).hidden, expected, "{word}");
        let near_miss = word.replacen("-XD", "-X", 1);
        assert_eq!(parse(&[&near_miss]).hidden, HiddenOptions::default());
    }
}

/// javac stores `-XDfind` under one key, so the last occurrence counts, and
/// one without a value asks for no mode.
#[test]
fn the_last_find_option_names_the_analyzer_modes() {
    let finds = |args: &[&str]| -> Vec<&str> {
        let hidden = parse(args).hidden;
        ["diamond", "lambda", "method", "local"]
            .into_iter()
            .filter(|mode| hidden.finds(mode))
            .collect()
    };
    assert_eq!(finds(&["-XDfind=diamond,lambda"]), ["diamond", "lambda"]);
    assert_eq!(finds(&["-XDfind=diamond", "-XDfind=lambda"]), ["lambda"]);
    assert_eq!(finds(&["-XDfind=all", "-XDfind"]), [] as [&str; 0]);
    assert_eq!(
        finds(&["-XDfind=all,-method"]),
        ["diamond", "lambda", "local"]
    );
    // A mode taken away stays away wherever the value names it.
    assert_eq!(finds(&["-XDfind=-diamond,diamond,local"]), ["local"]);
    assert_eq!(finds(&["-XDfind=,lambda,"]), ["lambda"]);
}

#[test]
fn a_hidden_lint_is_enabled_by_the_option_it_spells() {
    let all = parse(&[
        "-XDfind=local",
        "-XDuseBeforeDeclarationWarning",
        "-XDwarnOnAccessToMembers",
    ])
    .hidden;
    let none = HiddenOptions::default();
    for lint in [
        "-XDfind=local",
        "-XDuseBeforeDeclarationWarning",
        "-XDwarnOnAccessToMembers",
    ] {
        assert!(all.enables(lint) && !none.enables(lint), "{lint}");
    }
    for other in [
        "-XDfind=lambda",
        "-XDfind",
        "-XDrawDiagnostics",
        "find=local",
        "",
    ] {
        assert!(!all.enables(other), "{other}");
    }
}

#[test]
fn a_lint_value_lists_categories_to_add_and_take_away() {
    let lint = |args: &[&str]| parse(args).lint;
    assert_eq!(
        lint(&[
            "-Xlint:cast,-serial,,synchronization",
            "-Xlint:-synchronization,path"
        ]),
        LintOptions {
            all: false,
            none: false,
            enabled: names(&["cast", "identity", "path"]),
            disabled: names(&["serial", "identity"]),
        }
    );
    let whole = |all, none| LintOptions {
        all,
        none,
        ..LintOptions::default()
    };
    assert_eq!(lint(&["-Xlint:all"]), whole(true, false));
    assert_eq!(lint(&["-Xlint:none"]), whole(false, true));
    assert_eq!(lint(&["-Xlint:none,all"]), whole(true, true));
    assert_eq!(lint(&["-Xlint:"]), LintOptions::default());
}

/// What `-Xlint` options say of a category javac has on by default
/// (`removal`), one it has off (`cast`), and the two decided outside `Lint`:
/// `options`, on unless it is off by name or with all the others, and `path`,
/// off unless it is on by name or with all the others.
#[test]
fn lint_options_decide_each_kind_of_category() {
    for (args, removal, cast, options, path) in [
        (&[][..], true, false, true, false),
        (&["-Xlint"], true, true, true, true),
        (&["-Xlint:none"], false, false, false, false),
        (&["-Xlint", "-Xlint:none"], true, true, false, true),
        (&["-Xlint:cast,path"], true, true, true, true),
        (&["-Xlint:none", "-Xlint:cast"], false, true, false, false),
        (&["-Xlint:-removal"], false, false, true, false),
        (
            &["-Xlint", "-Xlint:-removal,-cast,-options,-path"],
            false,
            false,
            false,
            false,
        ),
        (
            &["-Xlint:-cast,-path,-options", "-Xlint:cast,path,options"],
            true,
            true,
            false,
            true,
        ),
    ] {
        let lint = parse(args).lint;
        let on = ["removal", "cast", "options", "path"]
            .map(|category| lint.enables(category, JavaVersion::LATEST, false));
        assert_eq!(on, [removal, cast, options, path], "{args:?}");
    }
}

/// javac puts the two older options in its table as their `-Xlint:` ones, so
/// taking the category away leaves it on.
#[test]
fn an_older_lint_option_outranks_taking_its_category_away() {
    for (older, category) in [
        ("-deprecation", "deprecation"),
        ("-warnunchecked", "unchecked"),
    ] {
        let off = format!("-Xlint:-{category}");
        for args in [[older, &off], [&off, older]] {
            let lint = parse(&args).lint;
            assert!(
                lint.enables(category, JavaVersion::LATEST, false),
                "{args:?}"
            );
        }
        assert!(
            !parse(&[&off])
                .lint
                .enables(category, JavaVersion::LATEST, false)
        );
    }
}

/// Each row is what javac 17 and 25 print for a comment with a `syntax` error
/// and a declaration with a `missing` comment, at every access level.
#[test]
fn doclint_checks_every_declaration_only_where_javac_does() {
    for (args, syntax, missing) in [
        (&[][..], false, false),
        (&["-Xdoclint"], true, true),
        (&["-Xdoclint:all"], true, true),
        (&["-Xdoclint:ALL"], true, true),
        (&["-Xdoclint:none"], false, false),
        (&["-Xdoclint:none", "-Xdoclint:none"], false, false),
        (&["-Xdoclint:none,none"], false, false),
        (&["-Xdoclint:none,-missing"], false, false),
        (&["-Xdoclint:none,all"], true, true),
        (&["-Xdoclint:all", "-Xdoclint:none"], true, true),
        (&["-Xdoclint:all, -missing"], true, false),
        (&["-Xdoclint:-missing"], false, false),
        (&["-Xdoclint", "-Xdoclint:-missing"], true, false),
        (&["-Xdoclint:-missing", "-Xdoclint"], true, false),
        (&["-Xdoclint:missing"], false, true),
        (&["-Xdoclint:reference"], false, false),
        // Some access levels are left out of each of these.
        (&["-Xdoclint:all,-missing/package"], true, false),
        (&["-Xdoclint:all,-missing/private"], true, false),
        (&["-Xdoclint:all/public"], false, false),
        (&["-Xdoclint:missing/private,missing/public"], false, false),
        (&["-Xdoclint:missing/public,missing/private"], false, true),
        (&["-Xdoclint:stats"], false, false),
        (&["-Xdoclint:all,stats"], true, true),
        // javac refuses the access level, and doclint then checks nothing.
        (&["-Xdoclint:all/protectedx"], false, false),
    ] {
        let doclint = parse(args).doclint;
        let on = ["syntax", "missing"].map(|group| doclint.enables_at_all_access_levels(group));
        assert_eq!(on, [syntax, missing], "{args:?}");
    }
}

/// doclint restricted to some packages leaves other declarations unchecked.
#[test]
fn doclint_limited_to_packages_checks_not_every_declaration() {
    let limited = parse(&["-Xdoclint", "-Xdoclint/package:p,-q"]).doclint;
    assert_eq!(
        limited,
        DoclintOptions {
            bare: true,
            custom: vec![],
            packages: vec![SmolStr::new("p,-q")],
        }
    );
    assert!(limited.enables_in_package("syntax", "p"));
    assert!(!limited.enables_in_package("syntax", "p.child"));
    assert!(!limited.enables_in_package("syntax", "q"));
    assert!(!limited.enables_in_package("syntax", ""));
    let other = parse(&["-Xdoclint", "-Xdoclint/packages:p"]).doclint;
    assert!(other.enables_in_package("syntax", "p"));
    assert!(other.enables_in_package("syntax", ""));
    let descendants = parse(&[
        "-Xdoclint:syntax",
        "-Xdoclint/package:p.*",
        "-Xdoclint/package:-p.q",
    ])
    .doclint;
    assert!(!descendants.enables_in_package("syntax", "p"));
    assert!(descendants.enables_in_package("syntax", "p.r"));
    assert!(!descendants.enables_in_package("syntax", "p.q"));
    assert!(!descendants.enables_in_package("missing", "p.r"));
    assert!(!descendants.enables_in_package("syntax", "px.r"));
    let exclusions = parse(&["-Xdoclint", "-Xdoclint/package:-p.*"]).doclint;
    assert!(exclusions.enables_in_package("syntax", "p"));
    assert!(exclusions.enables_in_package("syntax", ""));
    assert!(!exclusions.enables_in_package("syntax", "p.q"));
    let wildcard = parse(&["-Xdoclint", "-Xdoclint/package:*"]).doclint;
    assert!(wildcard.enables_in_package("syntax", ""));
    assert!(wildcard.enables_in_package("syntax", "p.q"));
    let none = parse(&["-Xdoclint", "-Xdoclint/package:-*"]).doclint;
    assert!(!none.enables_in_package("syntax", ""));
    assert!(!none.enables_in_package("syntax", "p.q"));
    for args in [
        [
            "-Xdoclint",
            "-Xdoclint/package:p.*",
            "-Xdoclint/package:-p.q",
        ],
        [
            "-Xdoclint",
            "-Xdoclint/package:-p.q",
            "-Xdoclint/package:p.*",
        ],
    ] {
        let either_order = parse(&args).doclint;
        assert!(!either_order.enables_in_package("syntax", "p.q"));
        assert!(either_order.enables_in_package("syntax", "p.q.r"));
    }
    let exclusion = parse(&["-Xdoclint", "-Xdoclint/package:p.*,-p.q.*"]).doclint;
    assert!(exclusion.enables_in_package("syntax", "p.q"));
    assert!(!exclusion.enables_in_package("syntax", "p.q.r"));
    let empty = parse(&["-Xdoclint", "-Xdoclint/package:,-"]).doclint;
    assert!(empty.enables_in_package("syntax", ""));
    assert!(empty.enables_in_package("syntax", "p.q"));
}

#[test]
fn doclint_package_selectors_follow_javac_dollar_anchors() {
    for (selector, package, expected) in [
        ("p$", "p", true),
        ("p$", "p$", false),
        ("p$$", "p", true),
        ("p$.*", "p$.child", false),
        ("p$.*", "p.child", false),
        ("p.*", "p.child$", true),
        ("p.*", "p.", false),
        ("p.child$", "p.child", true),
        ("p.child$", "p.child$", false),
        ("$", "", true),
        ("$", "$", false),
        ("$p", "p", false),
        ("p.*,-p.child$", "p.child", false),
        ("p.*,-p.child$", "p.child$", true),
    ] {
        let option = format!("-Xdoclint/package:{selector}");
        let doclint = parse(&["-Xdoclint:syntax", &option]).doclint;
        assert_eq!(
            doclint.enables_in_package("syntax", package),
            expected,
            "{selector:?}: {package:?}"
        );
    }
}

#[test]
fn a_profile_javac_does_not_know_is_none() {
    for (name, profile) in [
        ("compact1", Some(Profile::Compact1)),
        ("compact4", None),
        ("Compact1", None),
        ("", None),
    ] {
        assert_eq!(parse(&["-profile", name]).profile, profile, "`{name}`");
    }
    // An unknown name fails javac and leaves no earlier profile.
    assert_eq!(
        parse(&["-profile", "compact1", "-profile", "x"]).profile,
        None
    );
}

/// Every path option is searched, each in javac's order and each missing
/// element once per option.
#[test]
fn a_missing_element_is_reported_once_for_each_option_that_names_it() {
    let probe = MockPathProbe::new();
    probe.add_existing("/w/here");
    probe.add_existing("/abs/here");
    let list = |own: &str| path_list(&["here", own, own, "gone", "/abs/here"]);
    let mut options = parse(&[
        "--boot-class-path",
        &list("boot"),
        "-sourcepath",
        &list("source"),
        "-processorpath",
        &list("processor"),
        "-cp",
        &list("class"),
        "--patch-module",
        &format!("m={}", list("patch")),
        "-p",
        &list("module"),
        "--module-source-path",
        "never/*/read",
    ]);
    options.find_missing_path_elements_with(Path::new("/w"), &probe);
    assert_eq!(
        options.missing_path_elements,
        paths(&[
            "module",
            "gone",
            "patch",
            "gone",
            "class",
            "gone",
            "processor",
            "gone",
            "source",
            "gone",
            "boot",
            "gone",
        ])
    );
    // A second search replaces what the first found.
    for path in ["gone", "module", "patch", "class", "processor", "source"] {
        probe.add_existing(format!("/w/{path}"));
    }
    options.find_missing_path_elements_with(Path::new("/w"), &probe);
    assert_eq!(options.missing_path_elements, paths(&["boot"]));
}

/// javac compares a patched file with the directory as given and with its
/// real path, and the first option that holds the file names its module.
#[test]
fn a_patched_file_is_found_through_a_link() {
    let probe = MockPathProbe::new();
    probe.add_canonical("/w/link", "/real/dir");
    let options = parse(&[
        "--patch-module=a=link",
        "--patch-module=b=link",
        "--patch-module=c=/x",
    ]);
    let module = |file: &str| {
        options
            .patched_module_with(Path::new(file), Path::new("/w"), &probe)
            .map(SmolStr::as_str)
    };
    assert_eq!(module("/w/link/p/C.java"), Some("a"));
    assert_eq!(module("/real/dir/p/C.java"), Some("a"));
    assert_eq!(module("/x/C.java"), Some("c"));
    assert_eq!(module("/real/directory/C.java"), None);
    assert_eq!(module("/w/C.java"), None);
}

/// Only the three paths whose files the analysis opens are resolved.
#[test]
fn resolving_leaves_the_paths_it_does_not_name_as_written() {
    let mut options = parse(&[
        "-cp",
        "lib",
        "-sourcepath",
        "src",
        "-d",
        "out",
        "-p",
        "mods",
    ]);
    options.resolve_paths(Path::new("/w"));
    assert_eq!(options.module_path, paths(&["/w/mods"]));
    assert_eq!(options.class_path, Some(paths(&["lib"])));
    assert_eq!(options.source_path, Some(paths(&["src"])));
    assert_eq!(options.output_dir, Some("out".into()));
    assert_eq!(options.processor_path, None);
}
