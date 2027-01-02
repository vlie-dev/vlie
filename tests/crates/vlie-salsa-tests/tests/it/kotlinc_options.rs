// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use std::sync::Arc;
use vlie_core::{KotlinVersion, TargetPlatform};
use vlie_salsa::{
    Db, KotlincOptions, can_read_internal, can_read_internal_from, java_nullability_settings_of,
    kotlin_api_version, sam_with_receiver_annotations_of, target_platform_of,
};

use crate::support::compilation;

#[test]
fn replacing_an_invocation_invalidates_features_without_a_source_edit() {
    use salsa::Setter;
    use std::collections::BTreeMap;
    let mut fixture = vlie_test_mocks::TestDb::new();
    let (_, file) = fixture.add_kotlin("context(c: String) fun read() = c");
    fixture.seal_workspace();
    let id = vlie_salsa::CompilationId {
        module: "app".into(),
        name: "main".into(),
    };
    let invocation = |args: &[String]| {
        BTreeMap::from([(
            id.clone(),
            vlie_salsa::Compilation {
                kotlinc: Some(Arc::new(KotlincOptions::parse(args))),
                ..Default::default()
            },
        )])
    };
    let table = vlie_salsa::FileCompilations::builder(
        BTreeMap::from([(file, id.clone())]),
        invocation(&[]),
    )
    .new(fixture.db());
    fixture.db_mut().set_file_compilations(table);
    let enabled = |db: &dyn Db| {
        vlie_salsa::resolve_target_versions(db, file)
            .kotlin_features
            .explicitly_enabled("ContextParameters")
    };
    assert!(!enabled(fixture.db()));
    table
        .set_compilations(fixture.db_mut())
        .to(invocation(&["-Xcontext-parameters".into()]));
    assert!(enabled(fixture.db()));
}

#[test]
fn a_compilation_carries_its_compiler_version() {
    use std::collections::BTreeMap;
    use vlie_core::{KotlinCompilerVersion, KotlincChange};
    let mut fixture = vlie_test_mocks::TestDb::new();
    let (_, file) = fixture.add_kotlin("fun read() = 1");
    fixture.seal_workspace();
    let id = vlie_salsa::CompilationId {
        module: "app".into(),
        name: "main".into(),
    };
    let mut compile = |release: Option<&str>| {
        let options = KotlincOptions {
            compiler_version: release.and_then(KotlinCompilerVersion::of_release),
            ..KotlincOptions::parse(&["-language-version".into(), "2.2".into()])
        };
        let table = vlie_salsa::FileCompilations::new(
            fixture.db(),
            BTreeMap::from([(file, id.clone())]),
            BTreeMap::from([(
                id.clone(),
                vlie_salsa::Compilation {
                    kotlinc: Some(Arc::new(options)),
                    ..Default::default()
                },
            )]),
        );
        fixture.db_mut().set_file_compilations(table);
        let versions = vlie_salsa::resolve_target_versions(fixture.db(), file);
        assert_eq!(versions.kotlin, KotlinVersion::V2_2);
        let settings = java_nullability_settings_of(fixture.db(), file);
        assert_eq!(
            settings.mutability_annotations,
            versions.kotlinc_has(KotlincChange::JavaMutabilityAnnotations)
        );
        (versions.kotlin_compiler, settings.mutability_annotations)
    };
    assert_eq!(
        compile(Some("2.2.21")),
        (Some(KotlinCompilerVersion::new(2, 2, 21)), false)
    );
    assert_eq!(
        compile(Some("2.4.0")),
        (Some(KotlinCompilerVersion::new(2, 4, 0)), true)
    );
    assert_eq!(compile(None), (None, true));
}

#[test]
fn wextra_turns_on_extra_warnings() {
    assert!(KotlincOptions::parse(&["-Wextra".into()]).extra_warnings);
    assert!(!KotlincOptions::parse(&["-progressive".into()]).extra_warnings);
    // kotlinc prints no warning under `-nowarn`, `-Wextra` included.
    let silenced = KotlincOptions::parse(&["-Wextra".into(), "-nowarn".into()]);
    assert!(silenced.nowarn && !silenced.extra_warnings);
    let experimental = KotlincOptions::parse(&["-Xuse-fir-experimental-checkers".into()]);
    assert!(experimental.experimental_checkers && !experimental.extra_warnings);
    assert!(!KotlincOptions::parse(&["-Wextra".into()]).experimental_checkers);
}

