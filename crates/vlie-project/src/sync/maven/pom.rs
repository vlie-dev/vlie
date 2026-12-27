// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maven effective-POM reactor model, dependencies, repositories, and JPMS metadata.

use std::path::{Path, PathBuf};

use super::super::config::{ModuleCoordinates, SourceRootConfig};
use super::ant::{
    SourceCopy, UnpackedArchive, parse_unpacked_archives, source_copies, xml_child_text,
};
use super::compiler::{
    JavaLevel, parse_project_model, parse_test_java_level, source_root_config_impl,
};
use super::extras::{ExtraCompileExecution, parse_compiler_extras};
use super::toolchain::{derive_gav_from_repository_path, toolchain_requirements};

/// A `<repository>` declared in an effective POM, preserved when materializing
/// missing external artifacts via a synthetic POM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MavenRepository {
    pub(super) id: String,
    pub(super) url: String,
    pub(super) releases_enabled: Option<bool>,
    pub(super) snapshots_enabled: Option<bool>,
}

/// A resolved `<dependency>` declared in a module's effective POM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PomDependency {
    pub(super) group: String,
    pub(super) artifact: String,
    pub(super) version: String,
    pub(super) kind: String,
    pub(super) classifier: Option<String>,
    pub(super) scope: String,
    pub(super) optional: bool,
    pub(super) system_path: Option<String>,
    pub(super) exclusions: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct MavenKotlin {
    pub(super) present: bool,
    pub(super) version: Option<String>,
    pub(super) language: Option<String>,
    pub(super) api: Option<String>,
    pub(super) args: Vec<String>,
    pub(super) plugin_ids: Vec<String>,
    pub(super) executions: [Option<Vec<String>>; 2],
}

fn kotlin_plugin_id(name: &str) -> &str {
    match name {
        "spring" | "all-open" => "org.jetbrains.kotlin.allopen",
        "jpa" | "no-arg" => "org.jetbrains.kotlin.noarg",
        "kotlinx-serialization" | "serialization" => "org.jetbrains.kotlinx.serialization",
        "sam-with-receiver" => "org.jetbrains.kotlin.samWithReceiver",
        "lombok" => "org.jetbrains.kotlin.lombok",
        _ => name,
    }
}

impl MavenKotlin {
    fn read(project: roxmltree::Node<'_, '_>, build: roxmltree::Node<'_, '_>) -> Self {
        let child_text = |parent: roxmltree::Node, name: &str| {
            parent
                .children()
                .find(|n| n.has_tag_name(name))
                .and_then(|n| n.text())
                .map(|s| s.trim().to_owned())
        };
        let Some(plugin) = build
            .children()
            .filter(|n| n.has_tag_name("plugins"))
            .flat_map(|n| n.children())
            .find(|n| {
                n.has_tag_name("plugin")
                    && child_text(*n, "artifactId").as_deref() == Some("kotlin-maven-plugin")
            })
        else {
            return Self::default();
        };
        let property = |name: &str| {
            project
                .children()
                .find(|n| n.has_tag_name("properties"))
                .and_then(|properties| child_text(properties, name))
                .filter(|value| !value.is_empty())
        };
        let mut options = Self {
            present: true,
            version: child_text(plugin, "version"),
            ..Self::default()
        };
        let mut collect = |config: roxmltree::Node, args: &mut Vec<String>| {
            for (tag, flag) in [("jvmTarget", "-jvm-target"), ("moduleName", "-module-name")] {
                if let Some(value) = child_text(config, tag) {
                    args.push(format!("{flag}={value}"));
                }
            }
            for list in config.children().filter(|n| n.is_element()) {
                for value in list
                    .children()
                    .filter(|n| n.is_element())
                    .filter_map(|n| n.text())
                    .map(str::trim)
                {
                    match list.tag_name().name() {
                        "args" => args.push(value.into()),
                        "compilerPlugins" => {
                            let id = kotlin_plugin_id(value);
                            if !options.plugin_ids.iter().any(|entry| entry == id) {
                                options.plugin_ids.push(id.into());
                            }
                            if matches!(value, "spring" | "jpa") {
                                args.extend(["-P".into(), format!("plugin:{id}:preset={value}")]);
                            }
                        }
                        "pluginOptions" => {
                            if let Some((plugin, option)) = value.split_once(':') {
                                args.extend([
                                    "-P".into(),
                                    format!("plugin:{}:{option}", kotlin_plugin_id(plugin)),
                                ]);
                            }
                        }
                        _ => {}
                    }
                }
            }
        };
        for config in plugin
            .children()
            .filter(|n| n.has_tag_name("configuration"))
        {
            options.language = child_text(config, "languageVersion");
            options.api = child_text(config, "apiVersion");
            collect(config, &mut options.args);
        }
        // `kotlin.compiler.languageVersion` and `kotlin.compiler.apiVersion`
        // are the user properties the plugin's `languageVersion` and
        // `apiVersion` parameters default to.
        options.language = options
            .language
            .or_else(|| property("kotlin.compiler.languageVersion"));
        options.api = options
            .api
            .or_else(|| property("kotlin.compiler.apiVersion"));
        for execution in plugin.descendants().filter(|n| n.has_tag_name("execution")) {
            for goal in execution
                .descendants()
                .filter(|n| n.has_tag_name("goal"))
                .filter_map(|n| n.text())
            {
                let slot = match goal.trim() {
                    "compile" => &mut options.executions[0],
                    "test-compile" => &mut options.executions[1],
                    _ => continue,
                };
                for config in execution
                    .children()
                    .filter(|n| n.has_tag_name("configuration"))
                {
                    let args = slot.insert(Vec::new());
                    for (tag, flag) in [
                        ("languageVersion", "-language-version"),
                        ("apiVersion", "-api-version"),
                    ] {
                        if let Some(value) = child_text(config, tag) {
                            args.push(format!("{flag}={value}"));
                        }
                    }
                    collect(config, args);
                }
            }
        }
        options
    }
}

