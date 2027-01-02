// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use vlie_core::{ContentHash, FileId, Language, TargetVersions};
use vlie_diagnostics::{Category, Severity};
use vlie_salsa::{
    ClassOutputDirectory, ClasspathCompleteness, CompilationId, CompilerOptions, DefaultBuild,
    DiagnosticsConfig, ExtensionConfigFile, FileCompilations, JarEntry, LanguageVersions,
    ModuleAssignments, ModulePlacement, ModulePlacements, Persisted, PersistedReader,
    SharedArtifacts, SharedContent, SourceFile, SourcePaths, compact_profile_of,
    is_source_path_file, is_test_source,
};
use vlie_test_mocks::MemoryPersistedReader;

use crate::support::NoArtifacts;

#[salsa::tracked(returns(copy))]
fn path_for_trace_only(db: &dyn vlie_salsa::Db, file: SourceFile) -> usize {
    let _path = file.trace_path(db);
    file.content(db).len()
}

#[test]
fn tracing_path_does_not_add_a_query_dependency() {
    use salsa::Setter as _;
    let logs = Arc::new(parking_lot::Mutex::new(Some(Vec::new())));
    let mut db = vlie_test_mocks::TestDb::with_logs(Arc::clone(&logs));
    let (file, _) = db.add_file_at("A.java", "class A {}", Language::Java);
    let length = path_for_trace_only(db.db(), file);
    assert_eq!(file.trace_path(db.db()), "A.java");
    file.set_path(db.db_mut()).to("Moved.java".into());
    assert_eq!(file.trace_path(db.db()), "Moved.java");
    *logs.lock() = Some(Vec::new());
    assert_eq!(path_for_trace_only(db.db(), file), length);
    assert!(logs.lock().as_ref().unwrap().is_empty());
}

/// A file reads the source path of its compilation, which is its own,
/// else its build module's. The default belongs to what no build module
/// owns, so a build module given no source path has none, also when a
/// default exists.
#[test]
fn a_compilation_of_no_build_module_reads_the_default_source_path() {
    let mut db = vlie_test_mocks::TestDb::new();
    let compilation = |module: &str| CompilationId {
        module: module.into(),
        name: "main".into(),
    };
    let cases = [
        ("Own.java", ":own", Some("own")),
        ("Absent.java", ":absent", None),
        ("Module.java", ":module", Some("module")),
        ("Bare.java", ":bare", None),
        ("Unowned.java", ":unowned", Some("default")),
    ]
    .map(|(name, module, expected)| {
        let (_, file) = db.add_file_at(name, "", Language::Java);
        (file, module, expected)
    });
    let (_, loose) = db.add_file_at("Loose.java", "", Language::Java);
    let entries = |name: &str| vec![SmolStr::new(name)];

    let assigned = cases
        .iter()
        .filter(|(_, module, _)| *module != ":unowned")
        .map(|&(file, module, _)| (file, module.into()))
        .collect();
    let assignments = ModuleAssignments::new(
        db.db(),
        assigned,
        BTreeMap::from([(":dependent".into(), Vec::new())]),
    );
    db.db_mut().set_module_assignments(assignments);
    let compilations = FileCompilations::new(
        db.db(),
        cases
            .iter()
            .map(|&(file, module, _)| (file, compilation(module)))
            .collect(),
        BTreeMap::new(),
    );
    db.db_mut().set_file_compilations(compilations);
    let modules = [":own", ":absent", ":module"];
    let paths = SourcePaths::builder(
        modules.map(|m| (m.into(), entries("module"))).into(),
        Some(entries("default")),
        BTreeSet::new(),
    )
    .by_compilation(BTreeMap::from([
        (compilation(":own"), Some(entries("own"))),
        (compilation(":absent"), None),
    ]))
    .new(db.db());

    let db = db.db();
    for (file, module, expected) in cases {
        let expected = expected.map(entries);
        assert_eq!(paths.entries_of(db, file), expected, "{module}");
        assert_eq!(
            paths.entries_of_compilation(db, &compilation(module)),
            expected.as_deref(),
            "{module}"
        );
    }
    assert_eq!(paths.entries_of(db, loose), Some(entries("default")));
    assert_eq!(
        paths.entries_of_compilation(db, &compilation(":dependent")),
        None
    );
}

