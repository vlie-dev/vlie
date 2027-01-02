// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public compiler option parser and filesystem probe contract tests.

use vlie_test_support as _;

use std::path::{Path, PathBuf};

use smol_str::SmolStr;
use vlie_compiler_options::{HiddenOptions, JavacOptions, Profile, is_java_name};
use vlie_core::JavaVersion;
use vlie_test_mocks::MockPathProbe;

fn parse(args: &[&str]) -> JavacOptions {
    JavacOptions::parse(&args.iter().map(|a| (*a).to_string()).collect::<Vec<_>>())
}

#[test]
fn hidden_options_read_as_javac_reads_them() {
    let options = parse(&[
        "-XDforcePreview",
        "-XDfind=all,-diamond",
        "-XDuseBeforeDeclarationWarning",
        "-XDrawDiagnostics",
        "Unknown.Package",
    ]);
    let hidden = &options.hidden;
    assert!(hidden.force_preview);
    assert!(hidden.finds("local") && hidden.finds("lambda"));
    assert!(!hidden.finds("diamond"));
    assert!(hidden.enables("-XDfind=method"));
    assert!(!hidden.enables("-XDfind=diamond"));
    assert!(hidden.enables("-XDuseBeforeDeclarationWarning"));
    assert!(!hidden.enables("-XDwarnOnAccessToMembers"));
    assert!(!parse(&["-Xlint:all"]).hidden.enables("-XDfind=local"));
}

/// `javac` accepts any `-XD` name. One it reads nowhere, such as
/// `allowStaticInterfaceMethods`, sets nothing and is no wrong value.
#[test]
fn a_hidden_option_javac_does_not_read_is_accepted() {
    let options = parse(&["-XDallowStaticInterfaceMethods", "-XDnoSuchName=1"]);
    assert_eq!(options.hidden, HiddenOptions::default());
    assert_eq!(options.rejected, []);
    assert_eq!(options.class_names, [] as [SmolStr; 0]);
}

#[test]
fn separate_and_inline_values_read_alike() {
    let separate = parse(&["--add-modules", "a,b", "--module-path", "x.jar"]);
    let inline = parse(&["--add-modules=a,b", "--module-path=x.jar"]);
    assert_eq!(separate, inline);
    assert_eq!(separate.add_modules, ["a", "b"]);
    assert_eq!(separate.module_path, [PathBuf::from("x.jar")]);
    assert_eq!(
        parse(&["-p", "x.jar"]).module_path,
        [PathBuf::from("x.jar")]
    );
}

#[test]
fn add_options_accumulate_and_limit_modules_keeps_the_last() {
    let options = parse(&[
        "--add-modules",
        "a",
        "--add-modules=ALL-MODULE-PATH",
        "--limit-modules",
        "java.base",
        "--limit-modules=java.sql,java.xml",
        "--add-reads",
        "m=ALL-UNNAMED",
        "--add-exports",
        "m/p=ALL-UNNAMED,n",
        "--add-exports=m/q=n",
        "--enable-preview",
    ]);
    assert_eq!(options.add_modules, ["a", "ALL-MODULE-PATH"]);
    assert_eq!(
        options.limit_modules,
        Some(vec![SmolStr::new("java.sql"), SmolStr::new("java.xml")])
    );
    assert_eq!(
        options.add_reads,
        [(SmolStr::new("m"), vec![SmolStr::new("ALL-UNNAMED")])]
    );
    assert!(options.exports_to_unnamed("m", "p"));
    assert!(!options.exports_to_unnamed("m", "q"));
    assert!(options.enable_preview);
}

#[test]
fn encoding_werror_and_the_boot_class_path_are_read() {
    let options = parse(&["-encoding", "Cp1252", "-Werror", "-Xbootclasspath:"]);
    assert_eq!(options.encoding.as_deref(), Some("Cp1252"));
    assert!(options.werror);
    assert_eq!(options.boot_class_path, Some(Vec::new()));
    let options = parse(&["--boot-class-path=a.jar", "-Xbootclasspath/a:b.jar"]);
    assert_eq!(options.boot_class_path, Some(vec![PathBuf::from("a.jar")]));
    assert_eq!(
        parse(&["-bootclasspath", ""]).boot_class_path,
        Some(Vec::new())
    );
    assert!(parse(&["-nowarn"]).nowarn);
    assert!(!parse(&["-Werror"]).nowarn);
}

