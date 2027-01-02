// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use std::collections::BTreeMap;
use std::sync::Arc;
use vlie_analysis_compilation::compilation::{
    compilation_diagnostics, options_module, werror_diagnostic,
};
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_salsa::JavacOptions;

fn options(args: &[&str]) -> JavacOptions {
    JavacOptions::parse(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
}

/// A compilation with neither options of its own nor its module's compiles
/// with the default ones, whose run reads the level of its files and
/// reports for no module, though another compilation of the module has
/// options.
#[test]
fn the_default_options_have_the_level_of_the_files_they_compile() {
    let mut db = vlie_test_mocks::TestDb::new();
    let [main, test] = ["/w/m/main/A.java", "/w/m/test/B.java"].map(|path| {
        db.add_file_at(path, "class A {}", vlie_core::Language::Java)
            .1
    });
    db.seal_workspace();
    let module = SmolStr::new("m");
    let id = |name: &str| vlie_salsa::CompilationId {
        module: module.clone(),
        name: name.into(),
    };
    let assignments = vlie_salsa::ModuleAssignments::new(
        db.db(),
        BTreeMap::from([(main, module.clone()), (test, module.clone())]),
        BTreeMap::new(),
    );
    db.db_mut().set_module_assignments(assignments);
    let compilations = vlie_salsa::FileCompilations::new(
        db.db(),
        BTreeMap::from([(main, id("main")), (test, id("test"))]),
        BTreeMap::from([
            (id("main"), vlie_salsa::Compilation::default()),
            (id("test"), vlie_salsa::Compilation::default()),
        ]),
    );
    db.db_mut().set_file_compilations(compilations);
    let level = |java| vlie_core::TargetVersions {
        java: vlie_core::JavaVersion(java),
        ..vlie_core::TargetVersions::default()
    };
    let versions = vlie_salsa::LanguageVersions::new(
        db.db(),
        BTreeMap::from([(main, level(17)), (test, level(8))]),
        vlie_core::TargetVersions::default(),
    );
    db.db_mut().set_language_versions(versions);
    let options = vlie_salsa::CompilerOptions::new(
        db.db(),
        BTreeMap::new(),
        BTreeMap::from([(id("main"), Arc::default())]),
        Arc::default(),
        BTreeMap::new(),
        Arc::default(),
    );
    db.db_mut().set_compiler_options(options);
    assert_eq!(options_module(db.db(), main), Some(module));
    assert_eq!(options_module(db.db(), test), None);
    let obsolete: Vec<_> = compilation_diagnostics(db.db())
        .iter()
        .filter(|found| found.diagnostic.kind == DiagnosticKind::ObsoleteSourceLevel)
        .map(|found| found.module.clone())
        .collect();
    assert_eq!(obsolete, [None]);
}

#[test]
fn werror_needs_a_javac_warning_and_no_error() {
    let werror = options(&["-Werror"]);
    let raw = (DiagnosticKind::UnsupportedEncoding, Severity::Warning);
    assert!(werror_diagnostic(&werror, [raw]).is_some());
    assert!(werror_diagnostic(&werror, [raw, (raw.0, Severity::Error)]).is_none());
    assert!(werror_diagnostic(&werror, []).is_none());
    assert!(werror_diagnostic(&options(&[]), [raw]).is_none());
}

/// A class file of interface `Test` at version `major.0` whose one
/// method `test()V` has the flags `method_flags`.
fn interface_class(major: u16, method_flags: u16) -> Vec<u8> {
    named_interface_class("Test", major, method_flags)
}

/// [`interface_class`] for an interface named `name`.
fn named_interface_class(name: &str, major: u16, method_flags: u16) -> Vec<u8> {
    let utf8 = |s: &str| {
        let mut e = vec![1];
        e.extend((s.len() as u16).to_be_bytes());
        e.extend(s.as_bytes());
        e
    };
    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0];
    out.extend(major.to_be_bytes());
    out.extend(7u16.to_be_bytes());
    for entry in [
        utf8(name),
        vec![7, 0, 1],
        utf8("java/lang/Object"),
        vec![7, 0, 3],
        utf8("test"),
        utf8("()V"),
    ] {
        out.extend(entry);
    }
    out.extend(0x0601u16.to_be_bytes());
    out.extend([0, 2, 0, 4, 0, 0, 0, 0, 0, 1]);
    out.extend(method_flags.to_be_bytes());
    out.extend([0, 5, 0, 6, 0, 0, 0, 0]);
    out
}