#[test]
fn a_jdk_archive_is_marked_platform_when_made() {
    for path in [
        "/usr/lib/jvm/java/lib/modules",
        "/usr/lib/jvm/java/lib/ct.sym",
        "/usr/lib/jvm/java/jre/lib/rt.jar",
    ] {
        assert!(JarEntry::new(path.into(), [0; 16]).jdk_platform, "{path}");
    }
    let library = "/home/user/.m2/repository/org/cactoos/cactoos-matchers-0.25.jar";
    assert!(!JarEntry::at_release(library.into(), [0; 16], 17).jdk_platform);
}

/// A JDK 8 boot JAR is platform only where the bootstrap marks it, so a
/// library named `resources.jar` stays a library wherever it sits.
#[test]
fn a_boot_jar_is_platform_only_when_marked() {
    for name in ["jce.jar", "jsse.jar", "charsets.jar", "resources.jar"] {
        let path = std::path::Path::new("/usr/lib/jvm/java-8/jre/lib").join(name);
        assert!(
            JarEntry::jdk_companion(path.clone(), [0; 16]).jdk_platform,
            "{name}"
        );
        assert!(!JarEntry::new(path, [0; 16]).jdk_platform, "{name}");
    }
}

#[test]
fn jar_entry_new() {
    let path = std::path::PathBuf::from("/path/to/jar.jar");
    let hash = [1u8; 16];
    let entry = JarEntry::new(path.clone(), hash);

    assert_eq!(entry.path, path);
    assert_eq!(entry.hash, hash);
}

/// javac 27 reports a missing enum constant of a class file only under
/// `-Xlint:classfile`, and every javac before it with no option.
#[test]
fn a_configured_state_follows_the_lint_category_of_its_javac() {
    use vlie_core::JavaVersion;
    use vlie_diagnostics::{DecidingTier, DiagnosticKind};
    let db = vlie_salsa::VlieDatabase::new();
    let config = DiagnosticsConfig::builder(
        BTreeSet::new(),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None,
    )
    .new(&db);
    for kind in [
        DiagnosticKind::UnknownEnumConstantReason,
        DiagnosticKind::UnknownEnumConstant,
    ] {
        for (java_compiler, level) in [
            (JavaVersion::V25, Some(Severity::Warning)),
            (JavaVersion::V27, None),
        ] {
            let versions = vlie_core::TargetVersions {
                java_compiler,
                ..Default::default()
            };
            assert_eq!(
                vlie_salsa::configured_state(&db, config, kind, &versions),
                vlie_diagnostics::SeverityDecision {
                    level,
                    tier: DecidingTier::Default,
                },
                "{kind:?} at {java_compiler:?}"
            );
        }
    }
}

/// REQ-6227: a code whose level a Kotlin feature turns into an error is
/// fixed there, whatever the configuration says.
#[test]
fn a_configured_state_follows_the_level_at_its_versions() {
    let db = vlie_salsa::VlieDatabase::new();
    let kind = vlie_diagnostics::DiagnosticKind::KWrappedLhsInAssignment;
    let config = DiagnosticsConfig::builder(
        BTreeSet::from([kind.code().to_owned()]),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None,
    )
    .new(&db);
    let before = vlie_core::TargetVersions::default();
    let after = vlie_core::TargetVersions {
        kotlin_features: vlie_core::KotlinFeatures::from_compiler_args(&[
            "-XXLanguage:+ForbidParenthesizedLhsInAssignments",
        ]),
        ..before
    };
    assert_eq!(
        vlie_salsa::configured_state(&db, config, kind, &before),
        vlie_diagnostics::SeverityDecision {
            level: None,
            tier: vlie_diagnostics::DecidingTier::Rule,
        }
    );
    assert_eq!(
        vlie_salsa::configured_state(&db, config, kind, &after),
        vlie_diagnostics::SeverityDecision {
            level: Some(Severity::Error),
            tier: vlie_diagnostics::DecidingTier::Fixed,
        }
    );
}

