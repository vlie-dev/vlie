// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Integration tests for Kotlin source-set `languageSettings` extraction,
//! opt-in deduplication, and module-default isolation in Gradle sync.

use vlie_fixtures::testing::lacks;

use super::sync_gradle;
use vlie_sync_core::SyncOptions;

fn effective_kotlin_args<'a>(
    module: &'a vlie_sync_core::ModuleConfig,
    compilation_name: &str,
) -> &'a [String] {
    let comp = module
        .compilations
        .iter()
        .find(|c| c.name == compilation_name)
        .unwrap_or_else(|| panic!("missing compilation {}:{compilation_name}", module.id));
    comp.kotlin_compiler_args.as_deref().unwrap_or_else(|| {
        module
            .compiler
            .as_ref()
            .map_or(&[], |c| c.kotlin_compiler_args.as_slice())
    })
}

/// Source-set `languageSettings` (opt-in markers, language/API versions,
/// progressive mode, and enabled language features) are captured for common
/// compilations both with and without a metadata compile task, deduplicated
/// across `compilerOptions.optIn`, `freeCompilerArgs` (`-opt-in=`,
/// `-Xopt-in=`, comma-separated, and split `-opt-in <marker>`), and
/// `languageSettings`, and never leaked to unrelated compilations.
#[test]
fn kmp_source_set_language_settings_reach_common_and_deduplicate_task_opt_ins() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    for path in [
        "no-task/src/commonMain/kotlin",
        "no-task/src/commonTest/kotlin",
        "no-task/src/jvmMain/kotlin",
        "no-task/src/jsMain/kotlin",
        "no-task/src/nativeMain/kotlin",
        "with-metadata-task/src/commonMain/kotlin",
    ] {
        std::fs::create_dir_all(root.join(path)).unwrap();
    }
    std::fs::write(
        root.join("settings.gradle"),
        "rootProject.name = 'kmp-lang-settings'\n\
         include ':no-task', ':with-metadata-task'\n",
    )
    .unwrap();
    std::fs::write(
        root.join("no-task/build.gradle"),
        r#"
        def source = { n, parents, settings ->
            new Expando(
                name: n,
                dependsOn: parents,
                languageSettings: settings,
                kotlin: new Expando(srcDirs: [file("src/$n/kotlin")])
            )
        }
        def commonMain = source('commonMain', [], new Expando(
            languageVersion: '2.1',
            apiVersion: '2.0',
            progressiveMode: true,
            enabledLanguageFeatures: ['ContextReceivers'] as LinkedHashSet,
            optInAnnotationsInUse: [
                'com.example.api.InternalApi',
                'kotlin.RequiresOptIn',
            ] as LinkedHashSet,
        ))
        def commonTest = source('commonTest', [], new Expando(
            optInAnnotationsInUse: ['com.example.TestOnlyOptIn'] as LinkedHashSet,
        ))
        def jvmMain = source('jvmMain', [commonMain], new Expando(
            optInAnnotationsInUse: [
                'com.example.api.InternalApi',
                'com.example.FromXOptIn',
                'com.example.CommaSecond',
                'com.example.SplitOptIn',
                'com.example.JvmOnlyOptIn',
            ] as LinkedHashSet,
        ))
        def jsMain = source('jsMain', [commonMain], new Expando(
            optInAnnotationsInUse: [] as LinkedHashSet,
        ))
        def nativeMain = source('nativeMain', [commonMain], null)

        def jvmTask = new Expando(compilerOptions: new Expando(
            optIn: [
                'com.example.api.InternalApi',
                'com.example.FromOptIn',
            ],
            freeCompilerArgs: [
                '-opt-in=com.example.api.InternalApi',
                '-Xopt-in=com.example.FromXOptIn,com.example.CommaSecond',
                '-opt-in',
                'com.example.SplitOptIn',
                '-Xjsr305=strict',
            ],
        ))
        def jsTask = new Expando(compilerOptions: new Expando(
            freeCompilerArgs: ['-Xir-per-module'],
        ))

        def jvmTarget = new Expando(platformType: 'jvm', compilations: [
            new Expando(defaultSourceSet: jvmMain, compileTaskProvider: jvmTask),
        ])
        def jsTarget = new Expando(platformType: 'js', compilations: [
            new Expando(defaultSourceSet: jsMain, compileTaskProvider: jsTask),
        ])
        def commonTarget = new Expando(platformType: 'common', compilations: [
            new Expando(defaultSourceSet: commonMain),
        ])
        extensions.add('kotlin', new Expando(
            kotlinPluginVersion: '2.1.20',
            targets: [commonTarget, jvmTarget, jsTarget],
            sourceSets: [commonMain, commonTest, jvmMain, jsMain, nativeMain],
        ))
        "#,
    )
    .unwrap();
    std::fs::write(
        root.join("with-metadata-task/build.gradle"),
        r#"
        def commonMain = new Expando(
            name: 'commonMain',
            dependsOn: [],
            languageSettings: new Expando(
                optInAnnotationsInUse: ['com.example.api.InternalApi'] as LinkedHashSet,
            ),
            kotlin: new Expando(srcDirs: [file('src/commonMain/kotlin')]),
        )
        def metadataTask = new Expando(compilerOptions: new Expando(
            optIn: [],
            freeCompilerArgs: ['-Xexpect-actual-classes'],
        ))
        def commonTarget = new Expando(platformType: 'common', compilations: [
            new Expando(defaultSourceSet: commonMain, compileTaskProvider: metadataTask),
        ])
        extensions.add('kotlin', new Expando(
            kotlinPluginVersion: '2.1.20',
            targets: [commonTarget],
            sourceSets: [commonMain],
        ))
        "#,
    )
    .unwrap();

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let model = sync_gradle(&root, &options).unwrap();
    let comp = |module_id: &str, name: &str| {
        model
            .modules
            .iter()
            .find(|m| m.id == module_id)
            .unwrap_or_else(|| panic!("missing module {module_id}"))
            .compilations
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("missing compilation {module_id}:{name}"))
    };

    let common_args = comp(":no-task", "commonMain")
        .kotlin_compiler_args
        .as_deref()
        .expect("commonMain should record languageSettings as kotlin_compiler_args");
    assert!(
        common_args.contains(&"-opt-in=com.example.api.InternalApi".to_owned()),
        "commonMain missing InternalApi opt-in: {common_args:?}"
    );
    assert!(
        common_args.contains(&"-opt-in=kotlin.RequiresOptIn".to_owned()),
        "commonMain missing RequiresOptIn opt-in: {common_args:?}"
    );
    assert!(
        common_args
            .windows(2)
            .any(|w| w == ["-language-version", "2.1"]),
        "commonMain missing -language-version 2.1: {common_args:?}"
    );
    assert!(
        common_args.windows(2).any(|w| w == ["-api-version", "2.0"]),
        "commonMain missing -api-version 2.0: {common_args:?}"
    );
    assert!(
        common_args.contains(&"-progressive".to_owned()),
        "commonMain missing -progressive: {common_args:?}"
    );
    assert!(
        common_args.contains(&"-XXLanguage:+ContextReceivers".to_owned()),
        "commonMain missing enabled language feature: {common_args:?}"
    );
    assert!(
        !common_args.contains(&"-opt-in=com.example.TestOnlyOptIn".to_owned()),
        "commonMain must not inherit commonTest opt-in: {common_args:?}"
    );
    assert!(
        !common_args.contains(&"-opt-in=com.example.JvmOnlyOptIn".to_owned()),
        "commonMain must not inherit jvmMain opt-in: {common_args:?}"
    );

    let common_test_args = comp(":no-task", "commonTest")
        .kotlin_compiler_args
        .as_deref()
        .expect("commonTest should record its own languageSettings");
    assert!(
        common_test_args.contains(&"-opt-in=com.example.TestOnlyOptIn".to_owned()),
        "commonTest missing TestOnlyOptIn: {common_test_args:?}"
    );
    assert!(
        !common_test_args.contains(&"-opt-in=com.example.api.InternalApi".to_owned()),
        "commonTest must not inherit commonMain opt-in: {common_test_args:?}"
    );
    assert!(
        !common_test_args.contains(&"-opt-in=com.example.JvmOnlyOptIn".to_owned()),
        "commonTest must not inherit jvmMain opt-in: {common_test_args:?}"
    );
    assert!(
        !common_test_args.contains(&"-progressive".to_owned()),
        "commonTest must not inherit commonMain progressiveMode: {common_test_args:?}"
    );

    let jvm_args = comp(":no-task", "jvmMain")
        .kotlin_compiler_args
        .as_deref()
        .expect("jvmMain should record task and source-set args");
    assert!(
        jvm_args.contains(&"-Xjsr305=strict".to_owned()),
        "jvmMain missing task freeCompilerArgs: {jvm_args:?}"
    );
    assert!(
        jvm_args.contains(&"-opt-in=com.example.FromOptIn".to_owned()),
        "jvmMain missing compilerOptions.optIn marker: {jvm_args:?}"
    );
    assert_eq!(
        jvm_args
            .iter()
            .filter(|arg| arg.as_str() == "-opt-in=com.example.api.InternalApi")
            .count(),
        1,
        "jvmMain must deduplicate InternalApi across compilerOptions.optIn, freeCompilerArgs, and languageSettings: {jvm_args:?}"
    );
    assert!(
        !jvm_args.contains(&"-opt-in=com.example.FromXOptIn".to_owned()),
        "jvmMain must not duplicate -Xopt-in= marker from freeCompilerArgs: {jvm_args:?}"
    );
    assert!(
        !jvm_args.contains(&"-opt-in=com.example.CommaSecond".to_owned()),
        "jvmMain must not duplicate comma-separated marker from freeCompilerArgs: {jvm_args:?}"
    );
    assert!(
        !jvm_args.contains(&"-opt-in=com.example.SplitOptIn".to_owned()),
        "jvmMain must not duplicate split -opt-in marker from freeCompilerArgs: {jvm_args:?}"
    );
    assert!(
        jvm_args.contains(&"-opt-in=com.example.JvmOnlyOptIn".to_owned()),
        "jvmMain missing JvmOnlyOptIn: {jvm_args:?}"
    );
    assert!(
        !jvm_args.contains(&"-opt-in=com.example.TestOnlyOptIn".to_owned()),
        "jvmMain must not inherit commonTest opt-in: {jvm_args:?}"
    );

    let js_args = comp(":no-task", "jsMain")
        .kotlin_compiler_args
        .as_deref()
        .expect("jsMain should record its task args");
    assert!(
        js_args.contains(&"-Xir-per-module".to_owned()),
        "jsMain missing task freeCompilerArgs: {js_args:?}"
    );
    assert!(
        !js_args.iter().any(|arg| arg.starts_with("-opt-in=")),
        "jsMain must not inherit opt-ins from other source sets: {js_args:?}"
    );

    assert!(
        comp(":no-task", "nativeMain")
            .kotlin_compiler_args
            .is_none(),
        "nativeMain with no task and no languageSettings should keep kotlin_compiler_args unset"
    );

    let metadata_args = comp(":with-metadata-task", "commonMain")
        .kotlin_compiler_args
        .as_deref()
        .expect("commonMain with metadata task should record both task and languageSettings args");
    assert!(
        metadata_args.contains(&"-Xexpect-actual-classes".to_owned()),
        "metadata commonMain missing task freeCompilerArgs: {metadata_args:?}"
    );
    assert!(
        metadata_args.contains(&"-opt-in=com.example.api.InternalApi".to_owned()),
        "metadata commonMain missing languageSettings opt-in: {metadata_args:?}"
    );
}