/// One module of the reactor the effective POM describes.
pub(super) struct ReactorProject {
    pub(super) coordinates: (String, String, String),
    pub(super) dir: PathBuf,
    pub(super) build_dir: PathBuf,
    /// Whether `dir` and `build_dir` were already normalized via
    /// `build_inputs::resolved` by `maven::extract`.
    pub(super) paths_resolved: bool,
    pub(super) roots: Vec<SourceRootConfig>,
    pub(super) level: JavaLevel,
    pub(super) test_level: JavaLevel,
    pub(super) toolchains: [Option<String>; 2],
    pub(super) outputs: [PathBuf; 2],
    pub(super) kotlin: bool,
    pub(super) kotlin_options: MavenKotlin,
    pub(super) companion_compilers: Vec<&'static str>,
    pub(super) shaded_or_plugin: bool,
    pub(super) build_plugins: Vec<(String, String)>,
    pub(super) source_copies: Vec<SourceCopy>,
    pub(super) unpacked_archives: Vec<UnpackedArchive>,
    pub(super) classpath_report_filtered: bool,
    pub(super) repositories: Vec<MavenRepository>,
    pub(super) declared_java_module: Option<String>,
    pub(super) declares_source_processor: bool,
    pub(super) custom_generated_dirs: Vec<(PathBuf, &'static str)>,
    pub(super) extra_executions: Vec<ExtraCompileExecution>,
    pub(super) dependencies: Vec<PomDependency>,
    pub(super) managed_dependencies: Vec<PomDependency>,
}

/// The projects of an effective POM: the `<project>` children of a
/// reactor's `<projects>`, or the one `<project>` of a single module.
pub(super) fn parse_reactor(xml: &str) -> Vec<ReactorProject> {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return Vec::new();
    };
    let root = doc.root_element();
    let nodes: Vec<roxmltree::Node> = if root.has_tag_name("projects") {
        root.children()
            .filter(|n| n.has_tag_name("project"))
            .collect()
    } else {
        vec![root]
    };
    nodes.into_iter().filter_map(reactor_project).collect()
}

pub(super) fn module_coordinates(
    (group, artifact, _version): &(String, String, String),
) -> Option<ModuleCoordinates> {
    (!artifact.is_empty()).then(|| ModuleCoordinates {
        group: group.clone(),
        artifact: artifact.clone(),
    })
}