/// The check for a configurable diagnostic runs in a generated file only
/// where `[lint].generated` is on, and the answer follows the setting on a
/// warm database; a diagnostic that isn't configurable runs in every file.
#[test]
fn generated_files_run_configurable_checks_only_when_the_setting_is_on() {
    use salsa::Setter as _;
    use vlie_diagnostics::DiagnosticKind;
    let mut db = vlie_salsa::VlieDatabase::new();
    let mut add = |id: u32, path: &str| {
        let id = FileId::new(id);
        let file = SourceFile::new(
            &db,
            id,
            vlie_salsa::SourceText::from("class A {}"),
            ContentHash::of("class A {}"),
            Language::Java,
            path.into(),
        );
        db.insert_file(id, file);
        id
    };
    let written = add(0, "src/main/java/A.java");
    let conventional = add(1, "target/generated-sources/annotations/A.java");
    let declared = add(2, "gen/java/A.java");
    db.set_module_assignments(
        ModuleAssignments::builder(BTreeMap::new(), BTreeMap::new())
            .generated_roots(BTreeSet::from([SmolStr::new("gen/java")]))
            .new(&db),
    );
    let config = DiagnosticsConfig::builder(
        BTreeSet::new(),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None,
    )
    .new(&db);
    db.set_diagnostics_config(config);

    let lint = DiagnosticKind::UnusedImport;
    let hard = DiagnosticKind::TypeMismatch;
    let runs =
        |db: &vlie_salsa::VlieDatabase, kind, file| vlie_salsa::check_enabled(db, file, kind);
    for file in [conventional, declared] {
        assert!(!runs(&db, lint, file), "{file:?} is generated");
        assert!(runs(&db, hard, file), "a hard error is reported there");
    }
    assert!(runs(&db, lint, written));

    config.set_lint_generated(&mut db).to(true);
    for file in [written, conventional, declared] {
        assert!(runs(&db, lint, file), "{file:?} with the setting on");
    }
    config.set_lint_generated(&mut db).to(false);
    assert!(!runs(&db, lint, conventional));

    // A change to the declared roots changes the memoized answer.
    let assignments = db.module_assignments().unwrap();
    assignments
        .set_generated_roots(&mut db)
        .to(BTreeSet::from([SmolStr::new("src/main/java")]));
    assert!(!runs(&db, lint, written));
    assert!(runs(&db, lint, declared));
}

/// The conventional generated-source directories are matched below the
/// workspace root, so a checkout under one of them is hand-written.
#[test]
fn generated_directories_are_matched_below_the_workspace_root() {
    use salsa::Setter as _;
    let mut db = vlie_salsa::VlieDatabase::new();
    let mut add = |id: u32, path: &str| {
        let id = FileId::new(id);
        let file = SourceFile::new(
            &db,
            id,
            vlie_salsa::SourceText::from("class A {}"),
            ContentHash::of("class A {}"),
            Language::Java,
            path.into(),
        );
        db.insert_file(id, file);
        file
    };
    let written = add(0, "/x/build/generated/proj/src/A.java");
    let generated = add(1, "/x/build/generated/proj/build/generated/A.java");
    db.set_module_assignments(ModuleAssignments::new(
        &db,
        BTreeMap::new(),
        BTreeMap::new(),
    ));
    assert!(
        vlie_salsa::is_generated(&db, written),
        "no root is known yet"
    );

    let assignments = db.module_assignments().unwrap();
    assignments
        .set_workspace_roots(&mut db)
        .to(BTreeSet::from([SmolStr::new("/x/build/generated/proj")]));
    assert!(!vlie_salsa::is_generated(&db, written));
    assert!(vlie_salsa::is_generated(&db, generated));
    assert!(!vlie_salsa::is_generated_path(
        &db,
        "/x/build/generated/proj/src/N.java"
    ));
    assert!(vlie_salsa::is_generated_path(
        &db,
        "/x/build/generated/proj/build/generated/N.java"
    ));
}

