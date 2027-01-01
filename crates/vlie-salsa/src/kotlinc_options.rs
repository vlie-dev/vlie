// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin options and directed source-set visibility for a compilation view.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::{
    FileId, JavaNullabilitySettings, KotlinCompilerVersion, KotlinFeatures, KotlinVersion,
    KotlincChange, TargetPlatform,
};

use crate::{Db, SourceFile};

/// A compiler plugin identifier or artifact and the options directed to it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct KotlinPluginConfig {
    /// Plugin id or classpath entry.
    pub id: SmolStr,
    /// Ordered option assignments, retaining repetitions.
    pub options: Vec<SmolStr>,
}

/// The effective invocation captured by the build for one source set.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct KotlincOptions {
    /// The version of the compiler the build runs, which no argument states:
    /// the Kotlin Gradle or Maven plugin's, or `None` where the build gives
    /// none.
    pub compiler_version: Option<KotlinCompilerVersion>,
    /// Kotlin language version.
    pub language_version: Option<KotlinVersion>,
    /// Available Kotlin API version.
    pub api_version: Option<KotlinVersion>,
    /// Target bytecode version.
    pub jvm_target: Option<SmolStr>,
    /// Target JDK API release (`-Xjdk-release=...`), when explicitly restricted.
    pub jdk_release: Option<u8>,
    /// Kotlin module name for JVM mangling.
    pub module_name: Option<SmolStr>,
    /// Opted-in marker annotations.
    pub opt_in: Vec<SmolStr>,
    /// Interface default method mode.
    pub jvm_default: Option<SmolStr>,
    /// Explicit API checking mode.
    pub explicit_api: Option<SmolStr>,
    /// Whether progressive behavior is enabled.
    pub progressive: bool,
    /// Whether `-Wextra` turns on the warnings kotlinc reports only under it
    /// and `-nowarn` does not silence every warning: the warnings kotlinc
    /// reports only under `-Wextra` run.
    pub extra_warnings: bool,
    /// Whether `-Xuse-fir-experimental-checkers` turns on the warnings only
    /// kotlinc's experimental checkers report, and `-nowarn` does not
    /// silence them.
    pub experimental_checkers: bool,
    /// Whether `-nowarn` silences kotlinc's warnings.
    pub nowarn: bool,
    /// Whether named context parameters are opted in.
    pub context_parameters: bool,
    /// Java nullability migration policy (`-Xjsr305=...`).
    pub jsr305: Vec<SmolStr>,
    /// JSpecify annotation mode (`-Xjspecify-annotations=...`).
    pub jspecify_annotations: Option<SmolStr>,
    /// Per-annotation or per-package nullability overrides
    /// (`-Xnullability-annotations=...`).
    pub nullability_annotations: Vec<SmolStr>,
    /// Archives or output directories granted internal access by kotlinc.
    pub friend_paths: Vec<std::path::PathBuf>,
    /// Effective feature switches.
    pub language_features: KotlinFeatures,
    /// Compiler plugins and options.
    pub plugins: Vec<KotlinPluginConfig>,
    /// Original argument vector including unknown switches.
    pub raw_args: Vec<String>,
}