#[test]
fn friend_archives_are_separate_from_ordinary_dependencies() {
    let options = KotlincOptions::parse(&["-Xfriend-paths=lib.jar,classes".into()]);
    assert_eq!(
        options.friend_paths,
        [std::path::PathBuf::from("lib.jar"), "classes".into()]
    );
}

#[test]
fn compiler_plugins_keep_their_own_arguments() {
    let options = KotlincOptions::parse(&[
        "-language-version".into(),
        "2.2".into(),
        "-Xcontext-parameters".into(),
        "-P".into(),
        "plugin:compose:key=a=b".into(),
        "-Xjsr305=strict".into(),
        "-Xjsr305=@org.example.A:ignore".into(),
        "-Xjsr305=under-migration:warn".into(),
        "-Xjspecify-annotations=warn".into(),
        "-Xnullability-annotations=@javax.annotation:warn".into(),
    ]);
    assert_eq!(
        options.jsr305,
        ["strict", "@org.example.A:ignore", "under-migration:warn"]
    );
    assert_eq!(options.jspecify_annotations.as_deref(), Some("warn"));
    assert_eq!(options.nullability_annotations, ["@javax.annotation:warn"]);
    assert_eq!(options.language_version, Some(KotlinVersion::V2_2));
    assert!(
        options
            .language_features
            .explicitly_enabled("ContextParameters")
    );
    assert_eq!(options.plugins[0].options, ["key=a=b"]);
    let java = vlie_salsa::JavacOptions::parse(&["-Xplugin:ErrorProne -Xep:NullAway:ERROR".into()]);
    assert_eq!(java.plugins[0].name, "ErrorProne");
    assert_eq!(java.plugins[0].args, ["-Xep:NullAway:ERROR"]);
}

/// A plugin's options apply under its exact id, and `sam-with-receiver`
/// has no presets: `kotlinc` leaves another id's options unread and
/// rejects `preset=gradle`.
#[test]
fn plugin_annotations_come_only_from_the_plugin_kotlinc_loads() {
    let annotations = |argument: &str| {
        let options = KotlincOptions::parse(&["-P".into(), argument.into()]);
        let owned = |found: Vec<&str>| found.into_iter().map(str::to_owned).collect::<Vec<_>>();
        (
            owned(options.sam_with_receiver_annotations().collect()),
            owned(options.assignment_annotations().collect()),
        )
    };
    let sam = "org.jetbrains.kotlin.samWithReceiver";
    assert_eq!(
        annotations(&format!("plugin:{sam}:annotation=a.Receiver")),
        (vec!["a.Receiver".to_owned()], vec![])
    );
    assert_eq!(
        annotations("plugin:org.jetbrains.kotlin.assignment:annotation=a.Assign"),
        (vec![], vec!["a.Assign".to_owned()])
    );
    for argument in [
        format!("plugin:{sam}:preset=gradle"),
        "plugin:sam-with-receiver:annotation=a.Receiver".to_owned(),
        "plugin:org.example.samWithReceiver:annotation=a.Receiver".to_owned(),
    ] {
        assert_eq!(annotations(&argument), (vec![], vec![]), "`{argument}`");
    }
}