/// ADR-0675: a doclint group is on in Vlie where javac's
/// `Messages.Options.isEnabled` enables it at every access level.
#[test]
fn doclint_options_enable_a_group_at_every_access_level() {
    let on = |args: &[&str], group: &str| parse(args).doclint.enables_everywhere(group);
    assert!(!on(&[], "syntax"));
    assert!(on(&["-Xdoclint"], "syntax"));
    assert!(on(&["-Xdoclint"], "missing"));
    assert!(on(&["-Xdoclint:all"], "missing"));
    assert!(on(&["-Xdoclint:syntax"], "syntax"));
    assert!(!on(&["-Xdoclint:syntax"], "missing"));
    // elasticsearch's build.
    assert!(on(&["-Xdoclint:all", "-Xdoclint:-missing"], "syntax"));
    assert!(!on(&["-Xdoclint:all", "-Xdoclint:-missing"], "missing"));
    assert!(!on(&["-Xdoclint:all,-missing"], "missing"));
    // A narrower access level leaves private declarations unchecked.
    assert!(!on(&["-Xdoclint:all/protected"], "syntax"));
    assert!(on(&["-Xdoclint:all/private"], "syntax"));
    assert!(!on(&["-Xdoclint:none"], "syntax"));
    assert!(on(&["-Xdoclint", "-Xdoclint:none"], "syntax"));
}

#[test]
fn a_module_source_path_javac_rejects_takes_no_effect() {
    let options = parse(&["--module-source-path=abc*def"]);
    assert_eq!(options.module_source_path, None);
    assert_eq!(
        options.rejected,
        [(
            SmolStr::new("--module-source-path"),
            "illegal use of * in abc*def".to_string()
        )]
    );
    for accepted in ["src/*/java", "src/*", "{a,b}/*/src", "m=x/y", "src"] {
        let options = parse(&["--module-source-path", accepted]);
        assert_eq!(options.module_source_path.as_deref(), Some(accepted));
        assert!(options.rejected.is_empty(), "{accepted}");
    }
    for rejected in ["*/src", "a/*/b/*", "a/*x", "{a,b/*", "a}/*"] {
        assert!(
            !parse(&["--module-source-path", rejected])
                .rejected
                .is_empty(),
            "{rejected}"
        );
    }
}

#[test]
fn processing_and_module_options_are_read() {
    let options = parse(&[
        "-processor",
        "a.P,b.Q",
        "-proc:only",
        "-Afoo=1",
        "-Abar",
        "-Xplugin:Name arg",
        "--processor-module-path",
        "mods",
        "-processorpath",
        "x.jar",
        "-m",
        "m1,m2",
        "--add-opens",
        "a/b=c",
        "-source",
        "1.5",
        "-target",
        "1.5",
    ]);
    assert_eq!(
        options.processors,
        Some(vec![SmolStr::new("a.P"), SmolStr::new("b.Q")])
    );
    assert_eq!(options.proc.as_deref(), Some("only"));
    assert_eq!(options.processor_options, ["foo", "bar"]);
    assert_eq!(options.plugins[0].name, "Name");
    assert_eq!(options.plugins[0].args, ["arg"]);
    assert_eq!(options.processor_path, Some(vec![PathBuf::from("x.jar")]));
    assert!(options.processor_module_path);
    assert_eq!(
        parse(&["-processorpath", ""]).processor_path,
        Some(Vec::new())
    );
    assert_eq!(
        options.modules_to_compile,
        Some(vec![SmolStr::new("m1"), SmolStr::new("m2")])
    );
    assert!(options.add_opens);
    assert_eq!(options.source.as_deref(), Some("1.5"));
    assert_eq!(options.target.as_deref(), Some("1.5"));
}

#[test]
fn the_system_modules_option_is_read() {
    assert_eq!(parse(&["--system", "none"]).system.as_deref(), Some("none"));
    assert_eq!(
        parse(&["--system=/opt/jdk17"]).system.as_deref(),
        Some("/opt/jdk17")
    );
    assert_eq!(parse(&["-source", "17"]).system, None);
}