#[test]
fn enable_all_turns_every_configurable_check_on_over_a_restrictive_config() {
    use salsa::Setter as _;
    let mut db = vlie_salsa::VlieDatabase::new();
    let id = FileId::new(0);
    let generated = SourceFile::new(
        &db,
        id,
        vlie_salsa::SourceText::from("class A {}"),
        ContentHash::of("class A {}"),
        Language::Java,
        "target/generated-sources/annotations/A.java".into(),
    );
    db.insert_file(id, generated);
    let configurable = || {
        vlie_diagnostics::DiagnosticKind::ALL
            .iter()
            .copied()
            .filter(|kind| kind.configurable())
    };
    let first = configurable().next().map(|kind| kind.code().to_string());
    let kept = configurable().nth(1).map(|kind| kind.code().to_string());
    let (Some(first), Some(kept)) = (first, kept) else {
        panic!("two configurable kinds");
    };
    let config = DiagnosticsConfig::new(
        &db,
        BTreeSet::from([first]),
        configurable().map(|kind| kind.category()).collect(),
        BTreeMap::from([(kept.clone(), Severity::Hint)]),
        BTreeMap::new(),
        false,
        None,
        Some(Severity::Error),
    );
    db.set_diagnostics_config(config);
    config.set_lint_generated(&mut db).to(false);

    config.enable_all(&mut db);

    for kind in configurable() {
        assert!(vlie_salsa::check_enabled(&db, id, kind), "{}", kind.code());
    }
    assert!(configurable().any(|kind| kind.javac_lint().is_some()));
    assert_eq!(
        config.severity_overrides(&db).get(&kept),
        Some(&Severity::Hint)
    );
}

#[test]
fn diagnostics_config_resolve_severity_defaults() {
    let db = vlie_salsa::VlieDatabase::new();
    let config = DiagnosticsConfig::new(
        &db,
        BTreeSet::new(),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None,
    );
    let kind = vlie_diagnostics::DiagnosticKind::TypeMismatch;
    let resolved = config.resolve_severity(&db, kind, kind.default_severity());
    assert_eq!(resolved, Some(Severity::Error));
}

/// A configurable (non-`E`-coded) diagnostic can be disabled by category;
/// `TypeMismatch` is used in [`diagnostics_config_resolve_severity_defaults`]
/// above precisely because it is *not* configurable (a hard compiler
/// error) — this test needs a code that actually is.
#[test]
fn diagnostics_config_resolve_severity_disabled_category() {
    let db = vlie_salsa::VlieDatabase::new();
    let mut disabled_categories = BTreeSet::new();
    disabled_categories.insert(Category::Nullability);
    let config = DiagnosticsConfig::new(
        &db,
        BTreeSet::new(),
        disabled_categories,
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None,
    );
    let kind = vlie_diagnostics::DiagnosticKind::KNullableTypeMultiple;
    let resolved = config.resolve_severity(&db, kind, kind.default_severity());
    assert_eq!(resolved, None);
}

#[test]
fn diagnostics_config_resolve_severity_global_disable() {
    let db = vlie_salsa::VlieDatabase::new();
    let config = DiagnosticsConfig::new(
        &db,
        BTreeSet::new(),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        false,
        None,
        None,
    );
    let kind = vlie_diagnostics::DiagnosticKind::KPlatformTypeCoercion;
    let resolved = config.resolve_severity(&db, kind, kind.default_severity());
    assert_eq!(resolved, None);
}

#[test]
fn diagnostics_config_resolve_severity_global_default_severity() {
    let db = vlie_salsa::VlieDatabase::new();
    let config = DiagnosticsConfig::new(
        &db,
        BTreeSet::new(),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        Some(Severity::Hint),
        None,
    );
    let kind = vlie_diagnostics::DiagnosticKind::KNullableTypeMultiple;
    let resolved = config.resolve_severity(&db, kind, kind.default_severity());
    assert_eq!(resolved, Some(Severity::Hint));
}

