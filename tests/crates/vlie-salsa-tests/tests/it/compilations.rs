// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the build model's inputs say of a file: its module, its options, its
//! source path and its class path entries.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use vlie_core::{JavaVersion, TargetVersions};
use vlie_salsa::{
    CompilerOptions, FileCompilations, FileId, JarEntry, JavacOptions, LanguageVersions,
    ModuleAssignments, OptionsOwner, Profile, SourcePaths, VlieDatabase, compact_profile_of,
    is_test_source, javac_options_of, resolve_target_versions,
};

use crate::support::compilation;

const FILE: FileId = FileId::new(0);

fn javac(args: &[&str]) -> Arc<JavacOptions> {
    let args: Vec<String> = args.iter().map(|&arg| arg.to_owned()).collect();
    Arc::new(JavacOptions::parse(&args))
}

/// A database that assigns each of `files` to a module, and to the module's
/// `main` compilation where the flag says so.
fn assigned(files: &[(FileId, &str, bool)]) -> VlieDatabase {
    let mut db = VlieDatabase::new();
    let by_file = files.iter().map(|&(file, module, _)| (file, module.into()));
    db.set_module_assignments(ModuleAssignments::new(
        &db,
        by_file.collect(),
        BTreeMap::new(),
    ));
    let compiled = files.iter().filter(|(.., compiled)| *compiled);
    let by_file = compiled.map(|&(file, module, _)| (file, compilation(module, "main")));
    db.set_file_compilations(FileCompilations::new(
        &db,
        by_file.collect(),
        BTreeMap::new(),
    ));
    db
}

/// The nearest owner that states options wins: the compilation, then the
/// module, then the default. An owner that states none is passed over.
#[test]
fn a_file_compiles_with_the_options_of_its_nearest_owner() {
    let [own, shared, silent, loose] = [0, 1, 2, 3].map(FileId::new);
    let mut db = assigned(&[
        (own, "own", true),
        (shared, "shared", true),
        (silent, "silent", true),
    ]);
    // With no options input every file compiles as javac does by default.
    assert_eq!(javac_options_of(&db, own), Arc::default());

    let release = |n: &str| javac(&["--release", n]);
    let options = CompilerOptions::new(
        &db,
        BTreeMap::from([
            ("own".into(), release("11")),
            ("shared".into(), release("17")),
        ]),
        BTreeMap::from([(compilation("own", "main"), release("8"))]),
        release("21"),
        BTreeMap::new(),
        Arc::from([]),
    );
    db.set_compiler_options(options);
    let id = compilation("own", "main");
    for (file, owner, module, expected) in [
        (own, OptionsOwner::Compilation(id), Some("own"), "8"),
        (
            shared,
            OptionsOwner::Module("shared".into()),
            Some("shared"),
            "17",
        ),
        (silent, OptionsOwner::Default, None, "21"),
        (loose, OptionsOwner::Default, None, "21"),
    ] {
        assert_eq!(options.owner_of(&db, file), owner);
        assert_eq!(owner.into_module().as_deref(), module);
        assert_eq!(javac_options_of(&db, file), release(expected), "{file:?}");
    }
}

/// A root-qualified module key names the model's module, and a key no
/// workspace root had to qualify names itself.
#[test]
fn a_module_key_reads_as_the_models_own_id() {
    let db = VlieDatabase::new();
    let options = CompilerOptions::builder(
        BTreeMap::new(),
        BTreeMap::new(),
        Arc::default(),
        BTreeMap::new(),
        Arc::from([]),
    )
    .module_names(BTreeMap::from([("left::app".into(), "app".into())]))
    .new(&db);
    assert_eq!(options.model_module_id(&db, "left::app"), "app");
    assert_eq!(options.model_module_id(&db, "right::app"), "right::app");
    assert_eq!(options.model_module_id(&db, "app"), "app");
}

/// A processor path is known only when every entry of it is, in the order
/// javac reads it.
#[test]
fn a_processor_path_is_known_only_when_each_entry_is() {
    let db = VlieDatabase::new();
    let archive = |name: &str, byte| JarEntry::new(PathBuf::from(name), [byte; 16]);
    let (a, b) = (archive("a.jar", 1), archive("b.jar", 2));
    let options = CompilerOptions::new(
        &db,
        BTreeMap::new(),
        BTreeMap::new(),
        Arc::default(),
        BTreeMap::new(),
        Arc::from([a.clone(), b.clone()]),
    );
    let read = |path: &[&str]| {
        let joined = std::env::join_paths(path).unwrap();
        let given = javac(&["-processorpath", joined.to_str().unwrap()]);
        options.processor_path_archives(&db, &given)
    };
    assert_eq!(read(&["b.jar", "a.jar"]), Some(vec![b, a.clone()]));
    assert_eq!(read(&["a.jar"]), Some(vec![a]));
    assert_eq!(read(&["a.jar", "built-later.jar"]), None);
    assert_eq!(options.processor_path_archives(&db, &javac(&[])), None);
}

/// A file no compilation compiles reads its module's source path, and the
/// default only when it has no module either.
#[test]
fn a_file_of_no_compilation_reads_its_modules_source_path() {
    let [given, bare, loose] = [0, 1, 2].map(FileId::new);
    let db = assigned(&[(given, "given", false), (bare, "bare", false)]);
    let paths = SourcePaths::new(
        &db,
        BTreeMap::from([("given".into(), vec!["src".into()])]),
        Some(vec!["default".into()]),
        BTreeSet::new(),
    );
    let entries = |file| paths.entries_of(&db, file).map(|found| found.join(","));
    assert_eq!(entries(given).as_deref(), Some("src"));
    assert_eq!(entries(bare), None, "its module was given none");
    assert_eq!(entries(loose).as_deref(), Some("default"));
}