/// ADR-0605: a class file a processor generated is a root of javac's
/// next round, so one javac can't read is `cant.access` for the
/// compilation; one it reads is nothing.
/// The `cant.access` arguments a compilation compiled with `args`
/// reports for the generated class file `bytes`.
fn generated_class_reports(bytes: &[u8], args: &[&str]) -> Vec<Vec<SmolStr>> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Test.class"), bytes).unwrap();
    let (mut db, _) = vlie_test_mocks::TestDb::single_java("class Use {}\n");
    db.seal_workspace();
    let hash = *vlie_core::ContentHash::of_bytes(bytes).as_bytes();
    let generated = vlie_salsa::GeneratedClassFile {
        module: None,
        name: SmolStr::new("Test"),
        root: vlie_salsa::JarEntry::new(dir.path().to_path_buf(), hash),
        class_path: SmolStr::new("Test.class"),
    };
    let input =
        vlie_salsa::ExternalDiagnostics::new(db.db_mut(), Arc::default(), vec![generated].into());
    db.db_mut().set_external_diagnostics(input);
    let compiler = vlie_salsa::CompilerOptions::new(
        db.db_mut(),
        Default::default(),
        Default::default(),
        Arc::new(options(args)),
        Default::default(),
        Arc::default(),
    );
    db.db_mut().set_compiler_options(compiler);
    compilation_diagnostics(db.db())
        .iter()
        .filter(|d| d.diagnostic.kind == DiagnosticKind::GeneratedClassFileUnreadable)
        .map(|d| d.diagnostic.args.to_vec())
        .collect()
}

/// From source level 22 javac rejects a generated class file holding a
/// string that isn't modified UTF-8, as it rejects any class file
/// (`ClassReader.readName`); below it reads it, with a warning.
#[test]
fn a_generated_class_file_with_bad_utf8_is_rejected_from_source_22() {
    let mut bytes = interface_class(52, 0x0001);
    let at = bytes
        .windows(4)
        .position(|w| w == b"test")
        .expect("the method name");
    bytes[at + 2] = 0xFF;
    assert_eq!(
        generated_class_reports(&bytes, &["--source", "22"]),
        [vec![
            SmolStr::new("Test"),
            SmolStr::new("bad UTF-8 byte sequence")
        ]]
    );
    assert!(generated_class_reports(&bytes, &["--source", "21"]).is_empty());
}

#[test]
fn a_generated_class_file_javac_cant_read_is_reported_for_its_compilation() {
    let reported = |bytes: Vec<u8>| generated_class_reports(&bytes, &[]);
    assert_eq!(
        reported(interface_class(51, 0x0001)),
        [vec![
            SmolStr::new("Test"),
            SmolStr::new("default method found in version 51.0 classfile")
        ]]
    );
    assert!(reported(interface_class(52, 0x0001)).is_empty());
    let mut truncated = interface_class(52, 0x0001);
    truncated.truncate(8);
    assert_eq!(
        reported(truncated),
        [vec![
            SmolStr::new("Test"),
            SmolStr::new("class file too small")
        ]]
    );
}