#[test]
fn persisted_and_shared_content_equality_and_guards() {
    let hash = ContentHash::of("class A {}");
    let other_hash = ContentHash::of("class B {}");
    let r1: Arc<dyn PersistedReader> = Arc::new(MemoryPersistedReader::new());
    let r2: Arc<dyn PersistedReader> = Arc::new(MemoryPersistedReader::new());
    let corrupt = Arc::new(MemoryPersistedReader::new());
    corrupt.mark_corrupt();

    let p1 = Persisted {
        content_hash: hash,
        tables_mask: 0b01,
        reader: Arc::clone(&r1),
    };
    let p1_same = Persisted {
        content_hash: hash,
        tables_mask: 0b01,
        reader: Arc::clone(&r1),
    };
    let p_diff_hash = Persisted {
        content_hash: other_hash,
        tables_mask: 0b01,
        reader: Arc::clone(&r1),
    };
    let p_diff_mask = Persisted {
        content_hash: hash,
        tables_mask: 0b11,
        reader: r1,
    };
    let p2_diff_reader = Persisted {
        content_hash: hash,
        tables_mask: 0b01,
        reader: r2,
    };
    let p_corrupt = Persisted {
        content_hash: hash,
        tables_mask: 0b01,
        reader: corrupt,
    };
    assert_eq!(p1, p1_same);
    assert_ne!(
        p1, p_diff_hash,
        "Persisted::eq must distinguish content_hash with same reader"
    );
    assert_ne!(
        p1, p_diff_mask,
        "Persisted::eq must distinguish tables_mask with same reader"
    );
    assert_ne!(
        p1, p2_diff_reader,
        "Persisted::eq must distinguish reader pointer identity"
    );
    assert!(p1.has_table(0b01));
    assert!(!p1.has_table(0b10));
    assert!(!p_corrupt.has_table(0b01));

    let a1: Arc<dyn SharedArtifacts> = Arc::new(NoArtifacts);
    let a2: Arc<dyn SharedArtifacts> = Arc::new(NoArtifacts);
    let s1 = SharedContent {
        content_hash: hash,
        language: Language::Java,
        artifacts: Arc::clone(&a1),
    };
    let s1_same = SharedContent {
        content_hash: hash,
        language: Language::Java,
        artifacts: Arc::clone(&a1),
    };
    let s_diff_hash = SharedContent {
        content_hash: other_hash,
        language: Language::Java,
        artifacts: Arc::clone(&a1),
    };
    let s_diff_lang = SharedContent {
        content_hash: hash,
        language: Language::Kotlin,
        artifacts: a1,
    };
    let s2_diff_arc = SharedContent {
        content_hash: hash,
        language: Language::Java,
        artifacts: a2,
    };
    assert_eq!(s1, s1_same);
    assert_ne!(
        s1, s_diff_hash,
        "SharedContent::eq must distinguish content_hash with same artifacts"
    );
    assert_ne!(
        s1, s_diff_lang,
        "SharedContent::eq must distinguish language with same artifacts"
    );
    assert_ne!(
        s1, s2_diff_arc,
        "SharedContent::eq must distinguish artifacts pointer identity"
    );
    assert!(s1.matching(hash, Language::Java).is_some());
    assert!(s1.matching(ContentHash::UNKNOWN, Language::Java).is_none());
    assert!(s1.matching(hash, Language::Kotlin).is_none());
}

