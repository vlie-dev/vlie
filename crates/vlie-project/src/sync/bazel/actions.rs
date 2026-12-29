// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Configured JVM compiler action inputs from Bazel's action graph.

use std::collections::BTreeMap;
use std::path::Path;

use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

use crate::sync::options::SyncError;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActionGraph {
    #[serde(default)]
    targets: Vec<ActionTarget>,
    #[serde(default)]
    actions: Vec<Action>,
    #[serde(default)]
    configuration: Vec<Configuration>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Configuration {
    id: u32,
    #[serde(default)]
    is_tool: bool,
}

#[derive(Deserialize)]
struct ActionTarget {
    id: u32,
    label: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Action {
    target_id: u32,
    #[serde(default)]
    configuration_id: u32,
    mnemonic: String,
    #[serde(default)]
    arguments: Vec<String>,
    #[serde(default)]
    param_files: Vec<ParamFile>,
}

#[derive(Deserialize)]
struct ParamFile {
    #[serde(default)]
    arguments: Vec<String>,
}

#[derive(Deserialize)]
struct PluginPayload {
    #[serde(default)]
    plugins: Vec<Plugin>,
}

#[derive(Deserialize)]
struct Plugin {
    id: String,
    #[serde(default)]
    classpath: Vec<String>,
    #[serde(default)]
    options: Vec<PluginOption>,
    #[serde(default)]
    phases: Vec<String>,
}

#[derive(Deserialize)]
struct PluginOption {
    key: String,
    value: String,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub(super) struct TargetActions {
    pub(super) kotlin: Option<CompilerInputs>,
    pub(super) java: Option<CompilerInputs>,
    pub(super) kapt: Option<CompilerInputs>,
    pub(super) ksp: Option<CompilerInputs>,
    pub(super) ksp2: Option<CompilerInputs>,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub(super) struct CompilerInputs {
    flags: BTreeMap<String, Vec<String>>,
}

impl CompilerInputs {
    fn parse(arguments: impl Iterator<Item = String>, java: bool) -> Self {
        let mut flags = BTreeMap::<String, Vec<String>>::new();
        let mut flag = String::new();
        for arg in arguments {
            if arg.starts_with("--")
                && !arg.contains('=')
                && arg != "--"
                && !(java && flag == "--javacopts")
            {
                flag = arg;
            } else if arg == "--" {
                flag.clear();
            } else if !flag.is_empty() {
                flags.entry(flag.clone()).or_default().push(arg);
            }
        }
        Self { flags }
    }

    pub(super) fn values(&self, flag: &str) -> &[String] {
        self.flags.get(flag).map_or(&[], Vec::as_slice)
    }

    pub(super) fn kotlin_args(&self, execution_root: &Path) -> Result<Vec<String>, SyncError> {
        let mut args = Vec::new();
        for (flag, option) in [
            ("--kotlin_jvm_target", "-jvm-target"),
            ("--kotlin_api_version", "-api-version"),
            ("--kotlin_language_version", "-language-version"),
            ("--kotlin_module_name", "-module-name"),
        ] {
            if let Some(value) = self.values(flag).first() {
                args.extend([option.to_owned(), value.clone()]);
            }
        }
        let absolute = |path: &str| {
            super::model::slash_string(&super::model::resolve_execroot_path(execution_root, path))
        };
        let friends = self.values("--kotlin_friend_paths");
        if !friends.is_empty() {
            args.push(format!(
                "-Xfriend-paths={}",
                friends
                    .iter()
                    .map(|p| absolute(p))
                    .collect::<Vec<_>>()
                    .join(",")
            ));
        }
        args.extend_from_slice(self.values("--kotlin_passthrough_flags"));
        for path in self.values("--compiler_plugin_classpath") {
            args.push(format!("-Xplugin={}", absolute(path)));
        }
        for option in self.values("--compiler_plugin_options") {
            args.extend(["-P".to_owned(), format!("plugin:{option}")]);
        }
        for payload in self.values("--plugins_payload") {
            let payload: PluginPayload = serde_json::from_str(payload).map_err(|err| {
                SyncError::ParseError(format!("invalid Kotlin plugin payload: {err}"))
            })?;
            for plugin in payload.plugins {
                if !plugin
                    .phases
                    .iter()
                    .any(|phase| phase == "PLUGIN_PHASE_COMPILE")
                {
                    continue;
                }
                for path in plugin.classpath {
                    args.push(format!("-Xplugin={}", absolute(&path)));
                }
                for option in plugin.options {
                    args.extend([
                        "-P".to_owned(),
                        format!("plugin:{}:{}={}", plugin.id, option.key, option.value),
                    ]);
                }
            }
        }
        Ok(args)
    }
}

pub(super) fn parse_actions(bytes: &[u8]) -> Result<FxHashMap<String, TargetActions>, SyncError> {
    let mut graph: ActionGraph = serde_json::from_slice(bytes)
        .map_err(|err| SyncError::ParseError(format!("invalid Bazel action graph: {err}")))?;
    let labels: FxHashMap<_, _> = graph.targets.into_iter().map(|t| (t.id, t.label)).collect();
    let tool_configurations: rustc_hash::FxHashSet<_> = graph
        .configuration
        .into_iter()
        .filter(|c| c.is_tool)
        .map(|c| c.id)
        .collect();
    // A target can also appear in the graph as a build tool. Prefer its
    // target-configuration compilation when both configurations exist.
    graph
        .actions
        .sort_by_key(|action| tool_configurations.contains(&action.configuration_id));
    let mut result = FxHashMap::<String, TargetActions>::default();
    let mut selected_configuration = FxHashMap::default();
    for action in graph.actions {
        let Some(label) = labels.get(&action.target_id) else {
            continue;
        };
        if !matches!(
            action.mnemonic.as_str(),
            "KotlinCompile" | "KotlinKapt" | "KotlinKsp" | "KotlinKsp2" | "Javac"
        ) {
            continue;
        }
        let selected = selected_configuration
            .entry(label.clone())
            .or_insert(action.configuration_id);
        if *selected != action.configuration_id {
            continue;
        }
        let target = result.entry(label.clone()).or_default();
        let slot = match action.mnemonic.as_str() {
            "KotlinCompile" => &mut target.kotlin,
            "KotlinKapt" => &mut target.kapt,
            "KotlinKsp" => &mut target.ksp,
            "KotlinKsp2" => &mut target.ksp2,
            "Javac" => &mut target.java,
            _ => continue,
        };
        let java = action.mnemonic == "Javac";
        let inputs = CompilerInputs::parse(
            action.arguments.into_iter().chain(
                action
                    .param_files
                    .into_iter()
                    .flat_map(|file| file.arguments),
            ),
            java,
        );
        if slot.is_none() {
            *slot = Some(inputs);
        }
    }
    Ok(result)
}