/// A class directory whose processor service entry names `provider`,
/// an interface and so no processor, with that interface's class file.
fn service_directory(root: &std::path::Path, provider: &str) -> vlie_salsa::JarEntry {
    let dir = root.join(provider);
    let services = dir.join("META-INF/services");
    std::fs::create_dir_all(&services).unwrap();
    std::fs::write(
        services.join("javax.annotation.processing.Processor"),
        format!("{provider}\n"),
    )
    .unwrap();
    let bytes = named_interface_class(provider, 52, 0x0001);
    std::fs::write(dir.join(format!("{provider}.class")), &bytes).unwrap();
    let hash =
        *vlie_core::ContentHash::of_bytes(&[provider.as_bytes(), &bytes].concat()).as_bytes();
    vlie_salsa::JarEntry::new(dir, hash)
}

/// ADR-0615, ADR-0622: each compilation's processing checks read its
/// own options, and a processor path replaces the class path as where
/// javac's `initProcessorLoader` finds processors. `main` compiles with
/// the module's options and finds the class path's provider; `test`'s
/// own options name a processor path, whose provider it finds in place
/// of the class path's. The module reports both, once each.
#[test]
fn each_compilation_discovers_processors_with_its_own_options() {
    use vlie_salsa::CompilationId;
    let root = tempfile::tempdir().unwrap();
    let on_class_path = service_directory(root.path(), "OnClassPath");
    let on_processor_path = service_directory(root.path(), "OnProcessorPath");
    let reports = |test_args: Option<Vec<String>>| {
        let mut db = vlie_test_mocks::TestDb::new();
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![on_class_path.clone()]);
        let classpath = vlie_salsa::ClasspathInput::new(db.db_mut(), jars);
        db.db_mut().set_classpath(classpath);
        let (_, main_file) = db.add_java("class A {}");
        let (_, test_file) = db.add_java("class ATest {}");
        db.seal_workspace();
        let module = SmolStr::new(":m");
        let id = |name: &str| CompilationId {
            module: module.clone(),
            name: name.into(),
        };
        let compilation = vlie_salsa::Compilation {
            archives: Some(Arc::from(vec![on_class_path.path.clone()])),
            depends_on: Vec::new(),
            platform: None,
            patches: Default::default(),
            ..Default::default()
        };
        let by_file = BTreeMap::from([(main_file, id("main")), (test_file, id("test"))]);
        let compilations =
            BTreeMap::from([(id("main"), compilation.clone()), (id("test"), compilation)]);
        let input = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
        db.db_mut().set_file_compilations(input);
        let assignments = vlie_salsa::ModuleAssignments::new(
            db.db(),
            BTreeMap::from([(main_file, module.clone()), (test_file, module.clone())]),
            BTreeMap::new(),
        );
        db.db_mut().set_module_assignments(assignments);
        let by_module = BTreeMap::from([(module.clone(), Arc::new(options(&["-proc:full"])))]);
        let by_compilation: BTreeMap<_, _> = test_args
            .into_iter()
            .map(|args| (id("test"), Arc::new(JavacOptions::parse(&args))))
            .collect();
        let compiler = vlie_salsa::CompilerOptions::new(
            db.db_mut(),
            by_module,
            by_compilation,
            Arc::new(options(&[])),
            Default::default(),
            Arc::from(vec![on_processor_path.clone()]),
        );
        db.db_mut().set_compiler_options(compiler);
        let mut found: Vec<(Option<SmolStr>, SmolStr)> = compilation_diagnostics(db.db())
            .iter()
            .filter(|d| d.diagnostic.kind == DiagnosticKind::ProcessorBadConfigFile)
            .map(|d| (d.module.clone(), d.diagnostic.args[0].clone()))
            .collect();
        found.sort();
        found
    };
    let processor_path = on_processor_path.path.display().to_string();
    let test_args = vec![
        "-proc:full".to_string(),
        "-processorpath".to_string(),
        processor_path,
    ];
    let m = Some(SmolStr::new(":m"));
    assert_eq!(
        reports(Some(test_args)),
        [
            (m.clone(), SmolStr::new("OnClassPath")),
            (m.clone(), SmolStr::new("OnProcessorPath")),
        ]
    );
    // With the module's options alone, both compilations read the
    // class path, and the module reports its provider once.
    assert_eq!(reports(None), [(m, SmolStr::new("OnClassPath"))]);
    // A processor path naming an entry no archive was read from leaves
    // `test`'s discovery unknown.
    let missing = vec![
        "-proc:full".to_string(),
        "-processorpath".to_string(),
        root.path().join("missing.jar").display().to_string(),
    ];
    assert_eq!(
        reports(Some(missing)),
        [(Some(SmolStr::new(":m")), SmolStr::new("OnClassPath"))]
    );
}