fn reactor_project(project: roxmltree::Node) -> Option<ReactorProject> {
    let build = project.children().find(|n| n.has_tag_name("build"))?;
    let build_dir = PathBuf::from(xml_child_text(build, "directory")?);
    let dir = build_dir.parent()?.to_path_buf();
    let (main, test, level) = parse_project_model(project, &dir)?;
    let test_level = parse_test_java_level(project, &level);
    let repositories = parse_repositories(project);
    let dependencies = parse_dependency_container(project);
    let managed_dependencies = project
        .children()
        .find(|n| n.has_tag_name("dependencyManagement"))
        .map(parse_dependency_container)
        .unwrap_or_default();
    let declared_java_module = parse_declared_java_module(build, &dir);
    let declares_source_processor = module_declares_source_processor(build, &dir);
    let (custom_generated_dirs, extra_executions) =
        parse_compiler_extras(project, build, &dir, &level);
    let mut roots = main;
    roots.extend(test);
    let output = |name: &str, default: &str| {
        xml_child_text(build, name).map_or_else(|| build_dir.join(default), PathBuf::from)
    };
    let kotlin = roots
        .iter()
        .any(|r| r.language.as_deref() == Some("kotlin"));
    let companion_compilers = parse_companion_compilers(build);
    let packaging = xml_child_text(project, "packaging").unwrap_or_default();
    let build_plugins = parse_build_plugins(build);
    let shaded_or_plugin = packaging == "maven-plugin"
        || build_plugins
            .iter()
            .any(|(_, artifact)| artifact == "maven-shade-plugin");
    let main_output = compiler_plugin_output_dir(build, &dir, false)
        .unwrap_or_else(|| output("outputDirectory", "classes"));
    let test_output = compiler_plugin_output_dir(build, &dir, true)
        .unwrap_or_else(|| output("testOutputDirectory", "test-classes"));
    let unpacked_archives = parse_unpacked_archives(project, build, &build_dir, &main_output);
    Some(ReactorProject {
        coordinates: (
            xml_child_text(project, "groupId").unwrap_or_default(),
            xml_child_text(project, "artifactId").unwrap_or_default(),
            xml_child_text(project, "version").unwrap_or_default(),
        ),
        source_copies: source_copies(project, build, &build_dir, &main_output),
        outputs: [main_output, test_output],
        toolchains: toolchain_requirements(build),
        classpath_report_filtered: classpath_report_filtered(build),
        kotlin,
        kotlin_options: MavenKotlin::read(project, build),
        companion_compilers,
        shaded_or_plugin,
        build_plugins,
        unpacked_archives,
        dir,
        build_dir,
        paths_resolved: false,
        roots,
        level,
        test_level,
        repositories,
        declared_java_module,
        declares_source_processor,
        custom_generated_dirs,
        extra_executions,
        dependencies,
        managed_dependencies,
    })
}

fn compiler_plugin_output_dir(
    build: roxmltree::Node,
    module_root: &Path,
    is_test: bool,
) -> Option<PathBuf> {
    let resolve = |raw: &str| {
        let p = Path::new(raw);
        let joined = if p.is_absolute() {
            p.to_path_buf()
        } else {
            module_root.join(p)
        };
        super::compiler::normalize_pom_path(&joined.to_string_lossy())
    };
    let plugin = build
        .children()
        .filter(|n| n.has_tag_name("plugins"))
        .flat_map(|p| p.children())
        .filter(|n| n.has_tag_name("plugin"))
        .find(|p| xml_child_text(*p, "artifactId").as_deref() == Some("maven-compiler-plugin"))?;
    let target_id = if is_test {
        "default-testCompile"
    } else {
        "default-compile"
    };
    let target_goal = if is_test { "testCompile" } else { "compile" };
    let exec_out = plugin
        .children()
        .filter(|n| n.has_tag_name("executions"))
        .flat_map(|e| e.children())
        .filter(|n| n.has_tag_name("execution"))
        .find(|e| {
            let id = xml_child_text(*e, "id");
            id.as_deref() == Some(target_id)
                || (id.is_none()
                    && e.children()
                        .filter(|n| n.has_tag_name("goals"))
                        .flat_map(|g| g.children())
                        .filter(|n| n.has_tag_name("goal"))
                        .any(|g| g.text().map(str::trim) == Some(target_goal)))
        })
        .and_then(|e| e.children().find(|n| n.has_tag_name("configuration")))
        .and_then(|cfg| xml_child_text(cfg, "outputDirectory"));
    let plugin_out = plugin
        .children()
        .find(|n| n.has_tag_name("configuration"))
        .and_then(|cfg| xml_child_text(cfg, "outputDirectory"));
    exec_out.or(plugin_out).map(|raw| resolve(&raw))
}