/// javac accepts `-profile` up to language level 8, so a later level has no
/// profile, and a build that names none has none at any level.
#[test]
fn a_compact_profile_limits_language_level_8_and_lower() {
    let mut db = VlieDatabase::new();
    for (args, java, expected) in [
        (&["-profile", "compact2"][..], 8, Some(Profile::Compact2)),
        (&["-profile", "compact2"], 7, Some(Profile::Compact2)),
        (&["-profile", "compact2"], 9, None),
        (&[], 8, None),
    ] {
        let options = CompilerOptions::new(
            &db,
            BTreeMap::new(),
            BTreeMap::new(),
            javac(args),
            BTreeMap::new(),
            Arc::from([]),
        );
        db.set_compiler_options(options);
        let versions = TargetVersions {
            java: JavaVersion(java),
            ..TargetVersions::default()
        };
        let versions = LanguageVersions::new(&db, BTreeMap::new(), versions);
        db.set_language_versions(versions);
        assert_eq!(
            compact_profile_of(&db, FILE),
            expected,
            "{args:?} at {java}"
        );
    }
}

/// A file with versions of its own keeps them, and every other one has the
/// workspace's.
#[test]
fn a_file_without_an_override_has_the_default_versions() {
    let mut db = VlieDatabase::new();
    let at = |java| TargetVersions {
        java: JavaVersion(java),
        ..TargetVersions::default()
    };
    let versions = LanguageVersions::new(&db, BTreeMap::from([(FILE, at(8))]), at(17));
    db.set_language_versions(versions);
    assert_eq!(resolve_target_versions(&db, FILE).java, JavaVersion(8));
    let other = resolve_target_versions(&db, FileId::new(1));
    assert_eq!(other.java, JavaVersion(17));
}

/// A file counts as test code only where the model says its compilation
/// compiles tests, whatever the compilation is named.
#[test]
fn only_a_marked_compilation_compiles_tests() {
    let mut db = VlieDatabase::new();
    assert!(!is_test_source(&db, FILE), "no compilation is known");
    let named_test = FileId::new(1);
    let integration = compilation("app", "integration");
    let table = FileCompilations::builder(
        BTreeMap::from([
            (FILE, integration.clone()),
            (named_test, compilation("app", "test")),
        ]),
        BTreeMap::new(),
    )
    .tests(BTreeSet::from([integration]))
    .new(&db);
    db.set_file_compilations(table);
    assert!(is_test_source(&db, FILE));
    assert!(!is_test_source(&db, named_test));
    assert!(!is_test_source(&db, FileId::new(2)));
}

/// A module exists for the model when it has a file or stated dependencies.
#[test]
fn a_module_is_known_by_a_file_or_by_its_dependencies() {
    let db = VlieDatabase::new();
    let model = ModuleAssignments::new(
        &db,
        BTreeMap::from([(FILE, "filled".into())]),
        BTreeMap::from([("empty".into(), vec!["depended-on".into()])]),
    );
    assert!(model.has_module(&db, "filled"));
    assert!(model.has_module(&db, "empty"));
    assert!(!model.has_module(&db, "depended-on"));
    assert!(!model.has_module(&db, "fill"));
}

/// Roots hold what lies below them, segment by segment, and the outermost of
/// two nested workspace roots is the one a path is read from.
#[test]
fn a_root_holds_only_whole_path_segments_below_it() {
    let db = VlieDatabase::new();
    let model = ModuleAssignments::builder(BTreeMap::new(), BTreeMap::new())
        .generated_roots(BTreeSet::from(["/w/gen".into()]))
        .workspace_roots(BTreeSet::from(["/w".into(), "/w/app".into()]))
        .new(&db);
    for (path, generated, below) in [
        ("/w/gen/p/A.java", true, "gen/p/A.java"),
        ("/w/generated/A.java", false, "generated/A.java"),
        ("/w/app/src/A.java", false, "app/src/A.java"),
        ("/website/A.java", false, "/website/A.java"),
    ] {
        assert_eq!(
            model.is_declared_generated_path(&db, path),
            generated,
            "{path}"
        );
        assert_eq!(model.below_workspace_root(&db, path), below, "{path}");
    }
}

/// An archive's identity is its path, its content, the release it is read at
/// and its source set. Where its sources are and whether a JDK ships it
/// change nothing its stubs hold.
#[test]
fn an_archive_is_identified_by_what_its_stubs_depend_on() {
    let db = VlieDatabase::new();
    let plain = || JarEntry::new("lib.jar".into(), [1; 16]);
    for (entry, same) in [
        (plain().with_sources(Some("lib-sources.jar".into())), true),
        (JarEntry::jdk_companion("lib.jar".into(), [1; 16]), true),
        (JarEntry::new("other.jar".into(), [1; 16]), false),
        (JarEntry::new("lib.jar".into(), [2; 16]), false),
        (JarEntry::at_release("lib.jar".into(), [1; 16], 17), false),
        (
            JarEntry::source_set_of("lib.jar".into(), [1; 16], "commonMain".into()),
            false,
        ),
    ] {
        assert!(
            (entry.jar_id(&db) == plain().jar_id(&db)) == same,
            "{entry:?}"
        );
    }
    let at_17 = JarEntry::at_release("lib.jar".into(), [1; 16], 17);
    assert_eq!(at_17.jar_id(&db).release(&db), Some(17));
}