#[test]
fn test_compilation_without_module_info_allows_all_module_path() {
    let mut db = vlie_test_mocks::TestDb::new();
    let (_, main_file) = db.add_file_at(
        "/w/m/src/main/java/module-info.java",
        "module m {}",
        vlie_salsa::Language::Java,
    );
    let (_, test_file) = db.add_file_at(
        "/w/m/src/test/java/MTest.java",
        "class MTest {}",
        vlie_salsa::Language::Java,
    );
    db.seal_workspace();

    let module = SmolStr::new(":m");
    let id = |name: &str| vlie_salsa::CompilationId {
        module: module.clone(),
        name: SmolStr::new(name),
    };
    let compilation = vlie_salsa::Compilation {
        archives: None,
        depends_on: Vec::new(),
        platform: None,
        patches: Arc::default(),
        ..Default::default()
    };
    let by_file = BTreeMap::from([(main_file, id("main")), (test_file, id("test"))]);
    let compilations =
        BTreeMap::from([(id("main"), compilation.clone()), (id("test"), compilation)]);
    let input = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
    db.db_mut().set_file_compilations(input);
    let assignments = vlie_salsa::ModuleAssignments::new(
        db.db(),
        BTreeMap::from([(main_file, module.clone()), (test_file, module.clone())]),
        BTreeMap::new(),
    );
    db.db_mut().set_module_assignments(assignments);

    // `main` compiles `module-info.java` without ALL-MODULE-PATH; `test`
    // compiles the unnamed module with `--add-modules ALL-MODULE-PATH`.
    let by_compilation = BTreeMap::from([
        (id("main"), Arc::new(options(&[]))),
        (
            id("test"),
            Arc::new(options(&["--add-modules", "ALL-MODULE-PATH"])),
        ),
    ]);
    let compiler = vlie_salsa::CompilerOptions::new(
        db.db_mut(),
        BTreeMap::new(),
        by_compilation,
        Arc::new(options(&[])),
        Default::default(),
        Arc::default(),
    );
    db.db_mut().set_compiler_options(compiler);

    let j33022: Vec<_> = compilation_diagnostics(db.db())
        .iter()
        .filter(|d| d.diagnostic.kind == DiagnosticKind::AllModulePathInvalid)
        .cloned()
        .collect();
    assert!(
        j33022.is_empty(),
        "test compilation has no module-info.java and must allow ALL-MODULE-PATH, got {j33022:?}"
    );
}

#[test]
fn compiler_minimum_follows_the_compiling_jdk() {
    for (compiler, minimum) in [(8, 3), (9, 6), (11, 6), (12, 7), (19, 7), (20, 8), (25, 8)] {
        for level in [minimum - 1, minimum] {
            let value = format!("1.{level}");
            let reported = removed_levels(
                Some(compiler),
                level,
                &["-source", &value, "-target", &value],
            );
            let expected = if level < minimum {
                vec![("J33013", minimum), ("J33014", minimum)]
            } else {
                Vec::new()
            };
            assert_eq!(reported, expected, "JDK {compiler}, level {level}");
        }
    }
    assert!(removed_levels(Some(8), 5, &["-source", "1.5", "-target", "1.5"]).is_empty());
}