/// Every Java member a Kotlin file reads asks for the settings, so they
/// are read once per file. A change of the compiler's options reads them
/// again, and one the settings don't depend on doesn't.
#[test]
fn java_nullability_settings_are_read_once_per_file_and_change_of_options() {
    use salsa::Setter as _;
    use std::collections::BTreeMap;
    use vlie_core::{JavaAnnotationKind, JavaAnnotationReportLevel, Language};

    let logs = Arc::new(parking_lot::Mutex::new(None));
    let mut db = vlie_test_mocks::TestDb::with_logs(Arc::clone(&logs));
    let files = ["modA/A.kt", "modB/B.kt"]
        .map(|path| db.add_file_at(path, "fun f() {}", Language::Kotlin).0);
    let ids = files.map(|file| file.file_id(db.db()));
    let compilations = ["modA", "modB"].map(|module| vlie_salsa::CompilationId {
        module: SmolStr::new(module),
        name: SmolStr::new("main"),
    });
    let set_options = |db: &mut vlie_test_mocks::TestDb, arguments: [&str; 2]| {
        let by_file = BTreeMap::from_iter(ids.into_iter().zip(compilations.clone()));
        let options = arguments.map(|argument| vlie_salsa::Compilation {
            kotlinc: Some(Arc::new(KotlincOptions::parse(&[argument.to_owned()]))),
            ..vlie_salsa::Compilation::default()
        });
        let by_id = BTreeMap::from_iter(compilations.clone().into_iter().zip(options));
        let table = vlie_salsa::FileCompilations::new(db.db(), by_file, by_id);
        db.db_mut().set_file_compilations(table);
    };
    // The level each file gives a JSR-305 qualifier over three reads, and
    // how many times the options were read for it.
    let read = |db: &vlie_test_mocks::TestDb| {
        *logs.lock() = Some(Vec::new());
        let levels = ids.map(|id| {
            let [first, second, third] =
                [(); 3].map(|()| java_nullability_settings_of(db.db(), id));
            assert!(Arc::ptr_eq(&first, &second) && Arc::ptr_eq(&second, &third));
            first.report_level_for(
                "javax.annotation.ParametersAreNonnullByDefault",
                JavaAnnotationKind::Jsr305Qualifier,
                None,
            )
        });
        let ran = logs.lock().take().unwrap();
        let count = ran
            .iter()
            .filter(|event| event.contains("source_java_nullability_settings"))
            .count();
        (levels, count)
    };
    use JavaAnnotationReportLevel::{Ignore, Strict, Warn};

    set_options(&mut db, ["-Xjsr305=strict", "-Xjsr305=ignore"]);
    assert_eq!(read(&db), ([Strict, Ignore], 2));
    assert_eq!(read(&db), ([Strict, Ignore], 0));

    // An edit of a file says nothing about its compiler's options.
    files[0]
        .set_text(db.db_mut())
        .to(vlie_salsa::SourceText::from("fun g() {}"));
    assert_eq!(read(&db), ([Strict, Ignore], 0));

    set_options(&mut db, ["-Xjsr305=warn", "-Xjsr305=ignore"]);
    assert_eq!(read(&db), ([Warn, Ignore], 2));
}

#[test]
fn parse_jdk_release_handles_legacy_and_modern_forms() {
    let parse = |args: &[&str]| {
        let owned: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        KotlincOptions::parse(&owned).jdk_release
    };
    assert_eq!(parse(&["-jvm-target", "1.8"]), None);
    assert_eq!(parse(&["-Xjdk-release=1.6"]), Some(6));
    assert_eq!(parse(&["-Xjdk-release=1.8"]), Some(8));
    assert_eq!(parse(&["-Xjdk-release=8"]), Some(8));
    assert_eq!(parse(&["-Xjdk-release", "11"]), Some(11));
    assert_eq!(parse(&["-Xjdk-release=21"]), Some(21));
    assert_eq!(parse(&["-Xjdk-release=1.9"]), None);
    assert_eq!(parse(&["-Xjdk-release=1.11"]), None);
    assert_eq!(parse(&["-Xjdk-release=invalid"]), None);
}

#[test]
fn kotlin_api_version_defaults_to_language_version_and_tracks_overrides() {
    use salsa::Setter;
    use std::collections::BTreeMap;

    let mut fixture = vlie_test_mocks::TestDb::new();
    let (_, file) = fixture.add_kotlin("fun f() {}");
    fixture.seal_workspace();

    assert_eq!(
        kotlin_api_version(fixture.db(), file),
        KotlinVersion::LATEST
    );

    let versions = vlie_salsa::LanguageVersions::new(
        fixture.db(),
        BTreeMap::new(),
        vlie_core::TargetVersions {
            kotlin: KotlinVersion::V2_2,
            ..vlie_core::TargetVersions::default()
        },
    );
    fixture.db_mut().set_language_versions(versions);
    assert_eq!(kotlin_api_version(fixture.db(), file), KotlinVersion::V2_2);

    let id = vlie_salsa::CompilationId {
        module: "app".into(),
        name: "main".into(),
    };
    let compilation = |args: &[&str]| {
        let owned: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        BTreeMap::from([(
            id.clone(),
            vlie_salsa::Compilation {
                kotlinc: Some(Arc::new(KotlincOptions::parse(&owned))),
                ..Default::default()
            },
        )])
    };
    let table = vlie_salsa::FileCompilations::builder(
        BTreeMap::from([(file, id.clone())]),
        compilation(&["-language-version", "2.2", "-api-version", "2.0"]),
    )
    .new(fixture.db());
    fixture.db_mut().set_file_compilations(table);
    assert_eq!(kotlin_api_version(fixture.db(), file), KotlinVersion::V2_0);
    assert_eq!(
        vlie_salsa::resolve_target_versions(fixture.db(), file).kotlin,
        KotlinVersion::V2_2
    );

    table
        .set_compilations(fixture.db_mut())
        .to(compilation(&["-language-version", "2.3"]));
    assert_eq!(kotlin_api_version(fixture.db(), file), KotlinVersion::V2_3);
}

