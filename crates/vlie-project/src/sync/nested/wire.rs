// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Wiring unresolved nested Maven dependencies to outer Gradle sibling modules
//! using only the consumer-visible (`Usage.JAVA_API`) variant in order.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};

use super::super::config::{
    ClasspathItem, CompilationConfig, DependencyConfig, DependencyRef, ModuleConfig,
    ModuleDepConfig, ProjectConfig,
};

/// A retained path for a dependency Maven could not resolve does not
/// establish availability. Check the consumer's archives, scoped to this
/// module, only when a Gradle sibling could supply the same artifact.
fn resolved_by(
    module: &ModuleConfig,
    pool: &[DependencyConfig],
    group: &str,
    artifact: &str,
) -> bool {
    module
        .dependencies
        .iter()
        .chain(
            module
                .dependency_refs
                .iter()
                .filter_map(|r| pool.get(r.index)),
        )
        .any(|d| d.group == group && d.artifact == artifact && Path::new(&d.path).is_file())
}

#[derive(Clone, Debug)]
struct MatchedSibling {
    outer_id: String,
    scope: String,
    group: Option<String>,
    artifact: String,
}

/// Wire each direct `<dependency>` of the nested Maven build in `nested_dir`,
/// merged into `outer` under `rel`, that its sync left unresolved and whose
/// coordinates name exactly one outer Gradle module, to that module's
/// consumer-visible `JAVA_API` compilation and exported API closure
/// (`REQ-9759`, `REQ-9995`).
pub(super) fn wire_nested_maven_to_outer_gradle(
    outer: &mut ProjectConfig,
    nested_dir: &Path,
    rel: &str,
) {
    let prefix = format!(":{}", rel.trim_matches('/').replace('/', ":"));
    let nested_prefix = format!("{prefix}:");
    let is_nested = |id: &str| id == prefix || id.starts_with(&nested_prefix);
    let candidates: Vec<OuterModule> = outer
        .modules
        .iter()
        .filter(|m| !is_nested(&m.id))
        .filter_map(OuterModule::of)
        .collect();
    let rel_dir = rel.trim_matches('/');
    let matched_by_module: Vec<(String, Vec<MatchedSibling>)> = outer
        .modules
        .iter()
        .filter(|m| is_nested(&m.id))
        .filter_map(|m| {
            let path = Path::new(m.path.as_deref()?);
            let dir = if path.is_absolute() {
                path.to_path_buf()
            } else {
                nested_dir.join(path.strip_prefix(rel_dir).ok()?)
            };
            let poms = inherited_poms(&dir, nested_dir);
            let docs: Vec<roxmltree::Document> = poms
                .iter()
                .filter_map(|xml| roxmltree::Document::parse(xml).ok())
                .collect();
            let matched = unresolved_sibling_dependencies(&docs, m, &outer.jar_pool, &candidates);
            (!matched.is_empty()).then(|| (m.id.clone(), matched))
        })
        .collect();

    let jar_pool_len = outer.jar_pool.len();
    let outer_closures = collect_consumer_visible_closures(
        &outer.modules,
        &matched_by_module,
        is_nested,
        jar_pool_len,
    );

    for (id, matched) in matched_by_module {
        let Some(module) = outer.modules.iter_mut().find(|m| m.id == id) else {
            continue;
        };
        for m in &matched {
            // Clear wired sibling coordinates from unresolved reports (`REQ-8661`).
            module
                .unresolved_dependencies
                .retain(|coord| !unresolved_coord_matches(coord, m.group.as_deref(), &m.artifact));

            let Some(items) = outer_closures.get(m.outer_id.as_str()) else {
                continue;
            };
            for item in items {
                match item {
                    ClasspathItem::Compilation {
                        module: dep_id,
                        compilation: dep_comp,
                    } => {
                        let comp_opt = (dep_comp != "main").then(|| dep_comp.clone());
                        if let Some(existing) = module
                            .module_deps
                            .iter_mut()
                            .find(|d| d.id == *dep_id && d.compilation == comp_opt)
                        {
                            if maven_scope_rank(&m.scope) > maven_scope_rank(&existing.scope) {
                                existing.scope.clone_from(&m.scope);
                            }
                        } else {
                            module.module_deps.push(ModuleDepConfig {
                                id: dep_id.clone(),
                                scope: m.scope.clone(),
                                exported: false,
                                compilation: comp_opt,
                            });
                        }
                    }
                    ClasspathItem::Archive { index } => {
                        if let Some(existing) = module
                            .dependency_refs
                            .iter_mut()
                            .find(|r| r.index == *index)
                        {
                            if maven_scope_rank(&m.scope) > maven_scope_rank(&existing.scope) {
                                existing.scope.clone_from(&m.scope);
                            }
                        } else {
                            module.dependency_refs.push(DependencyRef {
                                index: *index,
                                scope: m.scope.clone(),
                            });
                        }
                    }
                }
                for comp in &mut module.compilations {
                    if maven_scope_covers(&m.scope, comp) && !comp.classpath.contains(item) {
                        comp.classpath.push(item.clone());
                    }
                }
            }
        }
    }
}