impl KotlincOptions {
    /// Parse split and inline arguments without executing compiler plugins.
    pub fn parse(args: &[String]) -> Self {
        let language_features = KotlinFeatures::from_compiler_args(args);
        let mut result = Self {
            raw_args: args.to_vec(),
            language_features,
            extra_warnings: vlie_common::kotlinc_extra_warnings(args)
                && !args.iter().any(|arg| arg == "-nowarn"),
            experimental_checkers: vlie_common::kotlinc_experimental_checkers(args)
                && !args.iter().any(|arg| arg == "-nowarn"),
            nowarn: args.iter().any(|arg| arg == "-nowarn"),
            context_parameters: language_features.explicitly_enabled("ContextParameters"),
            ..Self::default()
        };
        let mut words = args.iter().map(String::as_str).peekable();
        while let Some(word) = words.next() {
            let (flag, inline) = word
                .split_once('=')
                .map_or((word, None), |(f, v)| (f, Some(v)));
            let mut value = || inline.or_else(|| words.next_if(|v| !v.starts_with('-')));
            match flag {
                "-language-version" => {
                    result.language_version = value().and_then(KotlinVersion::of_release);
                }
                "-api-version" => result.api_version = value().and_then(KotlinVersion::of_release),
                "-module-name" => result.module_name = value().map(Into::into),
                "-jvm-target" => result.jvm_target = value().map(Into::into),
                "-Xjdk-release" => {
                    result.jdk_release = value().and_then(parse_jdk_release);
                }
                "-Xjvm-default" | "-jvm-default" => result.jvm_default = value().map(Into::into),
                "-Xexplicit-api" => {
                    if let Some(mode @ ("strict" | "warning" | "disable")) = value() {
                        result.explicit_api = Some(mode.into());
                    }
                }
                "-progressive" => result.progressive = true,
                "-Xjsr305" | "-Xjsr305-annotations" => {
                    result.jsr305.extend(
                        value()
                            .into_iter()
                            .flat_map(|v| v.split(','))
                            .filter(|s| !s.is_empty())
                            .map(SmolStr::new),
                    );
                }
                "-Xjspecify-annotations" => {
                    if let Some(mode) = value() {
                        result.jspecify_annotations = Some(SmolStr::new(mode));
                    }
                }
                "-Xnullability-annotations" => {
                    result.nullability_annotations.extend(
                        value()
                            .into_iter()
                            .flat_map(|v| v.split(','))
                            .filter(|s| !s.is_empty())
                            .map(SmolStr::new),
                    );
                }
                "-Xfriend-paths" => {
                    if let Some(paths) = value() {
                        result.friend_paths.extend(
                            paths
                                .split(',')
                                .filter(|p| !p.is_empty())
                                .map(std::path::PathBuf::from),
                        );
                    }
                }
                "-opt-in" | "-Xopt-in" => result.opt_in.extend(
                    value()
                        .into_iter()
                        .flat_map(|v| v.split(','))
                        .filter(|s| !s.is_empty())
                        .map(SmolStr::new),
                ),
                "-Xplugin" => {
                    for path in value()
                        .into_iter()
                        .flat_map(|v| v.split(','))
                        .filter(|p| !p.is_empty())
                    {
                        result.plugin(path);
                    }
                }
                "-P" => {
                    if let Some((id, option)) = value()
                        .and_then(|s| s.strip_prefix("plugin:"))
                        .and_then(|s| s.split_once(':'))
                    {
                        result.plugin(id).options.push(option.into());
                    }
                }
                _ => {}
            }
        }
        result
    }

    /// Effective Java nullability annotation settings at `language_version`.
    pub fn java_nullability_settings(
        &self,
        language_version: KotlinVersion,
    ) -> JavaNullabilitySettings {
        JavaNullabilitySettings::from_options(
            language_version,
            &self.jsr305,
            self.jspecify_annotations.as_deref(),
            &self.nullability_annotations,
        )
    }

    /// The annotations the assignment compiler plugin is configured with:
    /// it turns `=` on a `val` of an annotated class into a call of
    /// `assign`. Empty where the plugin isn't configured.
    pub fn assignment_annotations(&self) -> impl Iterator<Item = &str> {
        self.plugin_annotations("org.jetbrains.kotlin.assignment")
    }

    /// The annotations the `sam-with-receiver` compiler plugin is configured
    /// with: a lambda for a functional interface that has one takes its first
    /// parameter as the receiver. Empty where the plugin isn't configured.
    pub fn sam_with_receiver_annotations(&self) -> impl Iterator<Item = &str> {
        self.plugin_annotations("org.jetbrains.kotlin.samWithReceiver")
    }

    /// The values of the option `annotation` of the plugin `id`. `kotlinc`
    /// gives a plugin only the options under its exact id.
    fn plugin_annotations(&self, id: &str) -> impl Iterator<Item = &str> {
        self.plugins
            .iter()
            .filter(move |plugin| plugin.id == id)
            .flat_map(|plugin| &plugin.options)
            .filter_map(|option| option.strip_prefix("annotation="))
            .filter(|annotation| !annotation.is_empty())
    }

    /// Include a compiler plugin enabled directly by a build tool.
    pub fn activate_plugin(&mut self, id: &str) {
        self.plugin(id);
    }

    fn plugin(&mut self, id: &str) -> &mut KotlinPluginConfig {
        let i = self
            .plugins
            .iter()
            .position(|p| p.id == id)
            .unwrap_or_else(|| {
                self.plugins.push(KotlinPluginConfig {
                    id: id.into(),
                    options: Vec::new(),
                });
                self.plugins.len() - 1
            });
        &mut self.plugins[i]
    }
}