fn module_declares_source_processor(build: roxmltree::Node, module_dir: &Path) -> bool {
    const SERVICE: &str = "META-INF/services/javax.annotation.processing.Processor";
    let declared_dirs = build
        .children()
        .filter(|n| n.has_tag_name("resources"))
        .flat_map(|r| r.children())
        .filter(|n| n.has_tag_name("resource"))
        .filter_map(|r| {
            r.children()
                .find(|n| n.has_tag_name("directory"))
                .and_then(|n| n.text())
                .map(|t| {
                    let p = Path::new(t.trim());
                    if p.is_absolute() {
                        p.to_path_buf()
                    } else {
                        module_dir.join(p)
                    }
                })
        });
    declared_dirs
        .chain([
            module_dir.join("src/main/resources"),
            module_dir.join("src"),
        ])
        .any(|dir| dir.join(SERVICE).is_file())
}

const CLASSPATH_REPORT_PARAMETERS: &[&str] = &[
    "includeScope",
    "excludeScope",
    "includeTypes",
    "excludeTypes",
    "includeClassifiers",
    "excludeClassifiers",
    "includeGroupIds",
    "excludeGroupIds",
    "includeArtifactIds",
    "excludeArtifactIds",
    "excludeTransitive",
    "excludeReactor",
    "classifier",
    "type",
    "outputFile",
    "skip",
    "pathSeparator",
    "fileSeparator",
    "prefix",
    "localRepoProperty",
    "outputFilterFile",
];

fn classpath_report_filtered(build: roxmltree::Node) -> bool {
    build
        .children()
        .filter(|n| n.has_tag_name("plugins"))
        .flat_map(|p| p.children())
        .filter(|n| n.has_tag_name("plugin"))
        .filter(|p| {
            p.children()
                .find(|n| n.has_tag_name("artifactId"))
                .and_then(|n| n.text())
                .is_some_and(|t| t.trim() == "maven-dependency-plugin")
        })
        .flat_map(|p| p.children().filter(|n| n.has_tag_name("configuration")))
        .flat_map(|c| c.children())
        .any(|n| n.is_element() && CLASSPATH_REPORT_PARAMETERS.contains(&n.tag_name().name()))
}

fn parse_dependency_container(container: roxmltree::Node) -> Vec<PomDependency> {
    let text = |parent: roxmltree::Node, name: &str| -> Option<String> {
        xml_child_text(parent, name).filter(|t| !t.is_empty())
    };
    container
        .children()
        .filter(|n| n.has_tag_name("dependencies"))
        .flat_map(|d| d.children())
        .filter(|n| n.has_tag_name("dependency"))
        .filter_map(|dep| {
            let group = text(dep, "groupId")?;
            let artifact = text(dep, "artifactId")?;
            let scope = text(dep, "scope").unwrap_or_else(|| "compile".to_string());
            if scope == "import" {
                return None;
            }
            let exclusions = dep
                .children()
                .filter(|n| n.has_tag_name("exclusions"))
                .flat_map(|e| e.children())
                .filter(|n| n.has_tag_name("exclusion"))
                .filter_map(|ex| Some((text(ex, "groupId")?, text(ex, "artifactId")?)))
                .collect();
            Some(PomDependency {
                group,
                artifact,
                version: text(dep, "version").unwrap_or_default(),
                kind: text(dep, "type").unwrap_or_else(|| "jar".to_string()),
                classifier: text(dep, "classifier"),
                scope,
                optional: text(dep, "optional").as_deref() == Some("true"),
                system_path: text(dep, "systemPath"),
                exclusions,
            })
        })
        .collect()
}

fn parse_repositories(project: roxmltree::Node) -> Vec<MavenRepository> {
    let policy_enabled = |repo: roxmltree::Node, tag: &str| -> Option<bool> {
        let policy = repo.children().find(|n| n.has_tag_name(tag))?;
        match xml_child_text(policy, "enabled")?.as_str() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        }
    };
    project
        .children()
        .filter(|n| n.has_tag_name("repositories"))
        .flat_map(|r| r.children())
        .filter(|n| n.has_tag_name("repository"))
        .filter_map(|repo| {
            let url = xml_child_text(repo, "url")?;
            (!url.is_empty()).then(|| MavenRepository {
                id: xml_child_text(repo, "id").unwrap_or_default(),
                url,
                releases_enabled: policy_enabled(repo, "releases"),
                snapshots_enabled: policy_enabled(repo, "snapshots"),
            })
        })
        .collect()
}

