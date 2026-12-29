// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Configured JVM compiler action inputs from Bazel's action graph
//! (REQ-9520, REQ-9522).

use std::collections::BTreeMap;
use std::path::Path;

use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};

use super::model::AspectTarget;
use crate::sync::options::SyncError;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawGraph {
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
#[serde(rename_all = "camelCase")]
struct ParamFile {
    #[serde(default)]
    exec_path: String,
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
    #[serde(default)]
    value: String,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub(super) struct TargetActions {
    pub(super) kotlin: Option<CompilerInputs>,
    pub(super) java: Option<CompilerInputs>,
    pub(super) kapt: Option<CompilerInputs>,
    pub(super) ksp: Option<CompilerInputs>,
    pub(super) ksp2: Option<CompilerInputs>,
    /// Outputs of Javac actions that compile none of the target's sources,
    /// such as Android resource compilation.
    #[serde(default)]
    pub(super) auxiliary_outputs: Vec<String>,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub(super) struct CompilerInputs {
    flags: BTreeMap<String, Vec<String>>,
}

impl CompilerInputs {
    fn parse<'a>(arguments: impl Iterator<Item = &'a str>, java: bool) -> Self {
        let mut flags = BTreeMap::<String, Vec<String>>::new();
        let mut flag = String::new();
        for arg in arguments {
            if arg == "--" {
                flag.clear();
            } else if java && flag == "--javacopts" {
                // JavaBuilder terminates this list with a standalone `--`.
                flags.entry(flag.clone()).or_default().push(arg.to_owned());
            } else if arg.starts_with("--") {
                if let Some((name, value)) = arg.split_once('=') {
                    name.clone_into(&mut flag);
                    flags
                        .entry(flag.clone())
                        .or_default()
                        .push(value.to_owned());
                } else {
                    arg.clone_into(&mut flag);
                }
            } else if !flag.is_empty() {
                flags.entry(flag.clone()).or_default().push(arg.to_owned());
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
        for flag in self.values("--kotlin_passthrough_flags") {
            args.push(match flag.split_once('=') {
                Some((name @ ("-Xplugin" | "-Xfriend-paths"), paths)) => {
                    let paths: Vec<_> = paths
                        .split(',')
                        .filter(|path| !path.is_empty())
                        .map(absolute)
                        .collect();
                    format!("{name}={}", paths.join(","))
                }
                _ => flag.clone(),
            });
        }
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

impl Action {
    /// The arguments with each referenced parameter file expanded in place.
    fn expanded_arguments(&self) -> impl Iterator<Item = &str> {
        let referenced = |arg: &str| {
            let path = arg
                .strip_prefix('@')
                .or_else(|| arg.strip_prefix("--flagfile="))?;
            self.param_files.iter().position(|file| file.exec_path == path)
        };
        let used: FxHashSet<usize> = self
            .arguments
            .iter()
            .filter_map(|arg| referenced(arg))
            .collect();
        let inline = self.arguments.iter().flat_map(move |arg| {
            match referenced(arg) {
                Some(index) => self.param_files[index].arguments.as_slice(),
                None => std::slice::from_ref(arg),
            }
        });
        let rest = self
            .param_files
            .iter()
            .enumerate()
            .filter(move |(index, _)| !used.contains(index))
            .flat_map(|(_, file)| &file.arguments);
        inline.chain(rest).map(String::as_str)
    }
}

struct ParsedAction {
    configuration_id: u32,
    is_tool: bool,
    mnemonic: String,
    inputs: CompilerInputs,
}

impl ParsedAction {
    fn outputs(&self) -> impl Iterator<Item = &String> {
        ["--output", "--abi_jar", "--generated_java_srcjar"]
            .into_iter()
            .flat_map(|flag| self.inputs.values(flag))
    }
}

/// The compiler actions of an action graph, by target label.
pub(super) struct ActionGraph(FxHashMap<String, Vec<ParsedAction>>);

impl ActionGraph {
    /// The compiler actions of one configured target.
    pub(super) fn actions_for(&self, target: &AspectTarget) -> TargetActions {
        let mut result = TargetActions::default();
        let Some(actions) = self.0.get(&target.label) else {
            return result;
        };
        // A label can have actions in several configurations. Keep the ones
        // that write under the output root the aspect reported.
        let mut eligible: Vec<&ParsedAction> = actions
            .iter()
            .filter(|action| {
                target.output_root.is_empty()
                    || action.outputs().next().is_none()
                    || action
                        .outputs()
                        .any(|path| Path::new(path).starts_with(&target.output_root))
            })
            .collect();
        // A target can also appear in the graph as a build tool. Prefer its
        // target-configuration compilation when both configurations exist.
        eligible.sort_by_key(|action| (action.outputs().next().is_none(), action.is_tool));
        let Some(configuration) = eligible.first().map(|action| action.configuration_id) else {
            return result;
        };
        eligible.retain(|action| action.configuration_id == configuration);
        let sources: FxHashSet<&str> = target
            .srcs
            .iter()
            .chain(&target.generated_srcs)
            .chain(&target.generated_srcjars)
            .map(|file| file.path.as_str())
            .chain(
                eligible
                    .iter()
                    .flat_map(|action| action.inputs.values("--generated_java_srcjar"))
                    .map(String::as_str),
            )
            .collect();
        let compiles_sources = |action: &ParsedAction| {
            ["--sources", "--source_jars"]
                .into_iter()
                .flat_map(|flag| action.inputs.values(flag))
                .any(|path| sources.contains(path.as_str()))
        };
        // Android resource compilation is another Javac action of the same
        // configured target.
        eligible.sort_by_key(|action| !compiles_sources(action));
        for action in eligible {
            let slot = match action.mnemonic.as_str() {
                "KotlinCompile" => &mut result.kotlin,
                "KotlinKapt" => &mut result.kapt,
                "KotlinKsp" => &mut result.ksp,
                "KotlinKsp2" => &mut result.ksp2,
                "Javac" if target.is_android() && !compiles_sources(action) => {
                    result
                        .auxiliary_outputs
                        .extend_from_slice(action.inputs.values("--output"));
                    continue;
                }
                "Javac" => &mut result.java,
                _ => continue,
            };
            if slot.is_none() {
                *slot = Some(action.inputs.clone());
            }
        }
        result
    }
}

pub(super) fn parse_actions(bytes: &[u8]) -> Result<ActionGraph, SyncError> {
    let graph: RawGraph = serde_json::from_slice(bytes)
        .map_err(|err| SyncError::ParseError(format!("invalid Bazel action graph: {err}")))?;
    let labels: FxHashMap<_, _> = graph.targets.into_iter().map(|t| (t.id, t.label)).collect();
    let tool_configurations: FxHashSet<_> = graph
        .configuration
        .into_iter()
        .filter(|c| c.is_tool)
        .map(|c| c.id)
        .collect();
    let mut result = FxHashMap::<String, Vec<ParsedAction>>::default();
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
        let inputs =
            CompilerInputs::parse(action.expanded_arguments(), action.mnemonic == "Javac");
        result.entry(label.clone()).or_default().push(ParsedAction {
            configuration_id: action.configuration_id,
            is_tool: tool_configurations.contains(&action.configuration_id),
            mnemonic: action.mnemonic,
            inputs,
        });
    }
    Ok(ActionGraph(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn java_builder_flags_expand_param_files_and_preserve_javac_options() {
        let action: Action = serde_json::from_value(json!({
            "targetId": 1,
            "mnemonic": "Javac",
            "arguments": ["builder", "--output=out.jar", "@first", "@empty",
                "--processorpath", "proc.jar", "@second"],
            "paramFiles": [
                {"execPath": "second", "arguments": ["--processors=P"]},
                {"execPath": "empty"},
                {"execPath": "first", "arguments": ["--sources", "A.java",
                    "--javacopts", "--source", "17", "--target=17", "--patch-module",
                    "m=patch.jar", "--add-opens", "m/p=ALL-UNNAMED", "-Xlint:all", "--"]},
            ],
        }))
        .unwrap();
        let inputs = CompilerInputs::parse(action.expanded_arguments(), true);
        assert_eq!(inputs.values("--output"), ["out.jar"]);
        assert_eq!(inputs.values("--sources"), ["A.java"]);
        assert_eq!(
            inputs.values("--javacopts"),
            [
                "--source",
                "17",
                "--target=17",
                "--patch-module",
                "m=patch.jar",
                "--add-opens",
                "m/p=ALL-UNNAMED",
                "-Xlint:all"
            ]
        );
        assert_eq!(inputs.values("--processorpath"), ["proc.jar"]);
        assert_eq!(inputs.values("--processors"), ["P"]);
    }

    #[test]
    fn android_actions_match_the_configuration_and_sources() {
        let targets: Vec<AspectTarget> = serde_json::from_value(json!([
            {"label": "//:lib", "kind": "android_library", "srcs": [{"path": "L.java"}],
                "output_root": "bazel-out/cfg/bin"},
            {"label": "//:lib", "kind": "android_library", "srcs": [{"path": "L.java"}],
                "output_root": "bazel-out/unbuilt/bin"},
        ]))
        .unwrap();
        let graph = json!({
            "targets": [{"id": 1, "label": "//:lib"}],
            "actions": [
                {"targetId": 1, "mnemonic": "Javac", "arguments": [
                    "--source_jars", "bazel-out/cfg/bin/R.srcjar",
                    "--output=bazel-out/cfg/bin/R.jar"]},
                {"targetId": 1, "mnemonic": "Javac", "arguments": [
                    "--sources", "L.java", "--output=bazel-out/cfg/bin/lib.jar"]},
            ],
        });
        let graph = parse_actions(&serde_json::to_vec(&graph).unwrap()).unwrap();
        let built = graph.actions_for(&targets[0]);
        assert_eq!(built.java.unwrap().values("--sources"), ["L.java"]);
        assert_eq!(built.auxiliary_outputs, ["bazel-out/cfg/bin/R.jar"]);
        assert!(graph.actions_for(&targets[1]).java.is_none());
    }
}