#[test]
fn patch_modules_accumulate_and_place_the_files_under_their_paths() {
    let probe = MockPathProbe::new();
    let options = parse(&[
        "--patch-module",
        "java.base=a:b",
        "--patch-module=m=/abs/c",
        "--module-source-path",
        "src",
    ]);
    assert_eq!(
        options.patch_modules,
        [
            (
                SmolStr::new("java.base"),
                vec![PathBuf::from("a"), PathBuf::from("b")]
            ),
            (SmolStr::new("m"), vec![PathBuf::from("/abs/c")]),
        ]
    );
    assert_eq!(options.module_source_path.as_deref(), Some("src"));
    let base = Path::new("/work");
    assert_eq!(
        options.patched_module_with(Path::new("/work/b/java/lang/Object.java"), base, &probe),
        Some(&SmolStr::new("java.base"))
    );
    assert_eq!(
        options.patched_module_with(Path::new("/abs/c/p/C.java"), base, &probe),
        Some(&SmolStr::new("m"))
    );
    assert_eq!(
        options.patched_module_with(Path::new("/work/ab/X.java"), base, &probe),
        None
    );
}

#[test]
fn profile_keeps_a_name_javac_knows() {
    assert_eq!(
        parse(&["-profile", "compact2"]).profile,
        Some(Profile::Compact2)
    );
    assert_eq!(parse(&["-profile", "full"]).profile, None);
    assert_eq!(Profile::Compact1.value(), 1);
}

#[test]
fn the_source_path_is_read_in_each_form() {
    let dirs = Some(vec![PathBuf::from("a"), PathBuf::from("b")]);
    let list = std::env::join_paths(["a", "b"])
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert_eq!(parse(&["-sourcepath", &list]).source_path, dirs);
    assert_eq!(parse(&["--source-path", &list]).source_path, dirs);
    assert_eq!(parse(&[&format!("--source-path={list}")]).source_path, dirs);
    assert_eq!(parse(&["-sourcepath", ""]).source_path, Some(Vec::new()));
    assert_eq!(parse(&["-classpath", "a"]).source_path, None);
}

/// REQ-6960: a class path element javac doesn't find is reported, as
/// javac's `-Xlint:path` example `-classpath DoesNotExist` shows.
#[test]
fn a_missing_class_path_element_is_found() {
    let probe = MockPathProbe::new();
    probe.add_existing("/virtual/lib");
    let root = Path::new("/virtual");
    for option in ["-classpath", "-cp", "--class-path"] {
        let mut options = parse(&[option, "lib:DoesNotExist"]);
        options.find_missing_path_elements_with(root, &probe);
        assert_eq!(
            options.missing_path_elements,
            [PathBuf::from("DoesNotExist")],
            "{option}"
        );
    }
}

#[test]
fn compact_method_diagnostics_follow_xdiags_and_raw_diagnostics() {
    assert!(parse(&[]).compact_method_diags());
    assert!(!parse(&["-Xdiags:verbose"]).compact_method_diags());
    assert!(!parse(&["-XDrawDiagnostics"]).compact_method_diags());
    assert!(parse(&["-XDrawDiagnostics", "-Xdiags:compact"]).compact_method_diags());
    assert!(parse(&["-Xdiags:verbose", "-Xdiags:compact"]).compact_method_diags());
    assert!(!parse(&["-Xdiags:compact", "-Xdiags:verbose"]).compact_method_diags());
    assert_eq!(parse(&["-Xdiags:other"]).diags, None);
}

#[test]
fn options_it_does_not_read_are_skipped_with_their_values() {
    let options = parse(&["-Xlint:all", "-encoding", "UTF-8", "--add-modules", "a"]);
    assert_eq!(options.add_modules, ["a"]);
}

/// javac's `SOURCEFILE` option takes a word that is a name, or a module
/// and a name, as a class name; an option's own value never is one.
#[test]
fn a_name_operand_is_a_class_name_and_an_options_value_is_not() {
    let options = parse(&[
        "-d",
        "out",
        "--release=17",
        "-cp",
        "lib",
        "UnknownClass",
        "m/p.C",
        "A.java",
        "class",
        "a-b",
    ]);
    assert_eq!(options.class_names, ["UnknownClass", "m/p.C"]);
    assert!(!options.requests_processing());
    assert!(parse(&["-Xprint"]).requests_processing());
    assert!(parse(&["-AunknownOption=1"]).requests_processing());
}