/// Kotlin invocation of the file's own compilation.
pub fn kotlinc_options_of(db: &dyn Db, file: FileId) -> Option<Arc<KotlincOptions>> {
    let table = db.file_compilations()?;
    compilation_options(db, table, file)
}

/// Effective Kotlin API version for `file`: `-api-version` from its
/// compilation's kotlinc invocation when set, else its Kotlin language
/// version (kotlinc's default).
pub fn kotlin_api_version(db: &dyn Db, file: FileId) -> KotlinVersion {
    kotlinc_options_of(db, file)
        .and_then(|options| options.api_version)
        .unwrap_or_else(|| crate::resolve_target_versions(db, file).kotlin)
}

/// Effective Java nullability annotation settings for `file`'s compilation.
/// Inference asks for them at each Java member a Kotlin file reads, so a file
/// in the database reads the compiler's options once.
pub fn java_nullability_settings_of(db: &dyn Db, file: FileId) -> Arc<JavaNullabilitySettings> {
    match db.lookup_file(file) {
        Some(source) => source_java_nullability_settings(db, source),
        None => Arc::new(read_java_nullability_settings(db, file)),
    }
}

#[salsa::tracked(returns(clone))]
fn source_java_nullability_settings(
    db: &dyn Db,
    source: SourceFile,
) -> Arc<JavaNullabilitySettings> {
    Arc::new(read_java_nullability_settings(db, source.file_id(db)))
}

fn read_java_nullability_settings(db: &dyn Db, file: FileId) -> JavaNullabilitySettings {
    let versions = crate::resolve_target_versions(db, file);
    let settings = match kotlinc_options_of(db, file) {
        Some(options) => options.java_nullability_settings(versions.kotlin),
        None => JavaNullabilitySettings::for_version(versions.kotlin),
    };
    JavaNullabilitySettings {
        mutability_annotations: versions.kotlinc_has(KotlincChange::JavaMutabilityAnnotations),
        jakarta_annotations: versions.kotlinc_has(KotlincChange::JakartaAnnotations),
        vertx_annotations: versions.kotlinc_has(KotlincChange::VertxAnnotations),
        agreeing_scope_defaults: versions.kotlinc_has(KotlincChange::JavaScopeDefaults),
        ..settings
    }
}

/// Annotation FQNs configured for the `sam-with-receiver` compiler plugin on
/// `file`'s compilation.
pub fn sam_with_receiver_annotations_of(db: &dyn Db, file: FileId) -> Vec<SmolStr> {
    kotlinc_options_of(db, file)
        .map(|options| {
            options
                .sam_with_receiver_annotations()
                .map(SmolStr::new)
                .collect()
        })
        .unwrap_or_default()
}

#[salsa::tracked(returns(clone))]
fn compilation_options(
    db: &dyn Db,
    table: crate::FileCompilations,
    file: FileId,
) -> Option<Arc<KotlincOptions>> {
    table
        .compilations(db)
        .get(table.by_file(db).get(&file)?)?
        .kotlinc
        .clone()
}

/// Unassigned sources follow the conventional JVM defaults.
pub fn target_platform_of(db: &dyn Db, file: FileId) -> TargetPlatform {
    db.file_compilations()
        .and_then(|table| {
            table
                .compilations(db)
                .get(table.by_file(db).get(&file)?)
                .map(|c| c.target_platform)
        })
        .unwrap_or_default()
}

/// A compilation inherits the direct friends of every source set it refines.
/// An ordinary dependency or a friend's friend confers no such access.
pub fn can_read_internal(db: &dyn Db, from: FileId, owner: FileId) -> bool {
    if let Some(table) = db.file_compilations()
        && let (Some(from), Some(owner)) =
            (table.by_file(db).get(&from), table.by_file(db).get(&owner))
    {
        return can_read_internal_from(db, from, owner);
    }
    db.module_assignments()
        .is_none_or(|modules| modules.module_of(db, from) == modules.module_of(db, owner))
}

/// Check internal access when the requester is a classpath view without a file.
pub fn can_read_internal_from(
    db: &dyn Db,
    from: &crate::CompilationId,
    owner: &crate::CompilationId,
) -> bool {
    let Some(table) = db.file_compilations() else {
        return from == owner;
    };
    let graph = table.compilations(db);
    // A friend grants its refined declarations, but not its own friends.
    let mut pending = vec![(from, true)];
    let mut seen = FxHashSet::default();
    while let Some((id, follow_friends)) = pending.pop() {
        if id == owner {
            return true;
        }
        if seen.insert((id, follow_friends))
            && let Some(c) = graph.get(id)
        {
            if follow_friends {
                pending.extend(c.friend_compilations.iter().map(|friend| (friend, false)));
            }
            pending.extend(
                c.kmp_depends_on
                    .iter()
                    .map(|parent| (parent, follow_friends)),
            );
        }
    }
    false
}