fn unresolved_coord_matches(coord: &str, group: Option<&str>, artifact: &str) -> bool {
    let mut parts = coord.split(':');
    let Some(cg) = parts.next() else {
        return false;
    };
    let Some(ca) = parts.next() else {
        return false;
    };
    ca == artifact && group.is_none_or(|g| g == cg)
}

/// Collect the consumer-visible (`Usage.JAVA_API` / `apiElements`) ordered
/// classpath items for each matched outer Gradle module (`REQ-9759`, `REQ-9995`),
/// excluding private `implementation`, `compileOnly`, and `bootstrapClasspath`
/// archives as well as non-exported (`exported: false`) project edges.
fn collect_consumer_visible_closures(
    all_modules: &[ModuleConfig],
    matched_by_module: &[(String, Vec<MatchedSibling>)],
    is_nested: impl Fn(&str) -> bool,
    jar_pool_len: usize,
) -> FxHashMap<String, Vec<ClasspathItem>> {
    let by_id: FxHashMap<&str, &ModuleConfig> = all_modules
        .iter()
        .filter(|m| !is_nested(&m.id))
        .map(|m| (m.id.as_str(), m))
        .collect();

    let mut closures: FxHashMap<String, Vec<ClasspathItem>> = FxHashMap::default();
    for (_, matched) in matched_by_module {
        for m in matched {
            if closures.contains_key(m.outer_id.as_str()) {
                continue;
            }
            let items = build_consumer_visible_items(&m.outer_id, &by_id, &is_nested, jar_pool_len);
            closures.insert(m.outer_id.clone(), items);
        }
    }
    closures
}