/// REQ-1289: the lint categories a compilation enables are the ones
/// javac's root `Lint` builds from its options, release and preview
/// setting (`Lint.initializeRootIfNeeded`).
#[test]
fn lint_categories_follow_javacs_root_lint() {
    let at = |args: &[&str], category: &str, release: u8, preview: bool| {
        parse(args)
            .lint
            .enables(category, JavaVersion(release), preview)
    };
    // Defaults: `dep-ann` from 9, `strictfp` from 17, `preview` only
    // while preview is off, and nothing off the default list.
    assert!(!at(&[], "dep-ann", 8, false));
    assert!(at(&[], "dep-ann", 9, false));
    assert!(!at(&[], "strictfp", 16, false));
    assert!(at(&[], "strictfp", 17, false));
    assert!(at(&[], "preview", 25, false));
    assert!(!at(&[], "preview", 25, true));
    assert!(!at(&[], "unchecked", 25, false));
    // A named category is on at any release, and `-Xlint:-x` turns a
    // default one off.
    assert!(at(&["-Xlint:dep-ann"], "dep-ann", 8, false));
    assert!(at(&["-Xlint:unchecked,rawtypes"], "rawtypes", 25, false));
    assert!(!at(&["-Xlint:-removal"], "removal", 25, false));
    // `-Xlint` and `-Xlint:all` turn every category on, less the ones
    // only `-Xlint:-x` names; naming a category wins over removing it.
    assert!(at(&["-Xlint"], "serial", 8, false));
    assert!(!at(&["-Xlint:all", "-Xlint:-serial"], "serial", 25, false));
    assert!(at(&["-Xlint:-serial,serial"], "serial", 25, false));
    // `-Xlint:none` turns every default off but keeps a named one, and
    // `-Xlint:all` wins over it.
    assert!(!at(&["-Xlint:none"], "removal", 25, false));
    assert!(at(&["-Xlint:none", "-Xlint:removal"], "removal", 25, false));
    assert!(at(&["-Xlint:none", "-Xlint:all"], "removal", 25, false));
    // An alias names its category.
    assert!(!at(&["-Xlint:-synchronization"], "identity", 25, false));
    // `options` is on unless `-Xlint:none` or `-Xlint:-options` says it
    // is off, even where it is also named (`Options.isLintDisabled`).
    assert!(at(&[], "options", 8, false));
    assert!(!at(&["-Xlint:-options"], "options", 8, false));
    assert!(!at(&["-Xlint:none", "-Xlint:options"], "options", 8, false));
}

#[test]
fn output_dir_reads_last_dash_d_and_is_none_without_it() {
    assert_eq!(parse(&["-Xlint:all"]).output_dir, None);
    assert_eq!(parse(&["-d", "out"]).output_dir, Some(PathBuf::from("out")));
    assert_eq!(
        parse(&["-d", "first", "-d", "second"]).output_dir,
        Some(PathBuf::from("second"))
    );
    assert_eq!(parse(&["-d", ""]).output_dir, Some(PathBuf::new()));
}

#[test]
fn resolve_paths_resolves_relative_entries_against_base() {
    let probe = MockPathProbe::new();
    let base = Path::new("/workspace/app");
    let abs = PathBuf::from("/abs/lib.jar");
    let pp = std::env::join_paths([Path::new("lib/lombok.jar"), abs.as_path()])
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let mut options = parse(&[
        "-processorpath",
        &pp,
        "--module-path",
        "mods/dep.jar",
        "--patch-module",
        "java.base=libs/stub.jar",
    ]);
    options.find_missing_path_elements_with(base, &probe);
    assert_eq!(
        options.missing_path_elements,
        [
            PathBuf::from("mods/dep.jar"),
            PathBuf::from("libs/stub.jar"),
            PathBuf::from("lib/lombok.jar"),
            abs.clone(),
        ]
    );
    options.resolve_paths(base);
    assert_eq!(
        options.processor_path,
        Some(vec![base.join("lib/lombok.jar"), abs])
    );
    assert_eq!(options.module_path, [base.join("mods/dep.jar")]);
    assert_eq!(
        options.patch_modules,
        [(SmolStr::new("java.base"), vec![base.join("libs/stub.jar")])]
    );
}