#[test]
fn class_output_directory_and_helper_queries() {
    use std::path::{Path, PathBuf};

    assert_eq!(ClassOutputDirectory::Unknown.presence(), None);
    assert_eq!(ClassOutputDirectory::Absent.presence(), Some(false));
    assert_eq!(
        ClassOutputDirectory::from(None),
        ClassOutputDirectory::Absent
    );
    assert_eq!(
        ClassOutputDirectory::from(Some(PathBuf::new())).as_deref(),
        Some(Path::new("."))
    );
    let present = ClassOutputDirectory::from(Some(PathBuf::from("out")));
    assert_eq!(present.presence(), Some(true));
    assert_eq!(present.as_deref(), Some(Path::new("out")));

    let mut db = vlie_test_mocks::TestDb::new();
    let (_, f_main) = db.add_java("class M {}");
    let (_, f_test) = db.add_java("class T {}");
    let main_id = CompilationId {
        module: "m".into(),
        name: "main".into(),
    };
    let test_id = CompilationId {
        module: "m".into(),
        name: "test".into(),
    };
    let fc = FileCompilations::builder(
        BTreeMap::from([(f_main, main_id.clone()), (f_test, test_id.clone())]),
        BTreeMap::new(),
    )
    .tests(BTreeSet::from([test_id]))
    .new(db.db());
    db.db_mut().set_file_compilations(fc);
    assert!(!is_test_source(db.db(), f_main));
    assert!(is_test_source(db.db(), f_test));

    let sp = SourcePaths::new(db.db(), BTreeMap::new(), None, BTreeSet::from([f_test]));
    db.db_mut().set_source_paths(sp);
    assert!(!is_source_path_file(db.db(), f_main));
    assert!(is_source_path_file(db.db(), f_test));

    // compact_profile_of applies only at Java <= 8.
    let jar = JarEntry::new(PathBuf::from("/proc.jar"), [2; 16])
        .with_sources(Some(PathBuf::from("/proc-sources.jar")));
    assert_eq!(jar.sources.as_deref(), Some(Path::new("/proc-sources.jar")));
    let kmp_jar = JarEntry::source_set_of(PathBuf::from("/k.jar"), [3; 16], "commonMain".into());
    assert_eq!(
        kmp_jar.jar_id(db.db()).source_set(db.db()).as_deref(),
        Some("commonMain")
    );

    let javac_with_profile = Arc::new(vlie_salsa::JavacOptions::parse(&[
        "-profile".into(),
        "compact1".into(),
        "-processorpath".into(),
        "/proc.jar".into(),
    ]));
    let co = CompilerOptions::new(
        db.db(),
        BTreeMap::new(),
        BTreeMap::from([(main_id, Arc::clone(&javac_with_profile))]),
        Arc::default(),
        BTreeMap::new(),
        Arc::from([jar]),
    );
    db.db_mut().set_compiler_options(co);
    assert_eq!(
        co.processor_path_archives(db.db(), &javac_with_profile)
            .map(|v| v.len()),
        Some(1)
    );
    // Default target is latest (> 8), so compact_profile_of is None.
    assert_eq!(compact_profile_of(db.db(), f_main), None);
    let lv8 = LanguageVersions::new(
        db.db(),
        BTreeMap::from([(
            f_main,
            TargetVersions {
                java: vlie_core::JavaVersion(8),
                ..Default::default()
            },
        )]),
        TargetVersions::default(),
    );
    db.db_mut().set_language_versions(lv8);
    assert_eq!(
        compact_profile_of(db.db(), f_main),
        Some(vlie_salsa::Profile::Compact1)
    );

    let ext_cfg = ExtensionConfigFile {
        dir: SmolStr::new("sub"),
        name: SmolStr::new("lombok.config"),
        text: Arc::from(""),
        imports: Box::new([]),
    };
    assert_eq!(ext_cfg.path(), "sub/lombok.config");
    let root_cfg = ExtensionConfigFile {
        dir: SmolStr::default(),
        name: SmolStr::new("lombok.config"),
        text: Arc::from(""),
        imports: Box::new([]),
    };
    assert_eq!(root_cfg.path(), "lombok.config");

    let cc = ClasspathCompleteness::new(db.db(), BTreeSet::from([f_test]));
    assert!(!cc.is_incomplete(db.db(), f_main));
    assert!(cc.is_incomplete(db.db(), f_test));

    let def_build = DefaultBuild::new(db.db(), BTreeSet::from([f_test]));
    assert!(def_build.builds(db.db(), f_main));
    assert!(!def_build.builds(db.db(), f_test));

    let placement = ModulePlacement::Patch {
        name: SmolStr::new("java.base"),
    };
    let mp = ModulePlacements::new(db.db(), BTreeMap::from([(f_main, placement.clone())]));
    assert_eq!(mp.placement_of(db.db(), f_main), Some(placement));
    assert_eq!(mp.placement_of(db.db(), f_test), None);
}

/// A debug dump of a file's handles names what they are keyed by and holds
/// neither the store's reader nor the shared artifacts.
#[test]
fn a_handles_debug_form_names_its_key_alone() {
    let content_hash = ContentHash::of("class A {}");
    let persisted = Persisted {
        content_hash,
        tables_mask: 0b101,
        reader: Arc::new(MemoryPersistedReader::new()),
    };
    assert_eq!(
        format!("{persisted:?}"),
        format!("Persisted {{ content_hash: {content_hash:?}, tables_mask: 5, .. }}")
    );
    let shared = SharedContent {
        content_hash,
        language: Language::Kotlin,
        artifacts: Arc::new(NoArtifacts),
    };
    assert_eq!(
        format!("{shared:?}"),
        format!("SharedContent {{ content_hash: {content_hash:?}, language: Kotlin, .. }}")
    );
}