/// Single-target Kotlin source-set `languageSettings` stay local to their
/// declaring compilation and are never copied into `module.compiler` defaults,
/// while concrete `main` compile task arguments still populate module defaults.
#[test]
fn single_target_language_settings_stay_scoped_without_leaking_through_module_defaults() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    for path in [
        "taskless-single/src/main/kotlin",
        "taskless-single/src/test/kotlin",
        "tasked-single/src/main/kotlin",
        "tasked-single/src/test/kotlin",
    ] {
        std::fs::create_dir_all(root.join(path)).unwrap();
    }
    std::fs::write(
        root.join("settings.gradle"),
        "rootProject.name = 'single-target-lang-settings'\n\
         include ':taskless-single', ':tasked-single'\n",
    )
    .unwrap();
    std::fs::write(
        root.join("taskless-single/build.gradle"),
        r#"
        def mainSet = new Expando(
            name: 'main',
            dependsOn: [],
            languageSettings: new Expando(
                optInAnnotationsInUse: ['com.example.MainOnlyOptIn'] as LinkedHashSet,
            ),
            kotlin: new Expando(srcDirs: [file('src/main/kotlin')]),
        )
        def testSet = new Expando(
            name: 'test',
            dependsOn: [],
            languageSettings: new Expando(
                optInAnnotationsInUse: [] as LinkedHashSet,
            ),
            kotlin: new Expando(srcDirs: [file('src/test/kotlin')]),
        )
        extensions.add('kotlin', new Expando(
            kotlinPluginVersion: '2.1.20',
            sourceSets: [mainSet, testSet],
        ))
        "#,
    )
    .unwrap();
    std::fs::write(
        root.join("tasked-single/build.gradle"),
        r#"
        def mainSet = new Expando(
            name: 'main',
            dependsOn: [],
            languageSettings: new Expando(
                optInAnnotationsInUse: ['com.example.MainSourceSetOnly'] as LinkedHashSet,
            ),
            kotlin: new Expando(srcDirs: [file('src/main/kotlin')]),
        )
        def testSet = new Expando(
            name: 'test',
            dependsOn: [],
            languageSettings: new Expando(
                optInAnnotationsInUse: [] as LinkedHashSet,
            ),
            kotlin: new Expando(srcDirs: [file('src/test/kotlin')]),
        )
        tasks.register('compileKotlin') {
            ext.compilerOptions = new Expando(
                freeCompilerArgs: ['-Xjsr305=strict'],
            )
        }
        extensions.add('kotlin', new Expando(
            kotlinPluginVersion: '2.1.20',
            sourceSets: [mainSet, testSet],
        ))
        "#,
    )
    .unwrap();

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let model = sync_gradle(&root, &options).unwrap();
    let module = |id: &str| {
        model
            .modules
            .iter()
            .find(|m| m.id == id)
            .unwrap_or_else(|| panic!("missing module {id}"))
    };

    let taskless = module(":taskless-single");
    assert_eq!(
        effective_kotlin_args(taskless, "main"),
        ["-opt-in=com.example.MainOnlyOptIn"]
    );
    assert!(
        taskless
            .compiler
            .as_ref()
            .is_none_or(|c| c.kotlin_compiler_args.is_empty()),
        "taskless main must not populate module.compiler.kotlin_compiler_args: {:?}",
        taskless.compiler
    );
    assert!(
        effective_kotlin_args(taskless, "test").is_empty(),
        "taskless test must not inherit taskless main's languageSettings: {:?}",
        effective_kotlin_args(taskless, "test")
    );

    let tasked = module(":tasked-single");
    let tasked_main = effective_kotlin_args(tasked, "main");
    assert!(
        tasked_main.contains(&"-Xjsr305=strict".to_owned()),
        "tasked main missing task freeCompilerArgs: {tasked_main:?}"
    );
    assert!(
        tasked_main.contains(&"-opt-in=com.example.MainSourceSetOnly".to_owned()),
        "tasked main missing source-set opt-in: {tasked_main:?}"
    );
    let tasked_module_defaults = tasked
        .compiler
        .as_ref()
        .map_or(&[][..], |c| c.kotlin_compiler_args.as_slice());
    assert_eq!(
        tasked_module_defaults,
        ["-Xjsr305=strict"],
        "module defaults should keep main's concrete task args without source-set-only settings"
    );
    assert_eq!(
        effective_kotlin_args(tasked, "test"),
        ["-Xjsr305=strict"],
        "taskless test should inherit only main's task defaults, not main's source-set opt-in"
    );
}