#[test]
fn deprecation_and_warnunchecked_enable_their_lint_categories() {
    let dep = parse(&["-Xlint:none", "-deprecation"]);
    assert!(dep.lint.enables("deprecation", JavaVersion(25), false));
    assert!(!dep.lint.enables("unchecked", JavaVersion(25), false));

    let unchk = parse(&["-Xlint:none", "-warnunchecked"]);
    assert!(unchk.lint.enables("unchecked", JavaVersion(25), false));
    assert!(!unchk.lint.enables("deprecation", JavaVersion(25), false));
}

#[test]
fn large_valid_and_deep_module_source_paths_validate_without_expanding() {
    // 4,097 ordinary separator-delimited directories are compiler-valid.
    let sep = if cfg!(windows) { ";" } else { ":" };
    let many_dirs = (0..4097)
        .map(|i| format!("dir{i}/*/src"))
        .collect::<Vec<_>>()
        .join(sep);
    let parsed = parse(&["--module-source-path", &many_dirs]);
    assert_eq!(
        parsed.module_source_path.as_deref(),
        Some(many_dirs.as_str())
    );
    assert!(parsed.rejected.is_empty());

    // Valid Cartesian product (2^40 combinations) validates in O(N) without OOM.
    let huge_valid = format!("{}/*/src", "{a,b}".repeat(40));
    let parsed = parse(&["--module-source-path", &huge_valid]);
    assert_eq!(
        parsed.module_source_path.as_deref(),
        Some(huge_valid.as_str())
    );
    assert!(parsed.rejected.is_empty());

    // Illegal `*` inside a huge Cartesian product is still rejected with javac's message.
    let huge_illegal = format!("{}*x", "{a,b}".repeat(40));
    let parsed = parse(&["--module-source-path", &huge_illegal]);
    assert!(parsed.module_source_path.is_none());
    assert_eq!(parsed.rejected.len(), 1);
    assert!(
        parsed.rejected[0].1.starts_with("illegal use of * in "),
        "{:?}",
        parsed.rejected
    );

    // Deeply nested braces validate iteratively without stack overflow.
    let nested = format!("{}a{}/*/src", "{".repeat(500), "}".repeat(500));
    let parsed = parse(&["--module-source-path", &nested]);
    assert!(parsed.rejected.is_empty());
    assert_eq!(parsed.module_source_path.as_deref(), Some(nested.as_str()));

    // Nested violation inside a later alternative reports that witness.
    let nested_bad = parse(&["--module-source-path", "x/{ok,{ok2,a*b}}"]);
    assert_eq!(
        nested_bad.rejected,
        [(
            SmolStr::new("--module-source-path"),
            "illegal use of * in x/a*b".to_string()
        )]
    );

    // Empty-branch boundary interactions around `*`.
    for valid in [
        "{a/,b/}{,c/}*",
        "src/{*,foo}",
        "a/{,b}/*/c",
        "src/{a,{b,c}}/*/java",
    ] {
        let parsed = parse(&["--module-source-path", valid]);
        assert!(parsed.rejected.is_empty(), "{valid}: {:?}", parsed.rejected);
    }
    for invalid in [
        "a{,/}*",
        "{,a/}*",
        "a/{,b}*",
        "a/{*,b}*",
        "{a/,b/}*{/c,d}",
        "{a/,b}*/c",
    ] {
        let parsed = parse(&["--module-source-path", invalid]);
        assert!(parsed.module_source_path.is_none(), "{invalid}");
        assert!(
            parsed
                .rejected
                .first()
                .is_some_and(|(_, r)| r.starts_with("illegal use of * in ")),
            "{invalid}: {:?}",
            parsed.rejected
        );
    }
}

#[test]
fn is_java_name_validates_identifiers_and_keywords() {
    assert!(is_java_name("Foo"));
    assert!(is_java_name("com.example._Inner$1"));
    assert!(!is_java_name(""));
    assert!(!is_java_name("123Bad"));
    assert!(!is_java_name("com..Foo"));
    assert!(!is_java_name("com.class.Foo"));
    assert!(!is_java_name("_"));
    assert!(!is_java_name("true"));
    assert!(!is_java_name("false"));
    assert!(!is_java_name("null"));
}