fn build_consumer_visible_items(
    root_id: &str,
    by_id: &FxHashMap<&str, &ModuleConfig>,
    is_nested: &impl Fn(&str) -> bool,
    jar_pool_len: usize,
) -> Vec<ClasspathItem> {
    let mut items: Vec<ClasspathItem> = Vec::new();
    let mut push_unique = |item: ClasspathItem| {
        if !items.contains(&item) {
            items.push(item);
        }
    };

    if let Some(&root_mod) = by_id.get(root_id)
        && !root_mod.exported_classpath.is_empty()
    {
        push_unique(ClasspathItem::Compilation {
            module: root_id.to_string(),
            compilation: "main".into(),
        });
        for item in &root_mod.exported_classpath {
            match item {
                ClasspathItem::Archive { index } if *index < jar_pool_len => {
                    push_unique(item.clone());
                }
                ClasspathItem::Compilation { module, .. } if !is_nested(module) => {
                    push_unique(item.clone());
                }
                _ => {}
            }
        }
        return items;
    }

    // Fallback when `exported_classpath` was not populated (e.g., hand-built
    // models): follow ONLY `exported: true` project edges and `"api"`-scoped
    // archives, preserving each producer's `main` classpath order.
    let mut visited: FxHashSet<(String, String)> = FxHashSet::default();
    let mut queue: VecDeque<(String, String)> = VecDeque::new();
    let start = (root_id.to_string(), "main".to_string());
    visited.insert(start.clone());
    queue.push_back(start);

    while let Some((cur_id, cur_comp)) = queue.pop_front() {
        push_unique(ClasspathItem::Compilation {
            module: cur_id.clone(),
            compilation: cur_comp.clone(),
        });
        let Some(&cur_mod) = by_id.get(cur_id.as_str()) else {
            continue;
        };
        if cur_comp != "main" {
            continue;
        }
        let api_archives: FxHashSet<usize> = cur_mod
            .dependency_refs
            .iter()
            .filter(|r| r.scope == "api" && r.index < jar_pool_len)
            .map(|r| r.index)
            .collect();
        let exported_edges: FxHashSet<(String, String)> = cur_mod
            .module_deps
            .iter()
            .filter(|d| d.exported && d.id != cur_id && !is_nested(&d.id))
            .map(|d| {
                (
                    d.id.clone(),
                    d.compilation.clone().unwrap_or_else(|| "main".into()),
                )
            })
            .collect();

        if let Some(main_comp) = cur_mod.compilations.iter().find(|c| c.name == "main") {
            for item in &main_comp.classpath {
                match item {
                    ClasspathItem::Archive { index } if api_archives.contains(index) => {
                        push_unique(ClasspathItem::Archive { index: *index });
                    }
                    ClasspathItem::Compilation {
                        module,
                        compilation,
                    } => {
                        let edge = (module.clone(), compilation.clone());
                        if exported_edges.contains(&edge) {
                            push_unique(item.clone());
                            if visited.insert(edge.clone()) {
                                queue.push_back(edge);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        for dep_ref in &cur_mod.dependency_refs {
            if api_archives.contains(&dep_ref.index) {
                push_unique(ClasspathItem::Archive {
                    index: dep_ref.index,
                });
            }
        }
        for dep in &cur_mod.module_deps {
            if dep.exported && dep.id != cur_id && !is_nested(&dep.id) {
                let comp = dep.compilation.clone().unwrap_or_else(|| "main".into());
                let edge = (dep.id.clone(), comp);
                if visited.insert(edge.clone()) {
                    queue.push_back(edge);
                }
            }
        }
    }
    items
}

struct OuterModule<'a> {
    id: &'a str,
    group: Option<&'a str>,
    artifact: &'a str,
}

impl<'a> OuterModule<'a> {
    fn of(module: &'a ModuleConfig) -> Option<Self> {
        let id = module.id.as_str();
        match &module.coordinates {
            Some(coordinates) => Some(Self {
                id,
                group: coordinates.known_group(),
                artifact: coordinates.artifact.as_str(),
            }),
            None => id
                .rsplit(':')
                .next()
                .filter(|s| !s.is_empty())
                .map(|artifact| Self {
                    id,
                    group: None,
                    artifact,
                }),
        }
    }

    fn named_by<'c>(
        candidates: &'c [OuterModule<'a>],
        group: Option<&str>,
        artifact: &str,
    ) -> Option<&'c OuterModule<'a>> {
        let unique = |mut found: Vec<&'c OuterModule<'a>>| match found.len() {
            1 => found.pop(),
            _ => None,
        };
        let same_artifact = || candidates.iter().filter(|c| c.artifact == artifact);
        let Some(group) = group else {
            return unique(same_artifact().collect());
        };
        let exact: Vec<_> = same_artifact().filter(|c| c.group == Some(group)).collect();
        if !exact.is_empty() {
            return unique(exact);
        }
        let groupless: Vec<_> = same_artifact().filter(|c| c.group.is_none()).collect();
        if !groupless.is_empty() {
            return unique(groupless);
        }
        unique(same_artifact().collect())
    }
}

fn pom_group(doc: &roxmltree::Document) -> Option<String> {
    let project = doc.root_element();
    child_text(project, "groupId").or_else(|| {
        project
            .children()
            .find(|n| n.has_tag_name("parent"))
            .and_then(|parent| child_text(parent, "groupId"))
    })
}

fn child_text(node: roxmltree::Node, name: &str) -> Option<String> {
    node.children()
        .find(|n| n.has_tag_name(name))
        .and_then(|n| n.text())
        .map(|t| t.trim().to_string())
}

fn dependency_group(spelled: String, own: Option<&str>) -> Option<String> {
    match spelled.as_str() {
        "${project.groupId}" | "${pom.groupId}" | "${groupId}" => own.map(str::to_string),
        s if s.contains("${") => None,
        _ => Some(spelled),
    }
}

fn inherited_poms(module_dir: &Path, nested_dir: &Path) -> Vec<String> {
    let mut poms = Vec::new();
    let mut seen: FxHashSet<PathBuf> = FxHashSet::default();
    let mut next = Some(module_dir.join("pom.xml"));
    while let Some(file) = next.take() {
        let Ok(file) = file.canonicalize() else {
            break;
        };
        let inside = nested_dir
            .canonicalize()
            .is_ok_and(|nested| file.starts_with(nested));
        if !inside || !seen.insert(file.clone()) {
            break;
        }
        let Ok(xml) = std::fs::read_to_string(&file) else {
            break;
        };
        if let Ok(doc) = roxmltree::Document::parse(&xml)
            && let Some(parent) = doc
                .root_element()
                .children()
                .find(|n| n.has_tag_name("parent"))
        {
            let relative =
                child_text(parent, "relativePath").unwrap_or_else(|| "../pom.xml".into());
            if !relative.is_empty() {
                let path = file.parent().map(|dir| dir.join(&relative));
                next = path.map(|p| if p.is_dir() { p.join("pom.xml") } else { p });
            }
        }
        poms.push(xml);
    }
    poms
}

fn unresolved_sibling_dependencies(
    docs: &[roxmltree::Document],
    module: &ModuleConfig,
    pool: &[DependencyConfig],
    candidates: &[OuterModule],
) -> Vec<MatchedSibling> {
    let Some(own) = docs.first() else {
        return Vec::new();
    };
    let own_group = pom_group(own);
    let mut matched: Vec<MatchedSibling> = Vec::new();
    let dependencies = docs.iter().flat_map(|doc| {
        doc.root_element()
            .children()
            .filter(|n| n.has_tag_name("dependencies"))
            .flat_map(|n| n.children())
            .filter(|n| n.has_tag_name("dependency"))
    });
    for dep in dependencies {
        let (Some(raw_group), Some(artifact)) =
            (child_text(dep, "groupId"), child_text(dep, "artifactId"))
        else {
            continue;
        };
        let group = dependency_group(raw_group, own_group.as_deref());
        let scope = child_text(dep, "scope").unwrap_or_else(|| "compile".to_string());
        if scope == "import" {
            continue;
        }
        if let Some(outer) = OuterModule::named_by(candidates, group.as_deref(), &artifact) {
            if group
                .as_deref()
                .is_some_and(|g| resolved_by(module, pool, g, &artifact))
            {
                continue;
            }
            if let Some(existing) = matched.iter_mut().find(|m| m.outer_id == outer.id) {
                if maven_scope_rank(&scope) > maven_scope_rank(&existing.scope) {
                    existing.scope = scope;
                }
            } else {
                matched.push(MatchedSibling {
                    outer_id: outer.id.to_string(),
                    scope,
                    group,
                    artifact,
                });
            }
        }
    }
    matched
}

fn maven_scope_rank(scope: &str) -> u8 {
    match scope {
        "compile" => 4,
        "provided" => 3,
        "system" => 3,
        "runtime" => 2,
        "test" => 1,
        _ => 0,
    }
}

fn maven_scope_covers(scope: &str, compilation: &CompilationConfig) -> bool {
    compilation.compiles_tests() || matches!(scope, "compile" | "provided" | "system")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::config::{DependencyConfig, ModuleCoordinates, SourceRootConfig};

    fn config(build_system: &str) -> ProjectConfig {
        ProjectConfig {
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            version: 2,
            synced_at: None,
            build_files: None,
            build_system: Some(build_system.to_string()),
            modules: Vec::new(),
            jar_pool: Vec::new(),
            working_set: Vec::new(),
        }
    }

    fn module(id: &str, path: &str, root: &str) -> ModuleConfig {
        ModuleConfig {
            id: id.to_string(),
            display_name: None,
            path: Some(path.to_string()),
            source_roots: vec![SourceRootConfig {
                path: root.to_string(),
                kind: "source".to_string(),
                language: Some("java".to_string()),
                generated: false,
                package_prefix: None,
                excludes: Vec::new(),
            }],
            dependencies: Vec::new(),
            dependency_refs: Vec::new(),
            module_deps: Vec::new(),
            exported_classpath: Vec::new(),
            unresolved_dependencies: Vec::new(),
            compiler: None,
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: None,
            coordinates: None,
        }
    }

    fn compilation(name: &str, roots: &[&str]) -> CompilationConfig {
        CompilationConfig {
            target_platform: Default::default(),
            friend_compilations: Default::default(),
            kmp_depends_on: Default::default(),
            kmp_variants: None,
            kmp_default_source_set: false,
            kotlin_compiler_args: Default::default(),
            name: name.to_string(),
            source_roots: roots.iter().map(|r| (*r).to_string()).collect(),
            scopes: Vec::new(),
            depends_on: Vec::new(),
            java_release: None,
            java_source: None,
            java_compiler_args: None,
            java_compiler_command_line: false,
            java_home: None,
            java_output: None,
            other_outputs: Vec::new(),
            classpath: Vec::new(),
            source_filter: None,
            classpath_incomplete: false,
            generated_sources_incomplete: false,
        }
    }

    fn jar(path: &str) -> DependencyConfig {
        DependencyConfig {
            id: path.to_string(),
            group: "g".to_string(),
            artifact: "a".to_string(),
            version: "1".to_string(),
            classifier: None,
            path: path.to_string(),
            source_path: None,
            scope: "compile".to_string(),
            direct: true,
        }
    }

    #[test]
    fn a_nested_maven_dependency_wires_only_an_unresolved_unique_sibling() {
        let tmp = tempfile::TempDir::new().unwrap();
        let nested_dir = tmp.path().join("maven");
        std::fs::create_dir_all(&nested_dir).unwrap();
        std::fs::write(
            nested_dir.join("pom.xml"),
            r#"<project>
              <dependencyManagement><dependencies>
                <dependency><groupId>g</groupId><artifactId>managed</artifactId></dependency>
              </dependencies></dependencyManagement>
              <build><plugins><plugin><artifactId>p</artifactId><dependencies>
                <dependency><groupId>g</groupId><artifactId>plugindep</artifactId></dependency>
              </dependencies></plugin></plugins></build>
              <dependencies>
                <dependency><groupId>g</groupId><artifactId>api</artifactId></dependency>
                <dependency><groupId>g</groupId><artifactId>testkit</artifactId>
                  <scope>test</scope></dependency>
                <dependency><groupId>ext</groupId><artifactId>resolved</artifactId></dependency>
                <dependency><groupId>g</groupId><artifactId>core</artifactId></dependency>
              </dependencies>
            </project>"#,
        )
        .unwrap();
        let mut outer = config("gradle");
        for id in [
            ":api",
            ":testkit",
            ":managed",
            ":plugindep",
            ":resolved",
            ":a:core",
            ":b:core",
        ] {
            outer
                .modules
                .push(module(id, id.trim_start_matches(':'), "src"));
        }
        let mut nested = module(":maven", "maven", "maven/src/main/java");
        nested.compilations = vec![
            compilation("main", &["maven/src/main/java"]),
            compilation("test", &["maven/src/test/java"]),
        ];
        let available = tmp.path().join("resolved.jar");
        std::fs::write(&available, b"jar").unwrap();
        let mut resolved = jar(available.to_str().unwrap());
        resolved.group = "ext".into();
        resolved.artifact = "resolved".into();
        nested.dependencies.push(resolved);
        let mut missing = jar(tmp.path().join("absent.jar").to_str().unwrap());
        missing.artifact = "api".into();
        let mut other = jar(available.to_str().unwrap());
        other.artifact = "testkit".into();
        outer.jar_pool = vec![missing, other];
        nested.dependency_refs.push(DependencyRef {
            index: 0,
            scope: "compile".into(),
        });
        outer.modules.push(nested);

        wire_nested_maven_to_outer_gradle(&mut outer, &nested_dir, "maven");

        let wired = outer.modules.last().unwrap();
        let deps: Vec<&str> = wired.module_deps.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(deps, [":api", ":testkit"]);
    }

    #[test]
    fn consumer_visible_wiring_exports_api_and_excludes_private_compile_only_and_boot_jars() {
        let tmp = tempfile::TempDir::new().unwrap();
        let nested_dir = tmp.path().join("osgi");
        std::fs::create_dir_all(&nested_dir).unwrap();
        std::fs::write(
            nested_dir.join("pom.xml"),
            r#"<project>
              <dependencies>
                <dependency><groupId>org.apache.poi</groupId><artifactId>poi</artifactId>
                  <scope>test</scope></dependency>
                <dependency><groupId>org.apache.poi</groupId>
                  <artifactId>poi-ooxml</artifactId><scope>compile</scope></dependency>
              </dependencies>
            </project>"#,
        )
        .unwrap();

        let mut outer = config("gradle");
        outer.jar_pool = vec![
            jar("/sdk/boot.jar"),
            jar("/m2/api-xmlbeans.jar"),
            jar("/m2/private-impl.jar"),
            jar("/m2/compile-only.jar"),
            jar("/m2/poi-api-commons.jar"),
        ];

        let mut poi = module(":poi", "poi", "poi/src/main/java");
        poi.coordinates = Some(ModuleCoordinates {
            group: "org.apache.poi".into(),
            artifact: "poi".into(),
        });
        poi.exported_classpath = vec![
            ClasspathItem::Compilation {
                module: ":poi".into(),
                compilation: "main".into(),
            },
            ClasspathItem::Archive { index: 4 },
        ];

        let mut private_mod = module(":private-helper", "private-helper", "private/src");
        private_mod.coordinates = Some(ModuleCoordinates {
            group: "org.apache.poi".into(),
            artifact: "private-helper".into(),
        });

        let mut ooxml = module(":poi-ooxml", "poi-ooxml", "poi-ooxml/src/main/java");
        ooxml.coordinates = Some(ModuleCoordinates {
            group: "org.apache.poi".into(),
            artifact: "poi-ooxml".into(),
        });
        // Producer's own compiler classpath contains boot, api, private impl,
        // compileOnly, and non-exported `:private-helper`:
        let mut ooxml_main = compilation("main", &["poi-ooxml/src/main/java"]);
        ooxml_main.classpath = vec![
            ClasspathItem::Archive { index: 0 },
            ClasspathItem::Archive { index: 1 },
            ClasspathItem::Archive { index: 2 },
            ClasspathItem::Archive { index: 3 },
            ClasspathItem::Compilation {
                module: ":poi".into(),
                compilation: "main".into(),
            },
            ClasspathItem::Compilation {
                module: ":private-helper".into(),
                compilation: "main".into(),
            },
        ];
        ooxml.compilations = vec![ooxml_main];
        // Consumer-visible Gradle `Usage.JAVA_API` variant exposes ONLY ooxml,
        // api-xmlbeans, :poi, and poi-api-commons in exact interleaved order:
        ooxml.exported_classpath = vec![
            ClasspathItem::Compilation {
                module: ":poi-ooxml".into(),
                compilation: "main".into(),
            },
            ClasspathItem::Archive { index: 1 },
            ClasspathItem::Compilation {
                module: ":poi".into(),
                compilation: "main".into(),
            },
            ClasspathItem::Archive { index: 4 },
        ];

        let mut osgi = module(":osgi", "osgi", "osgi/src/main/java");
        osgi.unresolved_dependencies = vec![
            "org.apache.poi:poi-ooxml:5.4.1-SNAPSHOT".into(),
            "org.missing:other:1.0".into(),
        ];
        osgi.compilations = vec![
            compilation("main", &["osgi/src/main/java"]),
            compilation("test", &["osgi/src/test/java"]),
        ];

        outer.modules = vec![poi, private_mod, ooxml, osgi];
        wire_nested_maven_to_outer_gradle(&mut outer, &nested_dir, "osgi");

        let wired = outer.modules.iter().find(|m| m.id == ":osgi").unwrap();
        assert_eq!(
            wired.unresolved_dependencies,
            ["org.missing:other:1.0"],
            "wired sibling coordinate must be removed from unresolved_dependencies"
        );
        // `:poi` was direct `test`, then reached transitively at `compile` via
        // `:poi-ooxml`'s API, so its module_dep scope upgrades to `compile`!
        let poi_edge = wired.module_deps.iter().find(|d| d.id == ":poi").unwrap();
        assert_eq!(poi_edge.scope, "compile");
        assert!(
            !wired.module_deps.iter().any(|d| d.id == ":private-helper"),
            "non-exported module edge must never leak to nested Maven consumer"
        );

        let main_cp = &wired
            .compilations
            .iter()
            .find(|c| c.name == "main")
            .unwrap()
            .classpath;
        assert_eq!(
            main_cp,
            &[
                ClasspathItem::Compilation {
                    module: ":poi-ooxml".into(),
                    compilation: "main".into(),
                },
                ClasspathItem::Archive { index: 1 },
                ClasspathItem::Compilation {
                    module: ":poi".into(),
                    compilation: "main".into(),
                },
                ClasspathItem::Archive { index: 4 },
            ],
            "main classpath must preserve exact consumer-visible order \
                and exclude private/compileOnly/boot jars"
        );
    }
}