/// A message names the minimum of the compilation's own javac, not
/// javac 25's, so a JDK 17 group's reads 7.
#[test]
fn removed_level_messages_name_the_compilations_minimum() {
    let messages: Vec<String> =
        removed_diagnostics(Some(17), 6, &["-source", "1.6", "-target", "1.6"])
            .iter()
            .map(|d| d.message().into_owned())
            .collect();
    assert_eq!(
        messages,
        [
            "Source level 1.6 is no longer supported; this compilation's javac compiles \
                 source level 7 or newer. Compile at a newer level.",
            "Target level 1.6 is no longer supported; this compilation's javac compiles \
                 for target 7 or newer. Compile for a newer release.",
        ]
    );
}

#[test]
fn unpinned_build_levels_do_not_override_explicit_source_options() {
    for level in 5..=7 {
        let value = format!("1.{level}");
        let removed = [("J33013", 8), ("J33014", 8)];
        assert!(
            removed_levels(None, level, &["-target", &value]).is_empty(),
            "{level}"
        );
        assert_eq!(
            removed_levels(None, level, &["-source", &value, "-target", &value]),
            removed,
            "{level}"
        );
        assert_eq!(
            removed_levels(Some(25), level, &["-target", &value]),
            removed,
            "{level}"
        );
    }
}

fn removed_levels(compiler: Option<u8>, level: u8, args: &[&str]) -> Vec<(&'static str, u8)> {
    removed_diagnostics(compiler, level, args)
        .iter()
        .map(|d| (d.code(), d.args[1].parse().unwrap()))
        .collect()
}

/// The J33013 and J33014 a module at `level`, compiled with `args` by
/// JDK `compiler`, or unpinned where it's `None`, reports.
fn removed_diagnostics(compiler: Option<u8>, level: u8, args: &[&str]) -> Vec<Diagnostic> {
    let unpinned = compiler.is_none();
    let compiler = compiler.unwrap_or(25);
    let mut db = vlie_test_mocks::TestDb::new();
    let (_, file) = db.add_file_at(
        "/w/m/src/main/java/A.java",
        "class A {}",
        vlie_salsa::Language::Java,
    );
    db.seal_workspace();

    let versions = vlie_core::TargetVersions {
        java: vlie_core::JavaVersion(level),
        java_compiler: vlie_core::JavaVersion(compiler),
        ..Default::default()
    };
    let lv = vlie_salsa::LanguageVersions::new(
        db.db(),
        BTreeMap::from([(file, versions)]),
        vlie_core::TargetVersions::default(),
    );
    db.db_mut().set_language_versions(lv);

    let module = SmolStr::new(":m");
    let assignments = vlie_salsa::ModuleAssignments::new(
        db.db(),
        BTreeMap::from([(file, module.clone())]),
        BTreeMap::new(),
    );
    db.db_mut().set_module_assignments(assignments);

    let by_module = BTreeMap::from([(module.clone(), Arc::new(options(args)))]);
    let compiler = vlie_salsa::CompilerOptions::builder(
        by_module,
        BTreeMap::new(),
        Arc::new(options(&[])),
        Default::default(),
        Arc::default(),
    )
    .unpinned_modules(unpinned.then_some(module).into_iter().collect())
    .new(db.db());
    db.db_mut().set_compiler_options(compiler);
    assert_eq!(
        db.db().language_versions().unwrap().resolve(db.db(), file),
        versions
    );

    compilation_diagnostics(db.db())
        .iter()
        .filter(|d| {
            matches!(
                d.diagnostic.kind,
                DiagnosticKind::OptionRemovedSource | DiagnosticKind::OptionRemovedTarget
            )
        })
        .map(|d| d.diagnostic.clone())
        .collect()
}