#[test]
fn malformed_and_trailing_options_do_not_panic() {
    let probe = MockPathProbe::new();
    // Trailing options without values terminate cleanly.
    let trailing = parse(&["-d"]);
    assert_eq!(trailing.output_dir, None);
    let trailing_exports = parse(&["--add-exports"]);
    assert!(trailing_exports.add_exports.is_empty());

    // Malformed structured options are ignored without panicking.
    let malformed = parse(&[
        "--add-exports=no_slash_or_eq",
        "--add-reads=missing_eq",
        "--patch-module==empty_module",
        "-Xplugin:",
        "-A",
    ]);
    assert!(malformed.add_exports.is_empty());
    assert!(malformed.add_reads.is_empty());
    assert!(malformed.patch_modules.is_empty());
    assert!(malformed.plugins.is_empty());
    assert!(malformed.processor_options.is_empty());

    // Profile names and values round-trip.
    for (profile, name, value) in [
        (Profile::Compact1, "compact1", 1),
        (Profile::Compact2, "compact2", 2),
        (Profile::Compact3, "compact3", 3),
    ] {
        assert_eq!(Profile::from_name(name), Some(profile));
        assert_eq!(profile.name(), name);
        assert_eq!(profile.value(), value);
    }

    // Named target exports check.
    let exports = parse(&["--add-exports=java.base/sun.misc=my.mod"]);
    assert!(exports.exports_to("java.base", "sun.misc", "my.mod"));
    assert!(!exports.exports_to("java.base", "sun.misc", "other.mod"));

    // Duplicate missing classpath elements are reported once per option.
    let dup_cp = std::env::join_paths(["missing.jar", "missing.jar"])
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let mut dup = parse(&["-cp", &dup_cp]);
    dup.find_missing_path_elements_with(Path::new("/virtual"), &probe);
    assert_eq!(dup.missing_path_elements, [PathBuf::from("missing.jar")]);
}

#[test]
fn a_modular_maven_compilation_infers_its_module_path() {
    let archives = [
        "library-1.0.jar",
        "plain-classes",
        "module-classes",
        "declared.jar",
    ]
    .map(PathBuf::from);
    let declared =
        |path: &Path| path == Path::new("module-classes") || path == Path::new("declared.jar");
    let inherited = parse(&["--release", "17"]);
    let own = parse(&["--release", "21"]);
    for (own_options, release) in [(None, &inherited), (Some(own.clone()), &own)] {
        let options = inherited
            .for_build_compilation(own_options, Some("maven"), true, &archives, declared)
            .unwrap();
        assert_eq!(
            options.module_path,
            [
                archives[0].clone(),
                archives[2].clone(),
                archives[3].clone()
            ]
        );
        let mut expected = release.clone();
        expected.module_path = options.module_path.clone();
        assert_eq!(options, expected);
    }
    let explicit = parse(&["--module-path", "explicit.jar"]);
    assert!(
        explicit
            .for_build_compilation(None, Some("maven"), true, &archives, declared)
            .is_none()
    );
    assert_eq!(
        inherited.for_build_compilation(
            Some(explicit.clone()),
            Some("maven"),
            true,
            &archives,
            declared
        ),
        Some(explicit.clone())
    );
    assert_eq!(
        explicit
            .for_build_compilation(Some(own.clone()), Some("maven"), true, &archives, declared)
            .unwrap()
            .module_path,
        [
            archives[0].clone(),
            archives[2].clone(),
            archives[3].clone()
        ]
    );
    assert!(
        inherited
            .for_build_compilation(None, Some("maven"), false, &archives, declared)
            .is_none()
    );
    assert!(
        inherited
            .for_build_compilation(None, Some("maven"), true, &archives[1..2], declared)
            .is_none()
    );
    assert_eq!(
        inherited.for_build_compilation(
            Some(own.clone()),
            Some("maven"),
            false,
            &archives,
            declared
        ),
        Some(own)
    );
    let gradle = inherited
        .for_build_compilation(None, Some("gradle"), true, &archives, declared)
        .unwrap();
    assert_eq!(
        gradle.module_path,
        [archives[2].clone(), archives[3].clone()]
    );
    assert!(
        inherited
            .for_build_compilation(None, Some("bazel"), true, &archives, declared)
            .is_none()
    );
}