fn valid_java_module_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains("${") {
        return None;
    }
    let valid = trimmed.split('.').all(|seg| {
        let mut chars = seg.chars();
        let Some(first) = chars.next() else {
            return false;
        };
        (first.is_ascii_alphabetic() || first == '_' || first == '$')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
    });
    valid.then(|| trimmed.to_string())
}

fn extract_module_name_from_source(source: &str) -> Option<String> {
    let mut cleaned = String::with_capacity(source.len());
    let bytes = source.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            cleaned.push(' ');
        } else {
            cleaned.push(bytes[i] as char);
            i += 1;
        }
    }
    let mut tokens = cleaned
        .split(|c: char| c.is_whitespace() || c == '{' || c == ';')
        .filter(|t| !t.is_empty());
    while let Some(tok) = tokens.next() {
        if tok == "module" {
            let next = tokens.next()?;
            return valid_java_module_name(next);
        }
    }
    None
}

fn parse_declared_java_module(build: roxmltree::Node, module_root: &Path) -> Option<String> {
    let mut explicit: Option<String> = None;
    let mut automatic: Option<String> = None;

    for plugin in build
        .children()
        .filter(|n| n.has_tag_name("plugins"))
        .flat_map(|p| p.children())
        .filter(|n| n.has_tag_name("plugin"))
    {
        let Some(artifact) = xml_child_text(plugin, "artifactId") else {
            continue;
        };
        let configs = plugin
            .children()
            .filter(|n| n.has_tag_name("configuration"))
            .chain(
                plugin
                    .children()
                    .filter(|n| n.has_tag_name("executions"))
                    .flat_map(|e| e.children())
                    .filter(|e| e.has_tag_name("execution"))
                    .flat_map(|e| e.children())
                    .filter(|n| n.has_tag_name("configuration")),
            );
        match artifact.as_str() {
            "module-info" if explicit.is_none() => {
                explicit = configs
                    .flat_map(|c| c.descendants())
                    .filter(|n| n.has_tag_name("moduleName"))
                    .filter_map(|n| n.text())
                    .find_map(valid_java_module_name);
            }
            "moditect-maven-plugin" if explicit.is_none() => {
                for config in configs {
                    if let Some(name) = config
                        .descendants()
                        .filter(|n| n.has_tag_name("moduleInfo"))
                        .filter_map(|mi| xml_child_text(mi, "name"))
                        .find_map(|raw| valid_java_module_name(&raw))
                    {
                        explicit = Some(name);
                        break;
                    }
                    if let Some(name) = config
                        .descendants()
                        .filter(|n| n.has_tag_name("moduleInfoSource"))
                        .filter_map(|n| n.text())
                        .find_map(extract_module_name_from_source)
                    {
                        explicit = Some(name);
                        break;
                    }
                    if let Some(name) = config
                        .descendants()
                        .filter(|n| n.has_tag_name("moduleInfoFile"))
                        .filter_map(|n| n.text())
                        .map(str::trim)
                        .filter(|p| !p.is_empty() && !p.contains("${"))
                        .find_map(|rel| {
                            let path = if Path::new(rel).is_absolute() {
                                PathBuf::from(rel)
                            } else {
                                module_root.join(rel)
                            };
                            let src = std::fs::read_to_string(path).ok()?;
                            extract_module_name_from_source(&src)
                        })
                    {
                        explicit = Some(name);
                        break;
                    }
                }
            }
            "maven-jar-plugin" | "maven-bundle-plugin" if automatic.is_none() => {
                automatic = configs
                    .flat_map(|c| c.descendants())
                    .filter(|n| n.has_tag_name("Automatic-Module-Name"))
                    .filter_map(|n| n.text())
                    .find_map(valid_java_module_name);
            }
            "bnd-maven-plugin" if automatic.is_none() => {
                automatic = configs
                    .flat_map(|c| c.descendants())
                    .filter(|n| n.has_tag_name("bnd"))
                    .filter_map(|n| n.text())
                    .flat_map(|text| text.lines())
                    .find_map(|line| {
                        let rest = line.trim().strip_prefix("Automatic-Module-Name")?;
                        let rest = rest
                            .trim_start()
                            .strip_prefix(':')
                            .or_else(|| rest.trim_start().strip_prefix('='))?;
                        valid_java_module_name(rest)
                    });
            }
            _ => {}
        }
    }

    explicit.or(automatic)
}