#[test]
fn empty_comma_items_jsr305_aliases_and_explicit_api_operands_are_handled() {
    use vlie_core::{JavaAnnotationKind, JavaAnnotationReportLevel};

    let opts = KotlincOptions::parse(&[
        "-opt-in=a.A,,b.B,".into(),
        "-Xplugin=,foo.jar,".into(),
        "-Xexplicit-api".into(),
        "warning".into(),
        "-Xjsr305=strict,under-migration:warn".into(),
        "-Xjsr305-annotations=@org.example.Custom:ignore".into(),
        "-Xnullability-annotations=@javax.annotation:strict,@com.foo:ignore".into(),
    ]);
    assert_eq!(opts.opt_in, ["a.A", "b.B"]);
    assert_eq!(opts.plugins.len(), 1);
    assert_eq!(opts.plugins[0].id, "foo.jar");
    assert_eq!(opts.explicit_api.as_deref(), Some("warning"));
    assert_eq!(
        opts.jsr305,
        [
            "strict",
            "under-migration:warn",
            "@org.example.Custom:ignore"
        ]
    );
    assert_eq!(
        opts.nullability_annotations,
        ["@javax.annotation:strict", "@com.foo:ignore"]
    );
    let nullability = opts.java_nullability_settings(KotlinVersion::V2_4);
    assert_eq!(
        nullability.report_level_for(
            "javax.annotation.ParametersAreNonnullByDefault",
            JavaAnnotationKind::Jsr305Qualifier,
            None,
        ),
        JavaAnnotationReportLevel::Strict
    );
    assert_eq!(
        nullability.report_level_for(
            "org.example.Migrating",
            JavaAnnotationKind::Jsr305Qualifier,
            Some(JavaAnnotationReportLevel::Ignore),
        ),
        JavaAnnotationReportLevel::Warn
    );
    assert_eq!(
        nullability.report_level_for(
            "org.example.Custom",
            JavaAnnotationKind::Jsr305Qualifier,
            None,
        ),
        JavaAnnotationReportLevel::Ignore
    );

    // Inline valid explicit-api modes work; missing or invalid operands
    // never invent a mode and are preserved in raw_args.
    assert_eq!(
        KotlincOptions::parse(&["-Xexplicit-api=strict".into()])
            .explicit_api
            .as_deref(),
        Some("strict")
    );
    assert_eq!(
        KotlincOptions::parse(&["-Xexplicit-api=disable".into()])
            .explicit_api
            .as_deref(),
        Some("disable")
    );
    let missing = KotlincOptions::parse(&["-Xexplicit-api".into(), "-progressive".into()]);
    assert_eq!(missing.explicit_api, None);
    // kotlinc takes the next word as the mode, whatever it is.
    assert_eq!(
        missing.language_features,
        vlie_core::KotlinFeatures::default()
    );
    assert_eq!(missing.raw_args, ["-Xexplicit-api", "-progressive"]);

    let invalid_inline = KotlincOptions::parse(&["-Xexplicit-api=bogus".into()]);
    assert_eq!(invalid_inline.explicit_api, None);
    assert_eq!(invalid_inline.raw_args, ["-Xexplicit-api=bogus"]);

    let invalid_split = KotlincOptions::parse(&["-Xexplicit-api".into(), "bogus".into()]);
    assert_eq!(invalid_split.explicit_api, None);
    assert_eq!(invalid_split.raw_args, ["-Xexplicit-api", "bogus"]);
}