/// The `--limit-modules` names a build module's compilations at one
/// level don't find, when its compilations compile with one set of
/// options at `main_release` and `test_release`.
fn limit_modules_not_found(main_release: u8, test_release: u8) -> Vec<Vec<SmolStr>> {
    let mut db = vlie_test_mocks::TestDb::new();
    let (_, main_file) = db.add_file_at(
        "/w/m/src/main/java/p/A.java",
        "package p; class A {}",
        vlie_salsa::Language::Java,
    );
    let (_, test_file) = db.add_file_at(
        "/w/m/src/test/java/p/ATest.java",
        "package p; class ATest {}",
        vlie_salsa::Language::Java,
    );
    // The pool holds the runtime image and, as the bootstrap adds it for
    // each release a compilation names, `ct.sym` at both releases.
    let jdk = vlie_binary_archives::jdk_jar_entry()
        .expect("a JDK")
        .clone();
    let ct_sym =
        vlie_library_index::jdk_release_view(&jdk.path, main_release.into()).expect("ct.sym");
    let ct_sym_hash = vlie_binary_archives::archive_version_fingerprint(&ct_sym);
    let views = [main_release, test_release]
        .map(|r| vlie_salsa::JarEntry::at_release(ct_sym.clone(), ct_sym_hash, r.into()));
    let classpath =
        vlie_salsa::ClasspathInput::new(db.db(), Arc::from([vec![jdk], views.to_vec()].concat()));
    db.db_mut().set_classpath(classpath);
    let release = |java: u8| vlie_core::TargetVersions {
        java: vlie_core::JavaVersion(java),
        java_release: true,
        ..Default::default()
    };
    let versions = vlie_salsa::LanguageVersions::new(
        db.db(),
        BTreeMap::from([
            (main_file, release(main_release)),
            (test_file, release(test_release)),
        ]),
        vlie_core::TargetVersions::default(),
    );
    db.db_mut().set_language_versions(versions);
    db.seal_workspace();

    let module = SmolStr::new(":m");
    let id = |name: &str| vlie_salsa::CompilationId {
        module: module.clone(),
        name: SmolStr::new(name),
    };
    let compilation = vlie_salsa::Compilation {
        archives: None,
        depends_on: Vec::new(),
        platform: None,
        patches: Arc::default(),
        ..vlie_salsa::Compilation::default()
    };
    let by_file = BTreeMap::from([(main_file, id("main")), (test_file, id("test"))]);
    let compilations =
        BTreeMap::from([(id("main"), compilation.clone()), (id("test"), compilation)]);
    let input = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
    db.db_mut().set_file_compilations(input);
    let by_module = BTreeMap::from([(
        module,
        Arc::new(options(&["--limit-modules", "java.xml.bind"])),
    )]);
    let compiler = vlie_salsa::CompilerOptions::new(
        db.db_mut(),
        by_module,
        BTreeMap::new(),
        Arc::new(options(&[])),
        Default::default(),
        Arc::default(),
    );
    db.db_mut().set_compiler_options(compiler);
    compilation_diagnostics(db.db())
        .iter()
        .filter(|d| d.diagnostic.kind == DiagnosticKind::ModuleForOptionNotFound)
        .map(|d| d.diagnostic.args.to_vec())
        .collect()
}

/// REQ-6924, REQ-6956: two compilations of one build module that share
/// their options but compile at releases 10 and 17 read the JDK's
/// modules of their own release. `java.xml.bind` is a system module at
/// release 10 and none at 17, so the release-17 compilation reports
/// `--limit-modules java.xml.bind` as not found, whichever compilation
/// comes first.
#[test]
fn each_release_of_one_option_set_reads_its_own_jdk_modules() {
    let Some(image) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    if vlie_library_index::jdk_release_view(&image.path, 10).is_none()
        || vlie_library_index::jdk_release_view(&image.path, 17).is_none()
    {
        vlie_test_support::lacks("ct.sym serving releases 10 and 17", false);
        return;
    }
    let not_found = [vec![
        SmolStr::new("--limit-modules"),
        SmolStr::new("java.xml.bind"),
    ]];
    assert_eq!(limit_modules_not_found(10, 17), not_found);
    assert_eq!(limit_modules_not_found(17, 10), not_found);
    assert!(limit_modules_not_found(10, 10).is_empty());
}