fn parse_companion_compilers(build: roxmltree::Node) -> Vec<&'static str> {
    let mut out = Vec::new();
    for plugin in build
        .children()
        .filter(|n| n.has_tag_name("plugins"))
        .flat_map(|p| p.children())
        .filter(|n| n.has_tag_name("plugin"))
    {
        let Some(artifact) = xml_child_text(plugin, "artifactId") else {
            continue;
        };
        let compiler = match artifact.trim() {
            "gmavenplus-plugin" | "groovy-eclipse-compiler" => Some("groovyc"),
            "scala-maven-plugin" => Some("scalac"),
            _ => None,
        };
        if let Some(c) = compiler
            && !out.contains(&c)
        {
            out.push(c);
        }
    }
    out
}

fn parse_build_plugins(build: roxmltree::Node) -> Vec<(String, String)> {
    build
        .children()
        .filter(|n| n.has_tag_name("plugins"))
        .flat_map(|p| p.children())
        .filter(|n| n.has_tag_name("plugin"))
        .filter_map(|p| {
            let artifact = xml_child_text(p, "artifactId")?;
            let group = xml_child_text(p, "groupId")
                .filter(|g| !g.is_empty())
                .unwrap_or_else(|| "org.apache.maven.plugins".to_string());
            Some((group, artifact))
        })
        .collect()
}

pub(super) fn module_id(root: &Path, dir: &Path) -> String {
    match dir.strip_prefix(root) {
        Ok(rel) if !rel.as_os_str().is_empty() => {
            format!(":{}", rel.to_string_lossy().replace(['/', '\\'], ":"))
        }
        _ => ":root".to_string(),
    }
}

pub(super) fn reactor_member(
    reactor: &[ReactorProject],
    entry: &Path,
) -> Option<(usize, Option<String>)> {
    let test_classes = |name: &str| name.ends_with("-tests.jar") || name == "test-classes";
    let name = entry.file_name()?.to_string_lossy().into_owned();
    let compilation = test_classes(&name).then(|| "test".to_string());
    if let Some((group, artifact, version)) = derive_gav_from_repository_path(entry)
        && let Some(index) = reactor.iter().position(|p| {
            p.coordinates.0 == group && p.coordinates.1 == artifact && p.coordinates.2 == version
        })
    {
        return Some((index, compilation));
    }
    let index = reactor
        .iter()
        .position(|p| entry.starts_with(&p.build_dir))
        .or_else(|| {
            let resolved_entry = super::super::build_inputs::resolved(entry);
            reactor.iter().position(|p| {
                if p.paths_resolved {
                    resolved_entry.starts_with(&p.build_dir)
                } else {
                    resolved_entry.starts_with(super::super::build_inputs::resolved(&p.build_dir))
                }
            })
        })?;
    Some((index, compilation))
}

pub(super) fn dir_has_source(dir: &Path) -> bool {
    walkdir::WalkDir::new(dir)
        .into_iter()
        .filter_map(Result::ok)
        .any(|e| {
            e.path()
                .extension()
                .is_some_and(|x| x == "java" || x == "kt")
        })
}

pub(super) fn generated_roots(
    build_dir: &Path,
    known: &[SourceRootConfig],
) -> Vec<SourceRootConfig> {
    let mut roots = Vec::new();
    for (parent, kind) in [
        ("generated-sources", "source"),
        ("generated-test-sources", "test"),
    ] {
        let Ok(entries) = std::fs::read_dir(build_dir.join(parent)) else {
            continue;
        };
        let mut dirs: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        for dir in dirs {
            let path = dir.to_string_lossy().into_owned();
            if dir_has_source(&dir) && !known.iter().any(|r| r.path == path) {
                roots.push(source_root_config_impl(&path, kind, true));
            }
        }
    }
    roots
}