#[test]
fn can_read_internal_follows_friends_and_refinement_without_transitivity() {
    use std::collections::BTreeMap;

    let mut db = vlie_test_mocks::TestDb::new();
    let (_, f_common) = db.add_kotlin("internal class C");
    let (_, f_main) = db.add_kotlin("internal class M");
    let (_, f_test) = db.add_kotlin("class T");
    let (_, f_other) = db.add_kotlin("class O");

    // Without FileCompilations, falls back to ModuleAssignments (or true if unset).
    assert!(can_read_internal(db.db(), f_test, f_main));
    let assignments = vlie_salsa::ModuleAssignments::new(
        db.db(),
        BTreeMap::from([(f_main, "m1".into()), (f_other, "m2".into())]),
        BTreeMap::new(),
    );
    db.db_mut().set_module_assignments(assignments);
    assert!(!can_read_internal(db.db(), f_main, f_other));

    let cid = |name: &str| vlie_salsa::CompilationId {
        module: "app".into(),
        name: name.into(),
    };
    let common = cid("commonMain");
    let main = cid("jvmMain");
    let test = cid("jvmTest");
    let friend_of_friend = cid("extra");
    let table = vlie_salsa::FileCompilations::new(
        db.db(),
        BTreeMap::from([
            (f_common, common.clone()),
            (f_main, main.clone()),
            (f_test, test.clone()),
            (f_other, friend_of_friend.clone()),
        ]),
        BTreeMap::from([
            (common.clone(), vlie_salsa::Compilation::default()),
            (
                main.clone(),
                vlie_salsa::Compilation {
                    kmp_depends_on: vec![common],
                    friend_compilations: vec![friend_of_friend.clone()],
                    ..Default::default()
                },
            ),
            (
                test,
                vlie_salsa::Compilation {
                    friend_compilations: vec![main],
                    ..Default::default()
                },
            ),
            (friend_of_friend, vlie_salsa::Compilation::default()),
        ]),
    );
    db.db_mut().set_file_compilations(table);

    assert!(can_read_internal(db.db(), f_test, f_main));
    assert!(
        can_read_internal(db.db(), f_test, f_common),
        "a friend grants access to source sets it refines"
    );
    assert!(
        !can_read_internal(db.db(), f_test, f_other),
        "friend access is not transitive to a friend's friend"
    );
    assert!(!can_read_internal(db.db(), f_main, f_test));
}

#[test]
fn target_platform_and_remaining_kotlinc_flags_are_parsed() {
    use std::collections::BTreeMap;

    let mut opts = KotlincOptions::parse(&[
        "-api-version=2.1".into(),
        "-module-name".into(),
        "my-mod".into(),
        "-jvm-target".into(),
        "21".into(),
        "-jvm-default=all".into(),
        "-Xplugin=p.jar".into(),
        "-P".into(),
        "plugin:p.jar:k=v".into(),
    ]);
    opts.activate_plugin("extra.plugin");
    assert_eq!(opts.api_version, Some(KotlinVersion::V2_1));
    assert_eq!(opts.module_name.as_deref(), Some("my-mod"));
    assert_eq!(opts.jvm_target.as_deref(), Some("21"));
    assert_eq!(opts.jvm_default.as_deref(), Some("all"));
    assert_eq!(opts.plugins.len(), 2);
    assert_eq!(opts.plugins[0].id, "p.jar");
    assert_eq!(opts.plugins[0].options, ["k=v"]);
    assert_eq!(opts.plugins[1].id, "extra.plugin");

    let mut db = vlie_test_mocks::TestDb::new();
    let (_, file) = db.add_kotlin("class A");
    assert_eq!(target_platform_of(db.db(), file), TargetPlatform::Jvm);
    let id = vlie_salsa::CompilationId {
        module: "m".into(),
        name: "native".into(),
    };
    let table = vlie_salsa::FileCompilations::new(
        db.db(),
        BTreeMap::from([(file, id.clone())]),
        BTreeMap::from([(
            id,
            vlie_salsa::Compilation {
                target_platform: TargetPlatform::Native,
                ..Default::default()
            },
        )]),
    );
    db.db_mut().set_file_compilations(table);
    assert_eq!(target_platform_of(db.db(), file), TargetPlatform::Native);
}