/// Parses kotlinc's `-Xjdk-release` value into a Java feature release.
///
/// Kotlinc accepts the `1.N` spelling only for legacy releases (`1.6`, `1.7`,
/// `1.8`) and bare integer feature numbers for Java 6 and later.
fn parse_jdk_release(value: &str) -> Option<u8> {
    match value {
        "1.6" => Some(6),
        "1.7" => Some(7),
        "1.8" => Some(8),
        _ => value.parse::<u8>().ok().filter(|&v| v >= 6),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacing_an_invocation_invalidates_features_without_a_source_edit() {
        use salsa::Setter;
        use std::collections::BTreeMap;
        let mut fixture = crate::TestDb::new();
        let (_, file) = fixture.add_kotlin("context(c: String) fun read() = c");
        fixture.seal_workspace();
        let id = crate::CompilationId {
            module: "app".into(),
            name: "main".into(),
        };
        let invocation = |args: &[String]| {
            BTreeMap::from([(
                id.clone(),
                crate::Compilation {
                    kotlinc: Some(Arc::new(KotlincOptions::parse(args))),
                    ..Default::default()
                },
            )])
        };
        let table =
            crate::FileCompilations::builder(BTreeMap::from([(file, id.clone())]), invocation(&[]))
                .new(fixture.db());
        fixture.db_mut().set_file_compilations(table);
        let enabled = |db: &dyn Db| {
            crate::resolve_target_versions(db, file)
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
        use vlie_common::{KotlinCompilerVersion, KotlincChange};
        let mut fixture = crate::TestDb::new();
        let (_, file) = fixture.add_kotlin("fun read() = 1");
        fixture.seal_workspace();
        let id = crate::CompilationId {
            module: "app".into(),
            name: "main".into(),
        };
        let mut compile = |release: Option<&str>| {
            let options = KotlincOptions {
                compiler_version: release.and_then(KotlinCompilerVersion::of_release),
                ..KotlincOptions::parse(&["-language-version".into(), "2.2".into()])
            };
            let table = crate::FileCompilations::new(
                fixture.db(),
                BTreeMap::from([(file, id.clone())]),
                BTreeMap::from([(
                    id.clone(),
                    crate::Compilation {
                        kotlinc: Some(Arc::new(options)),
                        ..Default::default()
                    },
                )]),
            );
            fixture.db_mut().set_file_compilations(table);
            let versions = crate::resolve_target_versions(fixture.db(), file);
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
        assert!(options.context_parameters);
        assert_eq!(options.plugins[0].options, ["key=a=b"]);
        let java = crate::JavacOptions::parse(&["-Xplugin:ErrorProne -Xep:NullAway:ERROR".into()]);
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
        use vlie_common::{JavaAnnotationKind, JavaAnnotationReportLevel, Language};

        let logs = Arc::new(parking_lot::Mutex::new(None));
        let mut db = crate::TestDb::with_logs(Arc::clone(&logs));
        let files = ["modA/A.kt", "modB/B.kt"]
            .map(|path| db.add_file_at(path, "fun f() {}", Language::Kotlin).0);
        let ids = files.map(|file| file.file_id(db.db()));
        let compilations = ["modA", "modB"].map(|module| crate::CompilationId {
            module: SmolStr::new(module),
            name: SmolStr::new("main"),
        });
        let set_options = |db: &mut crate::TestDb, arguments: [&str; 2]| {
            let by_file = BTreeMap::from_iter(ids.into_iter().zip(compilations.clone()));
            let options = arguments.map(|argument| crate::Compilation {
                kotlinc: Some(Arc::new(KotlincOptions::parse(&[argument.to_owned()]))),
                ..crate::Compilation::default()
            });
            let by_id = BTreeMap::from_iter(compilations.clone().into_iter().zip(options));
            let table = crate::FileCompilations::new(db.db(), by_file, by_id);
            db.db_mut().set_file_compilations(table);
        };
        // The level each file gives a JSR-305 qualifier over three reads, and
        // how many times the options were read for it.
        let read = |db: &crate::TestDb| {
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
            .to(crate::SourceText::loaded("fun g() {}"));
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

        let mut fixture = crate::TestDb::new();
        let (_, file) = fixture.add_kotlin("fun f() {}");
        fixture.seal_workspace();

        assert_eq!(
            kotlin_api_version(fixture.db(), file),
            KotlinVersion::LATEST
        );

        let versions = crate::LanguageVersions::new(
            fixture.db(),
            BTreeMap::new(),
            vlie_common::TargetVersions {
                kotlin: KotlinVersion::V2_2,
                ..vlie_common::TargetVersions::default()
            },
        );
        fixture.db_mut().set_language_versions(versions);
        assert_eq!(kotlin_api_version(fixture.db(), file), KotlinVersion::V2_2);

        let id = crate::CompilationId {
            module: "app".into(),
            name: "main".into(),
        };
        let compilation = |args: &[&str]| {
            let owned: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
            BTreeMap::from([(
                id.clone(),
                crate::Compilation {
                    kotlinc: Some(Arc::new(KotlincOptions::parse(&owned))),
                    ..Default::default()
                },
            )])
        };
        let table = crate::FileCompilations::builder(
            BTreeMap::from([(file, id.clone())]),
            compilation(&["-language-version", "2.2", "-api-version", "2.0"]),
        )
        .new(fixture.db());
        fixture.db_mut().set_file_compilations(table);
        assert_eq!(kotlin_api_version(fixture.db(), file), KotlinVersion::V2_0);
        assert_eq!(
            crate::resolve_target_versions(fixture.db(), file).kotlin,
            KotlinVersion::V2_2
        );

        table
            .set_compilations(fixture.db_mut())
            .to(compilation(&["-language-version", "2.3"]));
        assert_eq!(kotlin_api_version(fixture.db(), file), KotlinVersion::V2_3);
    }

    #[test]
    fn empty_comma_items_jsr305_aliases_and_explicit_api_operands_are_handled() {
        use vlie_common::{JavaAnnotationKind, JavaAnnotationReportLevel};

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
        assert!(missing.progressive);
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

        let mut db = crate::TestDb::new();
        let (_, f_common) = db.add_kotlin("internal class C");
        let (_, f_main) = db.add_kotlin("internal class M");
        let (_, f_test) = db.add_kotlin("class T");
        let (_, f_other) = db.add_kotlin("class O");

        // Without FileCompilations, falls back to ModuleAssignments (or true if unset).
        assert!(can_read_internal(db.db(), f_test, f_main));
        let assignments = crate::ModuleAssignments::new(
            db.db(),
            BTreeMap::from([(f_main, "m1".into()), (f_other, "m2".into())]),
            BTreeMap::new(),
        );
        db.db_mut().set_module_assignments(assignments);
        assert!(!can_read_internal(db.db(), f_main, f_other));

        let cid = |name: &str| crate::CompilationId {
            module: "app".into(),
            name: name.into(),
        };
        let common = cid("commonMain");
        let main = cid("jvmMain");
        let test = cid("jvmTest");
        let friend_of_friend = cid("extra");
        let table = crate::FileCompilations::new(
            db.db(),
            BTreeMap::from([
                (f_common, common.clone()),
                (f_main, main.clone()),
                (f_test, test.clone()),
                (f_other, friend_of_friend.clone()),
            ]),
            BTreeMap::from([
                (common.clone(), crate::Compilation::default()),
                (
                    main.clone(),
                    crate::Compilation {
                        kmp_depends_on: vec![common],
                        friend_compilations: vec![friend_of_friend.clone()],
                        ..Default::default()
                    },
                ),
                (
                    test,
                    crate::Compilation {
                        friend_compilations: vec![main],
                        ..Default::default()
                    },
                ),
                (friend_of_friend, crate::Compilation::default()),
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

        let mut db = crate::TestDb::new();
        let (_, file) = db.add_kotlin("class A");
        assert_eq!(target_platform_of(db.db(), file), TargetPlatform::Jvm);
        let id = crate::CompilationId {
            module: "m".into(),
            name: "native".into(),
        };
        let table = crate::FileCompilations::new(
            db.db(),
            BTreeMap::from([(file, id.clone())]),
            BTreeMap::from([(
                id,
                crate::Compilation {
                    target_platform: TargetPlatform::Native,
                    ..Default::default()
                },
            )]),
        );
        db.db_mut().set_file_compilations(table);
        assert_eq!(target_platform_of(db.db(), file), TargetPlatform::Native);
    }
}