#[cfg(test)]
pub(super) fn conventional_source_roots(
    module_root: &Path,
    kind: crate::convention::SourceRootKind,
) -> Vec<SourceRootConfig> {
    let kind_str = match kind {
        crate::convention::SourceRootKind::Test => "test",
        _ => "source",
    };
    crate::convention::detect_source_roots(module_root)
        .into_iter()
        .filter(|r| r.kind == kind)
        .map(|r| SourceRootConfig {
            path: r.path.to_string_lossy().into_owned(),
            kind: kind_str.to_string(),
            language: r.language.map(|l| match l {
                crate::convention::SourceLanguage::Java => "java".to_string(),
                crate::convention::SourceLanguage::Kotlin => "kotlin".to_string(),
            }),
            generated: r.generated,
            package_prefix: r.package_prefix,
            excludes: r.excludes,
        })
        .collect()
}

pub(super) fn read_pom_modules(root: &Path) -> Vec<String> {
    let Ok(pom) = std::fs::read_to_string(root.join("pom.xml")) else {
        return Vec::new();
    };
    let Ok(doc) = roxmltree::Document::parse(&pom) else {
        return Vec::new();
    };
    let project = doc.root_element();
    let own = project.children().filter(|n| n.has_tag_name("modules"));
    let profiled = project
        .children()
        .filter(|n| n.has_tag_name("profiles"))
        .flat_map(|ps| ps.children())
        .filter(|n| n.has_tag_name("profile"))
        .flat_map(|p| p.children())
        .filter(|n| n.has_tag_name("modules"));

    let mut values = Vec::new();
    for block in own.chain(profiled) {
        for module in block.children().filter(|n| n.has_tag_name("module")) {
            let Some(name) = module.text().map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            if !values.iter().any(|seen| seen == name) {
                values.push(name.to_string());
            }
        }
    }
    values
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_pom_modules_reads_project_list_ahead_of_profiles_and_deduplicates() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(
            tmp.path().join("pom.xml"),
            r#"<project>
                <profiles><profile><id>fast</id><modules>
                    <module>cli</module>
                    <module>core</module>
                </modules></profile></profiles>
                <modules>
                    <module>core</module>
                    <module>java</module>
                </modules>
            </project>"#,
        )
        .unwrap();
        assert_eq!(
            read_pom_modules(tmp.path()),
            vec!["core".to_string(), "java".to_string(), "cli".to_string()]
        );
    }

    #[test]
    fn a_sibling_on_the_classpath_is_a_module_edge() {
        let reactor = parse_reactor(
            r#"<projects>
              <project><groupId>com.g</groupId><artifactId>lib</artifactId><version>2</version>
                <build><directory>/r/lib/target</directory></build></project>
            </projects>"#,
        );
        let jar = Path::new("/m2/repository/com/g/lib/2/lib-2.jar");
        let tests = Path::new("/m2/repository/com/g/lib/2/lib-2-tests.jar");
        let other = Path::new("/m2/repository/com/g/lib/1/lib-1.jar");
        assert_eq!(reactor_member(&reactor, jar), Some((0, None)));
        assert_eq!(
            reactor_member(&reactor, tests),
            Some((0, Some("test".into())))
        );
        assert_eq!(
            reactor_member(&reactor, Path::new("/r/lib/target/classes")),
            Some((0, None))
        );
        assert_eq!(reactor_member(&reactor, other), None);
    }

    #[test]
    fn generated_directories_are_roots() {
        let tmp = tempfile::TempDir::new().unwrap();
        let target = tmp.path().join("target");
        let parser = target.join("generated-sources/javacc/p");
        std::fs::create_dir_all(&parser).unwrap();
        std::fs::write(parser.join("P.java"), "").unwrap();
        std::fs::create_dir_all(target.join("generated-sources/empty")).unwrap();
        let roots = generated_roots(&target, &[]);
        assert_eq!(roots.len(), 1);
        assert!(roots[0].generated);
    }

    #[test]
    fn build_plugins_and_companion_compilers_are_read_from_the_plugins() {
        let doc = roxmltree::Document::parse(
            r#"<build><plugins>
              <plugin><groupId>org.codehaus.gmavenplus</groupId>
                <artifactId>gmavenplus-plugin</artifactId></plugin>
              <plugin><artifactId>scala-maven-plugin</artifactId></plugin>
              <plugin><artifactId>maven-compiler-plugin</artifactId></plugin>
            </plugins></build>"#,
        )
        .unwrap();
        let build = doc.root_element();
        assert_eq!(parse_companion_compilers(build), ["groovyc", "scalac"]);
        assert_eq!(parse_build_plugins(build).len(), 3);
    }
}