/// Options reach a file by its id, so one the database holds no text for
/// reads the settings of its compilation all the same.
#[test]
fn a_file_without_text_reads_its_compilations_settings() {
    use std::collections::BTreeMap;
    use vlie_core::{JavaAnnotationKind, JavaAnnotationReportLevel};

    let mut db = vlie_test_mocks::TestDb::new();
    let (_, held) = db.add_kotlin("fun f() {}");
    let (unheld, unassigned) = (vlie_salsa::FileId::new(50), vlie_salsa::FileId::new(51));
    let id = compilation("app", "main");
    let arguments = [
        "-Xjsr305=strict",
        "-P",
        "plugin:org.jetbrains.kotlin.samWithReceiver:annotation=a.Receiver",
    ]
    .map(str::to_owned);
    let options = vlie_salsa::Compilation {
        kotlinc: Some(Arc::new(KotlincOptions::parse(&arguments))),
        ..Default::default()
    };
    let table = vlie_salsa::FileCompilations::new(
        db.db(),
        BTreeMap::from([(held, id.clone()), (unheld, id.clone())]),
        BTreeMap::from([(id, options)]),
    );
    db.db_mut().set_file_compilations(table);

    let level = |file| {
        java_nullability_settings_of(db.db(), file).report_level_for(
            "javax.annotation.ParametersAreNonnullByDefault",
            JavaAnnotationKind::Jsr305Qualifier,
            None,
        )
    };
    assert_eq!(level(unheld), JavaAnnotationReportLevel::Strict);
    assert_ne!(level(unassigned), JavaAnnotationReportLevel::Strict);
    assert_eq!(
        java_nullability_settings_of(db.db(), unheld),
        java_nullability_settings_of(db.db(), held)
    );
    for file in [held, unheld] {
        assert_eq!(
            sam_with_receiver_annotations_of(db.db(), file),
            ["a.Receiver"]
        );
    }
    assert!(sam_with_receiver_annotations_of(db.db(), unassigned).is_empty());
}

/// With no compilation table a compilation reads only its own internals, and
/// with one, those of its friends and of what it refines, also where those
/// edges run in a circle.
#[test]
fn a_compilation_reads_the_internals_its_table_grants() {
    use std::collections::BTreeMap;

    let mut db = vlie_salsa::VlieDatabase::new();
    let ids = ["common", "jvm", "test", "friend", "stranger"].map(|name| compilation("app", name));
    let [common, jvm, test, friend, stranger] = &ids;
    assert!(can_read_internal_from(&db, jvm, jvm));
    assert!(!can_read_internal_from(&db, jvm, common));

    let compiled = |refines: &[&vlie_salsa::CompilationId],
                    friends: &[&vlie_salsa::CompilationId]| {
        vlie_salsa::Compilation {
            kmp_depends_on: refines.iter().map(|&id| id.clone()).collect(),
            friend_compilations: friends.iter().map(|&id| id.clone()).collect(),
            ..Default::default()
        }
    };
    let table = vlie_salsa::FileCompilations::new(
        &db,
        BTreeMap::new(),
        BTreeMap::from([
            (common.clone(), compiled(&[jvm], &[friend])),
            (jvm.clone(), compiled(&[common], &[])),
            (test.clone(), compiled(&[], &[jvm, test])),
            (friend.clone(), compiled(&[], &[stranger])),
        ]),
    );
    db.set_file_compilations(table);
    for (from, owner, expected) in [
        // What a source set refines lends it its own friends.
        (jvm, friend, true),
        (test, common, true),
        (test, friend, false),
        (jvm, stranger, false),
        (jvm, test, false),
        // A compilation the table has nothing on reads itself alone.
        (stranger, stranger, true),
        (stranger, jvm, false),
    ] {
        let found = can_read_internal_from(&db, from, owner);
        assert_eq!(found, expected, "{from:?} reads {owner:?}");
    }
}

/// Where either file has no compilation, the build module decides.
#[test]
fn internals_of_a_file_without_a_compilation_follow_the_build_module() {
    use std::collections::BTreeMap;

    let mut db = vlie_salsa::VlieDatabase::new();
    let [compiled, loose, other, unknown] = [0, 1, 2, 3].map(vlie_salsa::FileId::new);
    let table = vlie_salsa::FileCompilations::new(
        &db,
        BTreeMap::from([(compiled, compilation("app", "main"))]),
        BTreeMap::new(),
    );
    db.set_file_compilations(table);
    let modules = BTreeMap::from([
        (compiled, "app".into()),
        (loose, "app".into()),
        (other, "lib".into()),
    ]);
    let assignments = vlie_salsa::ModuleAssignments::new(&db, modules, BTreeMap::new());
    db.set_module_assignments(assignments);
    assert!(can_read_internal(&db, compiled, loose));
    assert!(can_read_internal(&db, loose, compiled));
    assert!(!can_read_internal(&db, compiled, other));
    assert!(!can_read_internal(&db, unknown, loose));
}
