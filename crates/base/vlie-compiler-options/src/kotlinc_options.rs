// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pure parsing of `kotlinc` command-line options without Salsa queries.

use smol_str::SmolStr;
use vlie_core::{
    JavaNullabilitySettings, KotlinCompilerVersion, KotlinFeatures, KotlinVersion,
    kotlinc_arguments,
};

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
    /// Whether `-Wextra` turns on the warnings kotlinc reports only under it.
    pub extra_warnings: bool,
    /// Whether `-Xuse-fir-experimental-checkers` turns on experimental warnings.
    pub experimental_checkers: bool,
    /// Whether `-nowarn` silences kotlinc's warnings.
    pub nowarn: bool,
    /// Java nullability migration policy (`-Xjsr305=...`).
    pub jsr305: Vec<SmolStr>,
    /// JSpecify annotation mode (`-Xjspecify-annotations=...`).
    pub jspecify_annotations: Option<SmolStr>,
    /// Per-annotation or per-package nullability overrides.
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

/// Parses kotlinc's `-Xjdk-release` value into a Java feature release.
fn parse_jdk_release(value: &str) -> Option<u8> {
    match value {
        "1.6" => Some(6),
        "1.7" => Some(7),
        "1.8" => Some(8),
        _ => value.parse::<u8>().ok().filter(|&v| v >= 6),
    }
}

/// The items of a comma-separated value.
fn items(value: Option<&str>) -> impl Iterator<Item = &str> {
    value
        .into_iter()
        .flat_map(|value| value.split(','))
        .filter(|item| !item.is_empty())
}

impl KotlincOptions {
    /// Parse split and inline arguments without executing compiler plugins.
    ///
    /// [`kotlinc_arguments`] tells the arguments from their values. A later
    /// value replaces an earlier one, except for an argument that lists
    /// values, whose occurrences add up.
    pub fn parse(args: &[String]) -> Self {
        let mut result = Self {
            raw_args: args.to_vec(),
            language_features: KotlinFeatures::from_compiler_args(args),
            ..Self::default()
        };
        for argument in kotlinc_arguments(args) {
            let value = argument.value;
            match argument.flag {
                "-language-version" => {
                    result.language_version = value.and_then(KotlinVersion::of_release);
                }
                "-api-version" => result.api_version = value.and_then(KotlinVersion::of_release),
                "-module-name" => result.module_name = value.map(Into::into),
                "-jvm-target" => result.jvm_target = value.map(Into::into),
                "-Xjdk-release" => result.jdk_release = value.and_then(parse_jdk_release),
                "-Xjvm-default" | "-jvm-default" => result.jvm_default = value.map(Into::into),
                "-Xexplicit-api" => {
                    if let Some(mode @ ("strict" | "warning" | "disable")) = value {
                        result.explicit_api = Some(mode.into());
                    }
                }
                "-nowarn" => {
                    if let Some(value) = argument.switch_value() {
                        result.nowarn = value;
                    }
                }
                "-Wextra" => {
                    if let Some(value) = argument.switch_value() {
                        result.extra_warnings = value;
                    }
                }
                "-Xuse-fir-experimental-checkers" => {
                    if let Some(value) = argument.switch_value() {
                        result.experimental_checkers = value;
                    }
                }
                "-Xjsr305" | "-Xjsr305-annotations" => {
                    result.jsr305.extend(items(value).map(SmolStr::new));
                }
                "-Xjspecify-annotations" => {
                    result.jspecify_annotations = value.map(SmolStr::new);
                }
                "-Xnullability-annotations" => {
                    let annotations = items(value).map(SmolStr::new);
                    result.nullability_annotations.extend(annotations);
                }
                "-Xfriend-paths" => {
                    let paths = items(value).map(std::path::PathBuf::from);
                    result.friend_paths.extend(paths);
                }
                "-opt-in" | "-Xopt-in" => {
                    result.opt_in.extend(items(value).map(SmolStr::new));
                }
                "-Xplugin" => {
                    for path in items(value) {
                        result.plugin(path);
                    }
                }
                "-P" => {
                    for (id, option) in items(value)
                        .filter_map(|item| item.strip_prefix("plugin:")?.split_once(':'))
                    {
                        result.plugin(id).options.push(option.into());
                    }
                }
                _ => {}
            }
        }
        // kotlinc prints no warning under `-nowarn`.
        result.extra_warnings &= !result.nowarn;
        result.experimental_checkers &= !result.nowarn;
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

    /// The annotations the assignment compiler plugin is configured with.
    pub fn assignment_annotations(&self) -> impl Iterator<Item = &str> {
        self.plugin_annotations("org.jetbrains.kotlin.assignment")
    }

    /// The annotations the `sam-with-receiver` compiler plugin is configured with.
    pub fn sam_with_receiver_annotations(&self) -> impl Iterator<Item = &str> {
        self.plugin_annotations("org.jetbrains.kotlin.samWithReceiver")
    }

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
